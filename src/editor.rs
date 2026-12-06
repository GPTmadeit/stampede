//! The plugin window: an egui editor with live, animated views of everything the engine does.
//!
//! Layout: a header (logo, preset browser, tempo, updates), three pages (Sound, Groove, FX) and an
//! always-visible footer with a lit module rack, an oscilloscope and a keyboard of held notes.

use nih_plug::prelude::*;
use nih_plug_egui::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Margin, Painter, Pos2, Rect, Response,
    Sense, Shape, Stroke, StrokeKind, Ui,
};
use nih_plug_egui::{create_egui_editor, widgets::ParamSlider};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use crate::params::*;
use crate::patterns::Patterns;
use crate::presets::{self, Preset};
use crate::shared::Shared;
use crate::update::{self, SharedStatus, Status};

#[path = "editor_x.rs"]
mod xpages;

pub const WIDTH: u32 = 1120;
pub const HEIGHT: u32 = 760;

/// Parameters that describe the session rather than the sound, so loading a preset leaves them alone.
const KEEP_ON_PRESET: &[&str] = &["tsrc", "bpm", "master"];

// ---------------------------------------------------------------- palette

const BG: Color32 = Color32::from_rgb(14, 13, 16);
const PANEL: Color32 = Color32::from_rgb(25, 23, 28);
const PANEL_HI: Color32 = Color32::from_rgb(36, 33, 40);
const EDGE: Color32 = Color32::from_rgb(52, 47, 56);
const TEXT: Color32 = Color32::from_rgb(226, 220, 210);
const DIM: Color32 = Color32::from_rgb(130, 122, 118);
const EMBER: Color32 = Color32::from_rgb(255, 122, 40);
const AMBER: Color32 = Color32::from_rgb(255, 190, 70);
const TEAL: Color32 = Color32::from_rgb(60, 220, 200);
const VIOLET: Color32 = Color32::from_rgb(170, 120, 255);
const LIME: Color32 = Color32::from_rgb(160, 230, 80);
const ROSE: Color32 = Color32::from_rgb(255, 80, 120);
const SKY: Color32 = Color32::from_rgb(90, 170, 255);

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Sound,
    Groove,
    Seq,
    Kick,
    Perc,
    Vox,
    Mod,
    Fx,
    Shape,
    Space,
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct UserPreset {
    name: String,
    values: Vec<(String, f32)>,
    /// Step data (missing in presets saved by 0.1).
    #[serde(default)]
    patterns: Option<Patterns>,
    /// Percussion sample paths (missing in presets saved before 0.3).
    #[serde(default)]
    samples: Option<crate::samples::SampleSlots>,
}

/// One entry of the flat preset list used by the browser and the prev/next arrows.
struct Entry {
    name: String,
    category: String,
    description: String,
    values: Vec<(String, f32)>,
    patterns: Option<Patterns>,
    samples: Option<crate::samples::SampleSlots>,
    user: bool,
}

struct EditorState {
    params: Arc<StampedeParams>,
    shared: Arc<Shared>,
    page: Page,
    param_map: Vec<(String, ParamPtr)>,
    presets: Vec<Entry>,
    browser_open: bool,
    browser_cat: usize,
    save_name: String,
    update: SharedStatus,
    settings: update::Settings,
    settings_open: bool,
    scope: Vec<f32>,
    toast: Option<(String, f64)>,
    /// Preset to load on the first frame (standalone dev builds only).
    startup_preset: Option<String>,
    x: xpages::XState,
}

impl EditorState {
    fn reload_presets(&mut self) {
        self.presets = factory_entries();
        self.presets
            .extend(load_user_presets().into_iter().map(|u| Entry {
                name: u.name,
                category: "User".into(),
                description: "Saved by you.".into(),
                values: u.values,
                patterns: u.patterns,
                samples: u.samples,
                user: true,
            }));
    }

    fn current_index(&self) -> Option<usize> {
        let name = self.params.preset_name.read().clone();
        self.presets.iter().position(|p| p.name == name)
    }

    fn load(&mut self, setter: &ParamSetter, idx: usize) {
        let Some(entry) = self.presets.get(idx) else {
            return;
        };
        let mut target: HashMap<&str, f32> = HashMap::new();
        for (id, ptr) in &self.param_map {
            if KEEP_ON_PRESET.contains(&id.as_str()) {
                continue;
            }
            target.insert(id, unsafe { ptr.default_normalized_value() });
        }
        let ptrs: HashMap<&str, ParamPtr> = self
            .param_map
            .iter()
            .map(|(id, p)| (id.as_str(), *p))
            .collect();
        for (id, plain) in &entry.values {
            if let (Some(ptr), true) = (ptrs.get(id.as_str()), target.contains_key(id.as_str())) {
                target.insert(id, unsafe { ptr.preview_normalized(*plain) });
            }
        }
        let ctx = setter.raw_context;
        for (id, normalized) in target {
            let ptr = ptrs[id];
            unsafe {
                if (ptr.unmodulated_normalized_value() - normalized).abs() > 1e-6 {
                    ctx.raw_begin_set_parameter(ptr);
                    ctx.raw_set_parameter_normalized(ptr, normalized);
                    ctx.raw_end_set_parameter(ptr);
                }
            }
        }
        *self.params.preset_name.write() = entry.name.clone();
        *self.params.patterns.write() = entry.patterns.unwrap_or_default();
        self.shared.patterns_changed();
        // Factory presets use the synthesized instruments only.
        xpages::set_samples(&self.params, &self.shared, entry.samples.clone().unwrap_or_default());
        // Don't let a stale morph position re-apply over the new preset.
        self.x.last_morph = self.params.x.morph.value();
    }

    fn save_current(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("give the preset a name first".into());
        }
        let values = self
            .param_map
            .iter()
            .filter(|(id, _)| !KEEP_ON_PRESET.contains(&id.as_str()))
            .map(|(id, ptr)| (id.clone(), unsafe { ptr.unmodulated_plain_value() }))
            .collect();
        let dir = user_preset_dir().ok_or("no config folder on this system")?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file = dir.join(format!("{}.json", sanitize(name)));
        let json = serde_json::to_string_pretty(&UserPreset {
            name: name.to_string(),
            values,
            patterns: Some(*self.params.patterns.read()),
            samples: Some(self.params.perc_samples.read().clone()),
        })
        .map_err(|e| e.to_string())?;
        std::fs::write(&file, json).map_err(|e| e.to_string())?;
        *self.params.preset_name.write() = name.to_string();
        self.reload_presets();
        Ok(())
    }

    fn delete_user(&mut self, idx: usize) {
        if let (Some(e), Some(dir)) = (self.presets.get(idx), user_preset_dir()) {
            if e.user {
                let _ = std::fs::remove_file(dir.join(format!("{}.json", sanitize(&e.name))));
            }
        }
        self.reload_presets();
    }

    fn toast(&mut self, ctx: &egui::Context, msg: impl Into<String>) {
        self.toast = Some((msg.into(), ctx.input(|i| i.time) + 2.5));
    }
}

fn factory_entries() -> Vec<Entry> {
    presets::factory()
        .into_iter()
        .map(|p: Preset| Entry {
            name: p.name.into(),
            category: p.category.into(),
            description: p.description.into(),
            values: p.values,
            patterns: p.patterns,
            samples: None,
            user: false,
        })
        .collect()
}

fn user_preset_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("Stampede").join("Presets"))
}

fn sanitize(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn load_user_presets() -> Vec<UserPreset> {
    let Some(dir) = user_preset_dir() else {
        return Vec::new();
    };
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<UserPreset> = rd
        .flatten()
        .filter(|e| e.path().extension().map(|x| x == "json").unwrap_or(false))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter_map(|s| serde_json::from_str(&s).ok())
        .collect();
    v.sort_by_key(|p| p.name.to_lowercase());
    v
}

pub fn create(params: Arc<StampedeParams>, shared: Arc<Shared>) -> Option<Box<dyn Editor>> {
    let mut state = EditorState {
        param_map: params
            .param_map()
            .into_iter()
            .map(|(id, ptr, _)| (id, ptr))
            .collect(),
        params: params.clone(),
        shared,
        page: Page::Sound,
        presets: Vec::new(),
        browser_open: false,
        browser_cat: 0,
        save_name: String::new(),
        update: Arc::new(parking_lot::Mutex::new(Status::Idle)),
        settings: update::load_settings(),
        settings_open: false,
        scope: vec![0.0; 512],
        toast: None,
        startup_preset: None,
        x: xpages::XState::default(),
    };
    state.reload_presets();
    // Lets the standalone dev build open straight onto a page for screenshots.
    #[cfg(feature = "standalone")]
    match std::env::var("STAMPEDE_PAGE").as_deref() {
        Ok("groove") => state.page = Page::Groove,
        Ok("fx") => state.page = Page::Fx,
        Ok("seq") => state.page = Page::Seq,
        Ok("kick") => state.page = Page::Kick,
        Ok("perc") => state.page = Page::Perc,
        Ok("vox") => state.page = Page::Vox,
        Ok("mod") => state.page = Page::Mod,
        Ok("shape") => state.page = Page::Shape,
        Ok("space") => state.page = Page::Space,
        Ok("browser") => state.browser_open = true,
        _ => {}
    }
    #[cfg(feature = "standalone")]
    {
        state.startup_preset = std::env::var("STAMPEDE_PRESET").ok();
        if let Some(l) = std::env::var("STAMPEDE_LANE").ok().and_then(|v| v.parse::<usize>().ok()) {
            state.x.perc_lane = l.clamp(1, 6) - 1;
        }
        // STAMPEDE_SAMPLES="lane:path,lane:path" (1-based lanes) preloads percussion samples.
        for item in std::env::var("STAMPEDE_SAMPLES").unwrap_or_default().split(',') {
            if let Some((lane, path)) = item.split_once(':') {
                if let Ok(lane @ 1..=6) = lane.trim().parse::<usize>() {
                    xpages::set_lane_sample(&state.params, &state.shared, lane - 1, Some(path.to_string()));
                }
            }
        }
    }

    create_egui_editor(
        params.editor_state.clone(),
        state,
        |ctx, state| {
            let mut style = (*ctx.style()).clone();
            style.visuals = egui::Visuals::dark();
            style.visuals.panel_fill = BG;
            style.visuals.window_fill = PANEL;
            style.visuals.extreme_bg_color = Color32::from_rgb(10, 9, 12);
            style.visuals.widgets.inactive.weak_bg_fill = PANEL_HI;
            style.visuals.widgets.inactive.bg_fill = PANEL_HI;
            style.visuals.widgets.hovered.weak_bg_fill = EDGE;
            style.visuals.selection.bg_fill = EMBER.gamma_multiply(0.6);
            style.spacing.item_spacing = vec2(6.0, 5.0);
            style.spacing.button_padding = vec2(6.0, 2.0);
            ctx.set_style(style);
            if state.settings.auto_check && *state.update.lock() == Status::Idle {
                update::spawn_check(state.update.clone());
            }
        },
        |ctx, setter, state| {
            xpages::CTX.with(|c| *c.borrow_mut() = Some(ctx.clone()));
            if let Some(name) = state.startup_preset.take() {
                if let Some(i) = state.presets.iter().position(|p| p.name == name) {
                    state.load(setter, i);
                }
            }
            xpages::drag_switch(ctx, state);
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(BG).inner_margin(Margin::same(10)))
                .show(ctx, |ui| {
                    header(ui, setter, state);
                    ui.add_space(4.0);
                    tabs(ui, state);
                    ui.add_space(4.0);
                    let page_h = 492.0;
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), page_h), Sense::hover());
                    let mut page_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                    if state.browser_open {
                        browser(&mut page_ui, setter, state);
                    } else {
                        match state.page {
                            Page::Sound => sound_page(&mut page_ui, setter, state),
                            Page::Groove => groove_page(&mut page_ui, setter, state),
                            Page::Seq => xpages::seq_page(&mut page_ui, setter, state),
                            Page::Kick => xpages::kick_page(&mut page_ui, setter, state),
                            Page::Perc => xpages::perc_page(&mut page_ui, setter, state),
                            Page::Vox => xpages::vox_page(&mut page_ui, setter, state),
                            Page::Mod => xpages::mod_page(&mut page_ui, setter, state),
                            Page::Fx => fx_page(&mut page_ui, setter, state),
                            Page::Shape => xpages::shape_page(&mut page_ui, setter, state),
                            Page::Space => xpages::space_page(&mut page_ui, setter, state),
                        }
                    }
                    ui.add_space(6.0);
                    footer(ui, setter, state);
                });
            xpages::handle_drops(ctx, setter, state);
            xpages::pending_audition(state);
            if state.settings_open {
                settings_window(ctx, state);
            }
            if let Some((msg, until)) = state.toast.clone() {
                if ctx.input(|i| i.time) > until {
                    state.toast = None;
                } else {
                    egui::Area::new(egui::Id::new("toast"))
                        .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -150.0))
                        .show(ctx, |ui| {
                            egui::Frame::new()
                                .fill(PANEL_HI)
                                .stroke(stroke(1.0, EMBER))
                                .corner_radius(6)
                                .inner_margin(Margin::symmetric(12, 6))
                                .show(ui, |ui| ui.colored_label(TEXT, msg));
                        });
                }
            }
            // The meters and sprites follow the audio thread, so keep drawing.
            ctx.request_repaint();
        },
    )
}

// ---------------------------------------------------------------- header

fn header(ui: &mut Ui, setter: &ParamSetter, st: &mut EditorState) {
    let sh = st.shared.clone();
    let beat = sh.beat.load(Ordering::Relaxed);
    let playing = sh.playing.load(Ordering::Relaxed);
    let t = ui.input(|i| i.time) as f32;

    ui.horizontal(|ui| {
        ui.set_height(52.0);
        // Logo: a charging bull whose head nods on every beat.
        let (r, _) = ui.allocate_exact_size(vec2(56.0, 52.0), Sense::hover());
        let pulse = if playing {
            (-(beat.fract()) * 7.0).exp()
        } else {
            0.15 + 0.1 * (t * 2.0).sin()
        };
        draw_bull(ui.painter(), r, pulse, playing, t);
        ui.vertical(|ui| {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("STAMPEDE")
                    .size(24.0)
                    .strong()
                    .color(TEXT),
            );
            ui.label(
                egui::RichText::new("groove • hardgroove • tribal • rage")
                    .size(10.0)
                    .color(DIM),
            );
        });
        ui.add_space(16.0);

        // Preset bar
        ui.vertical(|ui| {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let cur = st.current_index();
                if ui
                    .add(nav_button("◀"))
                    .on_hover_text("Previous preset")
                    .clicked()
                {
                    let n = st.presets.len();
                    let i = cur.map(|c| (c + n - 1) % n).unwrap_or(0);
                    st.load(setter, i);
                }
                let name = st.params.preset_name.read().clone();
                let cat = cur
                    .map(|i| st.presets[i].category.clone())
                    .unwrap_or_else(|| "Modified".into());
                let label = egui::RichText::new(format!("{name}   ·   {cat}"))
                    .size(14.0)
                    .color(TEXT);
                let b = egui::Button::new(label)
                    .min_size(vec2(300.0, 26.0))
                    .fill(PANEL_HI)
                    .stroke(stroke(1.0, if st.browser_open { EMBER } else { EDGE }));
                if ui.add(b).on_hover_text("Browse presets").clicked() {
                    st.browser_open = !st.browser_open;
                    if let Some(i) = cur {
                        if let Some(c) = presets::CATEGORIES
                            .iter()
                            .position(|c| *c == st.presets[i].category)
                        {
                            st.browser_cat = c;
                        }
                    }
                }
                if ui
                    .add(nav_button("▶"))
                    .on_hover_text("Next preset")
                    .clicked()
                {
                    let n = st.presets.len();
                    let i = cur.map(|c| (c + 1) % n).unwrap_or(0);
                    st.load(setter, i);
                }
            });
        });

        // The right-hand group has a fixed width so nothing overlaps the preset bar.
        let right_w = 470.0;
        ui.add_space((ui.available_width() - right_w).max(0.0));
        tempo_block(ui, setter, st, beat, playing);
        ui.add_space(4.0);
        update_badge(ui, st);
        ui.add_space((ui.available_width() - 30.0).max(0.0));
        if ui
            .add(nav_button("⚙"))
            .on_hover_text("Settings and updates")
            .clicked()
        {
            st.settings_open = !st.settings_open;
        }
    });
}

fn nav_button(s: &str) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(s).size(14.0).color(TEXT))
        .min_size(vec2(26.0, 26.0))
        .fill(PANEL_HI)
}

fn update_badge(ui: &mut Ui, st: &mut EditorState) {
    let status = st.update.lock().clone();
    match status {
        Status::Available { version, notes } => {
            let b = egui::Button::new(
                egui::RichText::new(format!("Update to {version}")).color(Color32::BLACK),
            )
            .fill(LIME);
            let mut r = ui.add(b);
            if !notes.is_empty() {
                r = r.on_hover_text(notes);
            }
            if r.clicked() {
                update::spawn_install(st.update.clone());
            }
        }
        Status::Installing { version } => {
            ui.spinner();
            ui.colored_label(AMBER, format!("Installing {version}…"));
        }
        Status::Installed { version, detail } => {
            ui.colored_label(LIME, format!("{version} installed: restart FL Studio"))
                .on_hover_text(detail);
        }
        Status::Error(e) => {
            ui.colored_label(DIM, concat!("v", env!("CARGO_PKG_VERSION"), " (offline)"))
                .on_hover_text(format!("Couldn't check for updates: {e}"));
        }
        Status::Checking => {
            ui.spinner();
        }
        Status::UpToDate | Status::Idle => {
            ui.colored_label(DIM, concat!("v", env!("CARGO_PKG_VERSION")));
        }
    }
}

fn tempo_block(ui: &mut Ui, setter: &ParamSetter, st: &mut EditorState, beat: f32, playing: bool) {
    let p = &st.params;
    let bpm = st.shared.bpm.load(Ordering::Relaxed);
    let from_host = st.shared.bpm_from_host.load(Ordering::Relaxed);
    egui::Frame::new()
        .fill(PANEL)
        .stroke(stroke(1.0, EDGE))
        .corner_radius(6)
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                // four beat lamps for the bar
                let (r, _) = ui.allocate_exact_size(vec2(64.0, 30.0), Sense::hover());
                let cur = beat.rem_euclid(4.0) as usize;
                for i in 0..4 {
                    let c = pos2(r.left() + 8.0 + i as f32 * 16.0, r.center().y);
                    let lit = playing && i == cur;
                    let glow = if lit {
                        (-(beat.fract()) * 4.0).exp()
                    } else {
                        0.0
                    };
                    if lit {
                        ui.painter()
                            .circle_filled(c, 7.5, EMBER.gamma_multiply(0.35 * glow));
                    }
                    ui.painter().circle_filled(
                        c,
                        4.5,
                        if lit {
                            EMBER
                        } else if i == 0 {
                            EDGE.gamma_multiply(1.6)
                        } else {
                            EDGE
                        },
                    );
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(
                        egui::RichText::new(format!("{bpm:.1}"))
                            .size(18.0)
                            .strong()
                            .color(if from_host { TEAL } else { AMBER }),
                    );
                    ui.label(egui::RichText::new("BPM").size(9.0).color(DIM));
                });
                let manual = p.tempo_source.value() == TempoSource::Manual;
                let txt = if manual { "MANUAL" } else { "SYNC FL" };
                let b = egui::Button::new(egui::RichText::new(txt).size(11.0).color(if manual {
                    AMBER
                } else {
                    TEAL
                }))
                .fill(PANEL_HI)
                .min_size(vec2(64.0, 22.0));
                if ui
                    .add(b)
                    .on_hover_text("Follow FL Studio's project tempo, or set your own BPM")
                    .clicked()
                {
                    setter.begin_set_parameter(&p.tempo_source);
                    setter.set_parameter(
                        &p.tempo_source,
                        if manual {
                            TempoSource::Host
                        } else {
                            TempoSource::Manual
                        },
                    );
                    setter.end_set_parameter(&p.tempo_source);
                }
                if manual {
                    ui.add(ParamSlider::for_param(&p.manual_bpm, setter).with_width(90.0));
                } else if !from_host {
                    ui.colored_label(DIM, "(no host tempo)");
                }
            });
        });
}

fn settings_window(ctx: &egui::Context, st: &mut EditorState) {
    let mut open = true;
    egui::Window::new("Settings")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::RIGHT_TOP, vec2(-12.0, 70.0))
        .show(ctx, |ui| {
            ui.label(format!("Stampede v{}", env!("CARGO_PKG_VERSION")));
            ui.hyperlink_to(
                "Release notes and downloads",
                format!("https://github.com/{}/releases", update::REPO),
            );
            ui.separator();
            if ui
                .checkbox(
                    &mut st.settings.auto_check,
                    "Check for updates when the plugin opens",
                )
                .changed()
            {
                update::save_settings(&st.settings);
            }
            let busy = matches!(
                *st.update.lock(),
                Status::Checking | Status::Installing { .. }
            );
            if ui
                .add_enabled(!busy, egui::Button::new("Check now"))
                .clicked()
            {
                update::spawn_check(st.update.clone());
            }
            match &*st.update.lock() {
                Status::UpToDate => {
                    ui.colored_label(LIME, "You have the latest version.");
                }
                Status::Error(e) => {
                    ui.colored_label(ROSE, e);
                }
                _ => {}
            }
            ui.separator();
            if let Some(d) = user_preset_dir() {
                ui.label(
                    egui::RichText::new(format!("User presets: {}", d.display()))
                        .size(10.0)
                        .color(DIM),
                );
            }
        });
    if !open {
        st.settings_open = false;
    }
}

fn tabs(ui: &mut Ui, st: &mut EditorState) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (page, name, color, tip) in [
            (Page::Sound, "SOUND", EMBER, "Oscillators, filter, envelopes"),
            (Page::Groove, "GROOVE", TEAL, "Trance gate, pitch sequencer, sidechain, LFOs"),
            (Page::Seq, "SEQ", LIME, "Modulation lanes, pattern evolution, accent engine"),
            (Page::Kick, "KICK", AMBER, "Kick designer, rumble engine, sub harmonic"),
            (Page::Perc, "PERC", AMBER, "Tribal percussion sequencer and physical resonator"),
            (Page::Vox, "VOX", SKY, "Vocal synthesis, vocal sequencer, ritual engine"),
            (Page::Mod, "MOD", VIOLET, "Mod matrix, preset morph, motion recorder, variations"),
            (Page::Fx, "FX", VIOLET, "Drive, phaser, delay, reverb"),
            (Page::Shape, "SHAPE", ROSE, "Transient designer, wavefolder, metallic shifter, multiband drive"),
            (Page::Space, "SPACE", TEAL, "Granular, spectral freeze, stereo motion, mixer"),
        ] {
            let active = st.page == page && !st.browser_open;
            let (r, resp) = ui.allocate_exact_size(vec2(106.0, 26.0), Sense::click());
            let resp = resp.on_hover_text(tip);
            let p = ui.painter();
            p.rect_filled(r, 5, if active { PANEL_HI } else { PANEL });
            if active {
                p.rect_filled(
                    Rect::from_min_size(
                        pos2(r.left() + 8.0, r.bottom() - 3.0),
                        vec2(r.width() - 16.0, 3.0),
                    ),
                    1,
                    color,
                );
            }
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                name,
                FontId::proportional(13.0),
                if active {
                    color
                } else if resp.hovered() {
                    TEXT
                } else {
                    DIM
                },
            );
            if resp.clicked() {
                st.page = page;
                st.browser_open = false;
            }
        }
    });
}

// ---------------------------------------------------------------- generic controls

/// A rotary knob. Drag up/down (Shift for fine), scroll, double-click to reset.
fn knob<P: Param>(
    ui: &mut Ui,
    setter: &ParamSetter,
    param: &P,
    label: &str,
    color: Color32,
) -> Response {
    knob_impl(ui, setter, param, label, color, false)
}

/// A knob whose arc grows from the centre, for bipolar values.
fn knob_bi<P: Param>(
    ui: &mut Ui,
    setter: &ParamSetter,
    param: &P,
    label: &str,
    color: Color32,
) -> Response {
    knob_impl(ui, setter, param, label, color, true)
}

fn knob_impl<P: Param>(
    ui: &mut Ui,
    setter: &ParamSetter,
    param: &P,
    label: &str,
    color: Color32,
    bipolar: bool,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(48.0, 58.0), Sense::click_and_drag());
    let id = resp.id;
    let shift = ui.input(|i| i.modifiers.shift || i.modifiers.ctrl);

    if resp.double_clicked() {
        setter.begin_set_parameter(param);
        setter.set_parameter_normalized(param, param.default_normalized_value());
        setter.end_set_parameter(param);
    } else if resp.drag_started() {
        setter.begin_set_parameter(param);
        ui.memory_mut(|m| m.data.insert_temp(id, param.unmodulated_normalized_value()));
    }
    if resp.dragged() {
        let mut v: f32 = ui
            .memory(|m| m.data.get_temp(id))
            .unwrap_or(param.unmodulated_normalized_value());
        v = (v - resp.drag_delta().y * if shift { 0.0008 } else { 0.005 }).clamp(0.0, 1.0);
        ui.memory_mut(|m| m.data.insert_temp(id, v));
        setter.set_parameter_normalized(param, v);
    }
    if resp.drag_stopped() {
        setter.end_set_parameter(param);
    }
    if resp.hovered() && !resp.dragged() {
        let scroll = ui.input(|i| i.raw_scroll_delta.y);
        if scroll != 0.0 {
            let v = param.unmodulated_normalized_value();
            let n = match param.step_count() {
                Some(_) if scroll > 0.0 => param.next_normalized_step(v, shift),
                Some(_) => param.previous_normalized_step(v, shift),
                None => (v + scroll.signum() * if shift { 0.002 } else { 0.02 }).clamp(0.0, 1.0),
            };
            setter.begin_set_parameter(param);
            setter.set_parameter_normalized(param, n);
            setter.end_set_parameter(param);
        }
    }

    let value = param.modulated_normalized_value();
    let p = ui.painter();
    let c = pos2(rect.center().x, rect.top() + 20.0);
    let rad = 16.0;
    let a0 = PI * 0.75;
    let sweep = PI * 1.5;
    let active = resp.hovered() || resp.dragged();
    p.circle_filled(c, rad + 2.0, Color32::from_rgb(8, 8, 10));
    arc(p, c, rad, a0, a0 + sweep, stroke(3.0, EDGE));
    let from = if bipolar { 0.5 } else { 0.0 };
    let (lo, hi) = if value >= from {
        (from, value)
    } else {
        (value, from)
    };
    if hi - lo > 0.002 {
        arc(
            p,
            c,
            rad,
            a0 + sweep * lo,
            a0 + sweep * hi,
            stroke(3.0, color),
        );
    }
    p.circle_filled(c, rad - 5.0, if active { PANEL_HI } else { PANEL });
    let ang = a0 + sweep * value;
    let tip = c + vec2(ang.cos(), ang.sin()) * (rad - 4.0);
    p.line_segment(
        [c + vec2(ang.cos(), ang.sin()) * 3.0, tip],
        stroke(2.0, TEXT),
    );
    if active {
        p.circle_stroke(c, rad + 3.0, stroke(1.0, color.gamma_multiply(0.5)));
    }
    let text = if active {
        param.normalized_value_to_string(param.modulated_normalized_value(), true)
    } else {
        label.to_string()
    };
    p.text(
        pos2(rect.center().x, rect.bottom() - 7.0),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(10.0),
        if active { color } else { DIM },
    );
    resp.on_hover_text(format!(
        "{}\nDrag (Shift = fine), scroll, double-click = reset",
        param.name()
    ))
}

fn arc(p: &Painter, c: Pos2, r: f32, a: f32, b: f32, stroke: Stroke) {
    let n = ((b - a).abs() * 12.0).ceil().max(2.0) as usize;
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let t = a + (b - a) * i as f32 / n as f32;
            c + vec2(t.cos(), t.sin()) * r
        })
        .collect();
    p.add(Shape::line(pts, stroke));
}

/// A power switch with an LED, used on every module header.
fn power(ui: &mut Ui, setter: &ParamSetter, param: &BoolParam, color: Color32) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(30.0, 16.0), Sense::click());
    let on = param.value();
    if resp.clicked() {
        setter.begin_set_parameter(param);
        setter.set_parameter(param, !on);
        setter.end_set_parameter(param);
    }
    let p = ui.painter();
    p.rect_filled(
        r,
        8,
        if on {
            color.gamma_multiply(0.25)
        } else {
            Color32::from_rgb(10, 10, 12)
        },
    );
    p.rect_stroke(
        r,
        8,
        stroke(1.0, if on { color } else { EDGE }),
        StrokeKind::Inside,
    );
    let knob_x = if on { r.right() - 8.0 } else { r.left() + 8.0 };
    if on {
        p.circle_filled(pos2(knob_x, r.center().y), 8.0, color.gamma_multiply(0.25));
    }
    p.circle_filled(
        pos2(knob_x, r.center().y),
        5.0,
        if on { color } else { DIM },
    );
    resp.on_hover_text(format!(
        "{}: {}",
        param.name(),
        if on { "on" } else { "off" }
    ))
}

/// A labelled on/off pill for options that aren't a whole module.
fn pill(
    ui: &mut Ui,
    setter: &ParamSetter,
    param: &BoolParam,
    label: &str,
    color: Color32,
) -> Response {
    let on = param.value();
    let b = egui::Button::new(egui::RichText::new(label).size(10.0).color(if on {
        Color32::BLACK
    } else {
        DIM
    }))
    .fill(if on { color } else { PANEL_HI })
    .min_size(vec2(0.0, 18.0));
    let r = ui.add(b);
    if r.clicked() {
        setter.begin_set_parameter(param);
        setter.set_parameter(param, !on);
        setter.end_set_parameter(param);
    }
    r.on_hover_text(param.name())
}

fn choice<T: Enum + PartialEq + 'static>(
    ui: &mut Ui,
    setter: &ParamSetter,
    param: &EnumParam<T>,
    width: f32,
) {
    let cur = T::to_index(param.value());
    let names = T::variants();
    egui::ComboBox::from_id_salt(param.name())
        .width(width)
        .selected_text(egui::RichText::new(names[cur]).size(11.0).color(TEXT))
        .show_ui(ui, |ui| {
            for (i, n) in names.iter().enumerate() {
                if ui.selectable_label(cur == i, *n).clicked() {
                    setter.begin_set_parameter(param);
                    setter.set_parameter(param, T::from_index(i));
                    setter.end_set_parameter(param);
                }
            }
        })
        .response
        .on_hover_text(param.name());
}

fn small(ui: &mut Ui, s: &str) {
    ui.label(egui::RichText::new(s).size(10.0).color(DIM));
}

/// A module panel: title bar with an optional power switch; the body dims when switched off.
fn panel(
    ui: &mut Ui,
    setter: &ParamSetter,
    title: &str,
    on: Option<&BoolParam>,
    color: Color32,
    size: egui::Vec2,
    body: impl FnOnce(&mut Ui),
) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let enabled = on.map(|p| p.value()).unwrap_or(true);
    let p = ui.painter();
    p.rect_filled(rect, 8, PANEL);
    p.rect_stroke(
        rect,
        8,
        stroke(
            1.0,
            if enabled {
                color.gamma_multiply(0.45)
            } else {
                EDGE
            },
        ),
        StrokeKind::Inside,
    );
    let bar = Rect::from_min_size(rect.min, vec2(rect.width(), 24.0));
    p.rect_filled(
        bar,
        CornerRadius {
            nw: 8,
            ne: 8,
            sw: 0,
            se: 0,
        },
        PANEL_HI,
    );
    p.rect_filled(
        Rect::from_min_size(rect.min + vec2(0.0, 6.0), vec2(3.0, 12.0)),
        1,
        if enabled { color } else { DIM },
    );
    p.text(
        bar.left_center() + vec2(12.0, 0.0),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(12.0),
        if enabled { TEXT } else { DIM },
    );
    if let Some(param) = on {
        let sw = Rect::from_center_size(pos2(bar.right() - 22.0, bar.center().y), vec2(30.0, 16.0));
        let mut sub = ui.new_child(egui::UiBuilder::new().max_rect(sw));
        power(&mut sub, setter, param, color);
    }
    let inner = Rect::from_min_max(rect.min + vec2(8.0, 30.0), rect.max - vec2(8.0, 6.0));
    let mut body_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    if !enabled {
        body_ui.multiply_opacity(0.45);
    }
    body(&mut body_ui);
}

// ---------------------------------------------------------------- sprite drawing

fn draw_bull(p: &Painter, r: Rect, pulse: f32, playing: bool, t: f32) {
    let c = r.center() + vec2(0.0, 4.0 - pulse * 3.0);
    let s = 1.0 + pulse * 0.08;
    let horn = stroke(3.5, AMBER.lerp_to_gamma(Color32::WHITE, pulse * 0.4));
    let left: Vec<Pos2> = (0..=10)
        .map(|i| {
            let k = i as f32 / 10.0;
            c + vec2(-6.0 - 16.0 * k, -4.0 - 14.0 * k * k + 6.0 * k) * s
        })
        .collect();
    let right: Vec<Pos2> = left.iter().map(|q| pos2(2.0 * c.x - q.x, q.y)).collect();
    p.add(Shape::line(left, horn));
    p.add(Shape::line(right, horn));
    let head = vec![
        c + vec2(-11.0, -6.0) * s,
        c + vec2(11.0, -6.0) * s,
        c + vec2(7.0, 12.0) * s,
        c + vec2(0.0, 16.0) * s,
        c + vec2(-7.0, 12.0) * s,
    ];
    p.add(Shape::convex_polygon(
        head,
        EMBER.lerp_to_gamma(ROSE, pulse * 0.5),
        Stroke::NONE,
    ));
    let eye = if playing { Color32::WHITE } else { BG };
    p.circle_filled(c + vec2(-5.0, 0.0) * s, 1.8, eye);
    p.circle_filled(c + vec2(5.0, 0.0) * s, 1.8, eye);
    p.circle_filled(c + vec2(-2.5, 11.0) * s, 1.3, BG);
    p.circle_filled(c + vec2(2.5, 11.0) * s, 1.3, BG);
    if playing {
        // dust kicked up on the beat
        for i in 0..5 {
            let k = i as f32;
            let x = r.left() + 6.0 + ((t * 30.0 + k * 13.0) % (r.width() - 12.0));
            let y = r.bottom() - 3.0 - pulse * (3.0 + k);
            p.circle_filled(pos2(x, y), 1.2 + pulse, AMBER.gamma_multiply(0.3 * pulse));
        }
    }
}

fn wave_value(w: Wave, ph: f32, shape: f32, pw: f32) -> f32 {
    let s = (TAU * ph).sin();
    match w {
        Wave::Sine => {
            if shape > 0.0 {
                (s * (1.0 + shape * 4.0)).tanh() / (1.0 + shape * 4.0).tanh()
            } else {
                s
            }
        }
        Wave::Triangle => 1.0 - 4.0 * (ph - 0.5).abs(),
        Wave::Saw => {
            let saw = 2.0 * ph - 1.0;
            saw * (1.0 - shape) + (saw * 3.0).clamp(-1.0, 1.0) * shape
        }
        Wave::Square => {
            if ph < pw {
                1.0
            } else {
                -1.0
            }
        }
        Wave::Metal => (s * (TAU * ph * (3.53 + shape * 4.0)).sin() * 1.3).clamp(-1.0, 1.0),
        Wave::Fold => {
            let mut x = s * (1.0 + shape * 4.0);
            for _ in 0..4 {
                if x > 1.0 {
                    x = 2.0 - x;
                } else if x < -1.0 {
                    x = -2.0 - x;
                }
            }
            x
        }
        Wave::Bell => (TAU * ph + (1.0 + shape * 3.0) * (TAU * ph * 3.5).sin()).sin(),
    }
}

fn plot(p: &Painter, r: Rect, n: usize, color: Color32, width: f32, f: impl Fn(f32) -> f32) {
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let x = i as f32 / n as f32;
            pos2(
                r.left() + x * r.width(),
                r.center().y - f(x).clamp(-1.0, 1.0) * r.height() * 0.5,
            )
        })
        .collect();
    p.add(Shape::line(pts, stroke(width, color)));
}

fn screen(p: &Painter, r: Rect) {
    p.rect_filled(r, 5, Color32::from_rgb(9, 9, 11));
    for i in 1..4 {
        let y = r.top() + r.height() * i as f32 / 4.0;
        p.hline(r.x_range(), y, stroke(1.0, Color32::from_rgb(22, 21, 25)));
    }
}

#[derive(Clone, Copy)]
enum Icon {
    Saw,
    Square,
    Sub,
    Noise,
    Filter,
    Lfo,
    Env,
    Gate,
    Steps,
    Pump,
    Drive,
    Phaser,
    Delay,
    Reverb,
}

/// Small animated sprite for a module. `level` (0..1) is how hard the module is working right now.
fn draw_icon(p: &Painter, r: Rect, icon: Icon, color: Color32, level: f32, t: f32) {
    let r = r.shrink(4.0);
    let wob = level * 0.25 * (t * 9.0).sin();
    match icon {
        Icon::Saw => plot(p, r, 24, color, 1.8, |x| {
            ((x * 2.0 + t * level * 0.5).fract() * 2.0 - 1.0) * (0.8 + wob)
        }),
        Icon::Square => plot(p, r, 48, color, 1.8, |x| {
            if (x * 2.0 + t * level * 0.5).fract() < 0.5 {
                0.7
            } else {
                -0.7
            }
        }),
        Icon::Sub => plot(p, r, 32, color, 2.4, |x| {
            (TAU * (x + t * level * 0.3)).sin() * (0.8 + wob)
        }),
        Icon::Noise => {
            let seed = (t * 20.0) as u32;
            plot(p, r, 20, color, 1.4, |x| {
                let k = (x * 20.0) as u32 ^ seed.wrapping_mul(2654435761);
                ((k.wrapping_mul(2246822519) >> 16) as f32 / 32768.0 - 1.0) * (0.3 + 0.6 * level)
            })
        }
        Icon::Filter => plot(p, r, 24, color, 1.8, |x| {
            let fc = 0.35 + level * 0.4;
            if x < fc {
                0.3 + 0.25 * (x / fc).powi(6)
            } else {
                0.55 - (x - fc) * 4.0
            }
        }),
        Icon::Lfo => {
            plot(p, r, 24, color.gamma_multiply(0.6), 1.4, |x| {
                (TAU * x).sin() * 0.7
            });
            let x = level;
            p.circle_filled(
                pos2(
                    r.left() + x * r.width(),
                    r.center().y - (TAU * x).sin() * 0.7 * r.height() * 0.5,
                ),
                3.0,
                color,
            );
        }
        Icon::Env => plot(p, r, 24, color, 1.8, |x| {
            if x < 0.15 {
                x / 0.15 * 1.6 - 0.8
            } else {
                0.8 - (x - 0.15) * 1.6
            }
        }),
        Icon::Gate => {
            for i in 0..4 {
                let lit = (t * 4.0) as usize % 4 == i && level > 0.01;
                let b = Rect::from_min_size(
                    pos2(r.left() + i as f32 * r.width() / 4.0 + 1.0, r.top() + 3.0),
                    vec2(r.width() / 4.0 - 3.0, r.height() - 6.0),
                );
                p.rect_filled(
                    b,
                    2,
                    if lit {
                        color
                    } else {
                        color.gamma_multiply(0.3)
                    },
                );
            }
        }
        Icon::Steps => {
            let hs = [0.3, 0.7, 0.5, 0.9];
            for (i, h) in hs.iter().enumerate() {
                let lit = (t * 4.0) as usize % 4 == i && level > 0.01;
                let bh = r.height() * h;
                let b = Rect::from_min_size(
                    pos2(r.left() + i as f32 * r.width() / 4.0 + 1.0, r.bottom() - bh),
                    vec2(r.width() / 4.0 - 3.0, bh),
                );
                p.rect_filled(
                    b,
                    2,
                    if lit {
                        color
                    } else {
                        color.gamma_multiply(0.3)
                    },
                );
            }
        }
        Icon::Pump => {
            plot(p, r, 32, color.gamma_multiply(0.5), 1.4, |x| {
                let f = (x * 2.0).fract();
                1.0 - 1.6 * (1.0 - f).powi(3) - 0.2
            });
            let bar = Rect::from_min_size(
                pos2(r.right() - 4.0, r.top() + r.height() * (1.0 - level)),
                vec2(4.0, r.height() * level),
            );
            p.rect_filled(bar, 1, color);
        }
        Icon::Drive => plot(p, r, 32, color, 1.8, |x| {
            ((TAU * x).sin() * (1.5 + level * 6.0)).clamp(-0.75, 0.75)
        }),
        Icon::Phaser => {
            for i in 0..3 {
                let rr = (r.height() * 0.15)
                    + i as f32 * 4.0
                    + (t * 2.0 + i as f32).sin() * 2.0 * level.max(0.2);
                p.circle_stroke(
                    r.center(),
                    rr,
                    stroke(1.5, color.gamma_multiply(1.0 - i as f32 * 0.3)),
                );
            }
        }
        Icon::Delay => {
            for i in 0..4 {
                let h = r.height() * (0.9 - i as f32 * 0.2) * (0.5 + 0.5 * level.max(0.15));
                let x = r.left() + 3.0 + i as f32 * r.width() / 4.0;
                p.line_segment(
                    [
                        pos2(x, r.center().y - h / 2.0),
                        pos2(x, r.center().y + h / 2.0),
                    ],
                    stroke(2.5, color.gamma_multiply(1.0 - i as f32 * 0.22)),
                );
            }
        }
        Icon::Reverb => {
            for i in 0..3 {
                let k = ((t * 0.8 + i as f32 / 3.0) % 1.0) * level.max(0.2).sqrt();
                arc(
                    p,
                    pos2(r.left() + 3.0, r.bottom() - 2.0),
                    4.0 + k * r.width(),
                    -PI / 2.0,
                    0.0,
                    stroke(1.6, color.gamma_multiply(1.0 - k)),
                );
            }
        }
    }
}

/// Draws an icon button that selects one value of an enum, used for the oscillator waves.
fn wave_picker(ui: &mut Ui, setter: &ParamSetter, param: &EnumParam<Wave>, color: Color32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for (i, name) in Wave::variants().iter().enumerate() {
            let w = Wave::from_index(i);
            let sel = param.value() == w;
            let (r, resp) = ui.allocate_exact_size(vec2(44.0, 26.0), Sense::click());
            let p = ui.painter();
            p.rect_filled(
                r,
                4,
                if sel {
                    color.gamma_multiply(0.18)
                } else {
                    Color32::from_rgb(12, 11, 14)
                },
            );
            p.rect_stroke(
                r,
                4,
                stroke(
                    1.0,
                    if sel {
                        color
                    } else if resp.hovered() {
                        DIM
                    } else {
                        EDGE
                    },
                ),
                StrokeKind::Inside,
            );
            plot(
                p,
                r.shrink2(vec2(6.0, 6.0)),
                40,
                if sel { color } else { DIM },
                1.4,
                |x| wave_value(w, x, 0.4, 0.5),
            );
            if resp.on_hover_text(*name).clicked() {
                setter.begin_set_parameter(param);
                setter.set_parameter(param, w);
                setter.end_set_parameter(param);
            }
        }
    });
}

// ---------------------------------------------------------------- pages

const ROW1: f32 = 238.0;
const ROW2: f32 = 246.0;

fn sound_page(ui: &mut Ui, s: &ParamSetter, st: &mut EditorState) {
    let p = st.params.clone();
    let sh = st.shared.clone();
    let t = ui.input(|i| i.time) as f32;
    let voices = sh.voices.load(Ordering::Relaxed);
    let amp = sh.amp_env.load(Ordering::Relaxed);

    ui.horizontal(|ui| {
        for (osc, title, color) in [(&p.osc_a, "OSC A", EMBER), (&p.osc_b, "OSC B", AMBER)] {
            panel(
                ui,
                s,
                title,
                Some(&osc.on),
                color,
                vec2(362.0, ROW1),
                |ui| {
                    wave_picker(ui, s, &osc.wave, color);
                    let (r, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
                    screen(ui.painter(), r);
                    let (wave, shape, pw) = (osc.wave.value(), osc.shape.value(), osc.pw.value());
                    let uni = osc.unison.value();
                    let drift = if voices > 0 { t * 0.6 } else { 0.0 };
                    for u in 0..uni.min(4) {
                        let off = (u as f32 * 0.13 * osc.detune.value() / 50.0
                            + drift * (u as f32 * 0.07))
                            % 1.0;
                        let a = if u == 0 { 1.0 } else { 0.35 };
                        plot(
                            ui.painter(),
                            r.shrink2(vec2(4.0, 6.0)),
                            160,
                            color.gamma_multiply(a),
                            1.6,
                            |x| {
                                wave_value(wave, (x * 2.0 + off) % 1.0, shape, pw)
                                    * (0.4 + 0.6 * amp.max(0.4))
                            },
                        );
                    }
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 1.0;
                        knob(ui, s, &osc.octave, "Oct", color);
                        knob(ui, s, &osc.semi, "Semi", color);
                        knob_bi(ui, s, &osc.fine, "Fine", color);
                        knob(ui, s, &osc.level, "Level", color);
                        knob_bi(ui, s, &osc.pan, "Pan", color);
                        knob(ui, s, &osc.pw, "PW", color);
                        knob(ui, s, &osc.shape, "Shape", color);
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 1.0;
                        knob(ui, s, &osc.unison, "Unison", color);
                        knob(ui, s, &osc.detune, "Detune", color);
                        knob(ui, s, &osc.spread, "Spread", color);
                        knob(ui, s, &osc.phase, "Phase", color);
                        knob(ui, s, &osc.phase_random, "Ph Rnd", color);
                        ui.vertical(|ui| {
                            ui.add_space(14.0);
                            pill(ui, s, &osc.retrig, "RETRIG", color);
                        });
                    });
                },
            );
        }
        panel(
            ui,
            s,
            "MIX · SUB · NOISE",
            None,
            ROSE,
            vec2(ui.available_width(), ROW1),
            |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(84.0);
                        ui.add_space(6.0);
                        small(ui, "OSC A × OSC B");
                    });
                    knob(ui, s, &p.fm, "FM A>B", ROSE);
                    knob(ui, s, &p.ring, "Ring", ROSE);
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(84.0);
                        ui.horizontal(|ui| {
                            power(ui, s, &p.sub_on, LIME);
                            small(ui, "SUB");
                        });
                        choice(ui, s, &p.sub_wave, 70.0);
                    });
                    knob(ui, s, &p.sub_octave, "Octave", LIME);
                    knob(ui, s, &p.sub_level, "Level", LIME);
                    let (r, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
                    draw_icon(
                        ui.painter(),
                        r,
                        Icon::Sub,
                        if p.sub_on.value() { LIME } else { DIM },
                        amp,
                        t,
                    );
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(84.0);
                        ui.horizontal(|ui| {
                            power(ui, s, &p.noise_on, SKY);
                            small(ui, "NOISE");
                        });
                    });
                    knob(ui, s, &p.noise_level, "Level", SKY);
                    knob(ui, s, &p.noise_color, "Color", SKY);
                    let (r, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
                    let lvl = if p.noise_on.value() { amp } else { 0.0 };
                    draw_icon(
                        ui.painter(),
                        r,
                        Icon::Noise,
                        if p.noise_on.value() { SKY } else { DIM },
                        lvl,
                        t,
                    );
                });
            },
        );
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        panel(
            ui,
            s,
            "FILTER",
            Some(&p.filter_on),
            TEAL,
            vec2(400.0, ROW2),
            |ui| {
                ui.horizontal(|ui| {
                    choice(ui, s, &p.filter_type, 90.0);
                });
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 80.0), Sense::hover());
                filter_view(
                    ui.painter(),
                    r,
                    &p,
                    sh.cutoff_hz.load(Ordering::Relaxed),
                    voices > 0,
                );
                ui.horizontal(|ui| {
                    knob(ui, s, &p.cutoff, "Cutoff", TEAL);
                    knob(ui, s, &p.resonance, "Reso", TEAL);
                    knob(ui, s, &p.filter_drive, "Drive", TEAL);
                    knob_bi(ui, s, &p.filter_env_amount, "Env Amt", TEAL);
                    knob(ui, s, &p.key_track, "Key Trk", TEAL);
                    knob(ui, s, &p.filter_vel, "Vel", TEAL);
                    knob(ui, s, &p.accent, "Accent", TEAL);
                });
            },
        );
        panel(ui, s, "FILTER ENV", None, TEAL, vec2(205.0, ROW2), |ui| {
            env_panel(
                ui,
                s,
                &p.filter_env,
                TEAL,
                sh.filt_env.load(Ordering::Relaxed),
            );
        });
        panel(ui, s, "AMP ENV", None, EMBER, vec2(205.0, ROW2), |ui| {
            env_panel(ui, s, &p.amp_env, EMBER, amp);
        });
        panel(
            ui,
            s,
            "VOICE · PITCH",
            None,
            VIOLET,
            vec2(ui.available_width(), ROW2),
            |ui| {
                ui.horizontal(|ui| {
                    choice(ui, s, &p.voice_mode, 70.0);
                    choice(ui, s, &p.chord, 90.0);
                });
                ui.horizontal(|ui| {
                    knob(ui, s, &p.glide, "Glide", VIOLET);
                    knob(ui, s, &p.bend_range, "Bend", VIOLET);
                    knob(ui, s, &p.vel_sens, "Vel Sens", VIOLET);
                    ui.vertical(|ui| {
                        ui.add_space(14.0);
                        pill(ui, s, &p.glide_always, "GLIDE ALL", VIOLET);
                    });
                });
                ui.separator();
                ui.horizontal(|ui| {
                    power(ui, s, &p.pitch_env_on, VIOLET);
                    small(ui, "PITCH ENV (kicks, toms, zaps)");
                });
                ui.horizontal(|ui| {
                    knob_bi(ui, s, &p.pitch_env_amount, "Amount", VIOLET);
                    knob(ui, s, &p.pitch_env_decay, "Decay", VIOLET);
                    let (r, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
                    screen(ui.painter(), r);
                    let amt = p.pitch_env_amount.value() / 48.0;
                    let dec = (p.pitch_env_decay.value() / 4000.0).sqrt().max(0.02);
                    plot(ui.painter(), r.shrink(4.0), 60, VIOLET, 1.6, |x| {
                        amt * (-x / dec * 0.4).exp()
                    });
                    let live = sh.pitch_env.load(Ordering::Relaxed);
                    if p.pitch_env_on.value() && live.abs() > 0.001 {
                        ui.painter().circle_filled(
                            pos2(
                                r.left() + 6.0,
                                r.center().y - live.clamp(-1.0, 1.0) * r.height() * 0.45,
                            ),
                            3.5,
                            Color32::WHITE,
                        );
                    }
                });
            },
        );
    });
}

fn env_panel(ui: &mut Ui, s: &ParamSetter, e: &EnvParams, color: Color32, live: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 96.0), Sense::hover());
    screen(ui.painter(), r);
    let rr = r.shrink(5.0);
    let norm = |ms: f32| (ms / 10_000.0).powf(0.35);
    let (a, d, sus, rel) = (
        norm(e.attack.value()),
        norm(e.decay.value()),
        e.sustain.value(),
        norm(e.release.value()),
    );
    let total = a + d + 0.35 + rel;
    let w = rr.width() / total.max(0.01);
    let y = |v: f32| rr.bottom() - v * rr.height();
    let pts = vec![
        pos2(rr.left(), y(0.0)),
        pos2(rr.left() + a * w, y(1.0)),
        pos2(rr.left() + (a + d) * w, y(sus)),
        pos2(rr.left() + (a + d + 0.35) * w, y(sus)),
        pos2(rr.right(), y(0.0)),
    ];
    ui.painter().add(Shape::line(pts, stroke(1.8, color)));
    // live level: a glowing line that rides the current envelope output
    if live > 0.001 {
        let ly = y(live.clamp(0.0, 1.0));
        ui.painter()
            .hline(rr.x_range(), ly, stroke(1.0, color.gamma_multiply(0.5)));
        ui.painter()
            .circle_filled(pos2(rr.right() - 4.0, ly), 6.0, color.gamma_multiply(0.3));
        ui.painter()
            .circle_filled(pos2(rr.right() - 4.0, ly), 3.0, Color32::WHITE);
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        knob(ui, s, &e.attack, "A", color);
        knob(ui, s, &e.decay, "D", color);
        knob(ui, s, &e.sustain, "S", color);
        knob(ui, s, &e.release, "R", color);
    });
}

fn filter_view(p: &Painter, r: Rect, params: &StampedeParams, live_cutoff: f32, active: bool) {
    screen(p, r);
    let rr = r.shrink(4.0);
    let res = params.resonance.value();
    let ft = params.filter_type.value();
    let on = params.filter_on.value();
    let draw = |fc: f32, color: Color32, width: f32| {
        let q = 0.6 + res * res * 14.0;
        let n = 120;
        let pts: Vec<Pos2> = (0..=n)
            .map(|i| {
                let x = i as f32 / n as f32;
                let f = 20.0 * 1000f32.powf(x);
                let w = f / fc.max(10.0);
                let w2 = w * w;
                let den = ((1.0 - w2).powi(2) + (w / q).powi(2)).sqrt().max(1e-6);
                let mag = if !on {
                    1.0
                } else {
                    match ft {
                        FilterType::Lp12 => 1.0 / den,
                        FilterType::Lp24 | FilterType::Acid => {
                            let q2 = 0.6 + res * res * 8.0;
                            let d2 = ((1.0 - w2).powi(2) + (w / q2).powi(2)).sqrt().max(1e-6);
                            let d1 = ((1.0 - w2).powi(2) + (w / 0.7).powi(2)).sqrt().max(1e-6);
                            1.0 / (d1 * d2)
                        }
                        FilterType::Hp12 => w2 / den,
                        FilterType::Bp12 => (w / q) / den,
                        FilterType::Notch => (1.0 - w2).abs() / den,
                    }
                };
                let db = 20.0 * mag.max(1e-5).log10();
                let yv = ((db + 36.0) / 54.0).clamp(0.0, 1.0);
                pos2(rr.left() + x * rr.width(), rr.bottom() - yv * rr.height())
            })
            .collect();
        p.add(Shape::line(pts, stroke(width, color)));
    };
    let set = params.cutoff.value();
    draw(
        set,
        TEAL.gamma_multiply(if active { 0.35 } else { 1.0 }),
        1.6,
    );
    if active && on {
        draw(live_cutoff, TEAL, 2.0);
        let x =
            rr.left() + ((live_cutoff / 20.0).max(1.0).log10() / 3.0).clamp(0.0, 1.0) * rr.width();
        p.vline(
            x,
            rr.y_range(),
            stroke(1.0, Color32::WHITE.gamma_multiply(0.4)),
        );
    }
    let label = params
        .cutoff
        .normalized_value_to_string(params.cutoff.unmodulated_normalized_value(), true);
    p.text(
        rr.right_top() + vec2(-2.0, 2.0),
        Align2::RIGHT_TOP,
        label,
        FontId::proportional(10.0),
        DIM,
    );
}

fn groove_page(ui: &mut Ui, s: &ParamSetter, st: &mut EditorState) {
    let p = st.params.clone();
    let sh = st.shared.clone();
    let playing_notes = sh.voices.load(Ordering::Relaxed) > 0;

    ui.horizontal(|ui| {
        panel(
            ui,
            s,
            "GATE · TRANCE CHOP",
            Some(&p.gate_on),
            LIME,
            vec2(546.0, ROW1),
            |ui| {
                ui.horizontal(|ui| {
                    small(ui, "Rate");
                    choice(ui, s, &p.gate_div, 70.0);
                    let lvl = sh.gate_level.load(Ordering::Relaxed);
                    let (r, _) = ui.allocate_exact_size(vec2(120.0, 16.0), Sense::hover());
                    ui.painter().rect_filled(r, 3, Color32::from_rgb(9, 9, 11));
                    if p.gate_on.value() {
                        ui.painter().rect_filled(
                            Rect::from_min_size(r.min, vec2(r.width() * lvl, r.height())),
                            3,
                            LIME.gamma_multiply(0.8),
                        );
                    }
                    small(ui, "click steps · right-click = fill/clear");
                });
                let cur = sh.gate_step.load(Ordering::Relaxed);
                gate_grid(ui, s, &p, cur, p.gate_on.value() && playing_notes);
                ui.horizontal(|ui| {
                    knob(ui, s, &p.gate_steps, "Steps", LIME);
                    knob(ui, s, &p.gate_depth, "Depth", LIME);
                    knob(ui, s, &p.gate_length, "Length", LIME);
                    knob(ui, s, &p.gate_smooth, "Smooth", LIME);
                    knob(ui, s, &p.swing, "Swing", LIME);
                });
            },
        );
        panel(
            ui,
            s,
            "PITCH SEQUENCER",
            Some(&p.pitch_seq_on),
            VIOLET,
            vec2(ui.available_width(), ROW1),
            |ui| {
                ui.horizontal(|ui| {
                    small(ui, "Rate");
                    choice(ui, s, &p.pitch_seq_div, 70.0);
                    small(ui, "drag bars ±24 st · double-click = 0");
                });
                let cur = sh.pseq_step.load(Ordering::Relaxed);
                pitch_grid(ui, s, &p, cur, p.pitch_seq_on.value() && playing_notes);
                ui.horizontal(|ui| {
                    knob(ui, s, &p.pitch_seq_len, "Steps", VIOLET);
                    knob(ui, s, &p.pitch_seq_glide, "Glide", VIOLET);
                });
            },
        );
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        panel(
            ui,
            s,
            "SIDECHAIN · PUMP",
            Some(&p.sc_on),
            ROSE,
            vec2(362.0, ROW2),
            |ui| {
                ui.horizontal(|ui| {
                    choice(ui, s, &p.sc_mode, 120.0);
                    small(ui, "Rate");
                    choice(ui, s, &p.sc_div, 60.0);
                });
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 74.0), Sense::hover());
                sidechain_view(ui.painter(), r, &p, &sh);
                ui.horizontal(|ui| {
                    knob(ui, s, &p.sc_depth, "Depth", ROSE);
                    knob(ui, s, &p.sc_release, "Release", ROSE);
                    knob(ui, s, &p.sc_curve, "Curve", ROSE);
                    knob(ui, s, &p.sc_hold, "Hold", ROSE);
                    knob(ui, s, &p.sc_threshold, "Thresh", ROSE);
                });
                match p.sc_mode.value() {
                    SidechainMode::External | SidechainMode::Both => small(
                        ui,
                        "External: route a kick to Stampede's sidechain input in the FL mixer.",
                    ),
                    SidechainMode::Kick => small(
                        ui,
                        "Ducks on every hit of the built-in kick (KICK page). The kick itself stays dry.",
                    ),
                    SidechainMode::Internal => {}
                }
            },
        );
        for (i, (lfo, title, color)) in [(&p.lfo1, "LFO 1", SKY), (&p.lfo2, "LFO 2", AMBER)]
            .into_iter()
            .enumerate()
        {
            let w = if i == 0 { 362.0 } else { ui.available_width() };
            panel(ui, s, title, Some(&lfo.on), color, vec2(w, ROW2), |ui| {
                ui.horizontal(|ui| {
                    choice(ui, s, &lfo.shape, 80.0);
                    small(ui, "to");
                    choice(ui, s, &lfo.dest, 100.0);
                });
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::hover());
                lfo_view(
                    ui.painter(),
                    r,
                    lfo,
                    sh.lfo_phase[i].load(Ordering::Relaxed),
                    sh.lfo[i].load(Ordering::Relaxed),
                    color,
                );
                ui.horizontal(|ui| {
                    pill(ui, s, &lfo.sync, "SYNC", color);
                    if lfo.sync.value() {
                        choice(ui, s, &lfo.division, 70.0);
                    }
                    pill(ui, s, &lfo.retrig, "RETRIG", color);
                });
                ui.horizontal(|ui| {
                    if !lfo.sync.value() {
                        knob(ui, s, &lfo.rate_hz, "Rate", color);
                    }
                    knob_bi(ui, s, &lfo.amount, "Amount", color);
                    knob(ui, s, &lfo.phase, "Phase", color);
                });
            });
        }
    });
}

fn gate_grid(ui: &mut Ui, s: &ParamSetter, p: &StampedeParams, cur: i32, running: bool) {
    let len = p.gate_steps.value() as usize;
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 74.0), Sense::hover());
    let w = r.width() / NUM_STEPS as f32;
    for (i, step) in p.steps.iter().enumerate() {
        let cell = Rect::from_min_size(
            pos2(r.left() + i as f32 * w, r.top()),
            vec2(w - 4.0, r.height()),
        );
        let resp = ui.interact(cell, ui.id().with(("gate", i)), Sense::click());
        if resp.clicked() {
            s.begin_set_parameter(&step.gate);
            s.set_parameter(&step.gate, !step.gate.value());
            s.end_set_parameter(&step.gate);
        }
        if resp.secondary_clicked() {
            // fill all when this one is off, otherwise clear all
            let v = !step.gate.value();
            for st in p.steps.iter() {
                s.begin_set_parameter(&st.gate);
                s.set_parameter(&st.gate, v);
                s.end_set_parameter(&st.gate);
            }
        }
        let in_len = i < len;
        let on = step.gate.value();
        let is_cur = running && cur == i as i32;
        let pt = ui.painter();
        let base = if i % 4 == 0 {
            Color32::from_rgb(20, 19, 23)
        } else {
            Color32::from_rgb(14, 13, 16)
        };
        pt.rect_filled(cell, 4, base);
        if on && in_len {
            let h = cell.height() * (0.35 + 0.65 * p.gate_length.value());
            let lit = Rect::from_min_max(pos2(cell.left(), cell.bottom() - h), cell.max);
            pt.rect_filled(
                lit,
                4,
                if is_cur {
                    Color32::WHITE
                } else {
                    LIME.gamma_multiply(0.85)
                },
            );
            if is_cur {
                pt.rect_filled(cell.expand(3.0), 6, LIME.gamma_multiply(0.25));
            }
        }
        pt.rect_stroke(
            cell,
            4,
            stroke(
                1.0,
                if is_cur {
                    LIME
                } else if resp.hovered() {
                    DIM
                } else {
                    EDGE
                },
            ),
            StrokeKind::Inside,
        );
        if !in_len {
            pt.rect_filled(cell, 4, BG.gamma_multiply(0.7));
        }
        pt.text(
            pos2(cell.center().x, cell.top() + 8.0),
            Align2::CENTER_CENTER,
            format!("{}", i + 1),
            FontId::proportional(9.0),
            if in_len { DIM } else { EDGE },
        );
    }
}

fn pitch_grid(ui: &mut Ui, s: &ParamSetter, p: &StampedeParams, cur: i32, running: bool) {
    let len = p.pitch_seq_len.value() as usize;
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 120.0), Sense::hover());
    let w = r.width() / NUM_STEPS as f32;
    let mid = r.center().y;
    ui.painter().hline(r.x_range(), mid, stroke(1.0, EDGE));
    for (i, step) in p.steps.iter().enumerate() {
        let cell = Rect::from_min_size(
            pos2(r.left() + i as f32 * w, r.top()),
            vec2(w - 4.0, r.height()),
        );
        let resp = ui.interact(cell, ui.id().with(("pitch", i)), Sense::click_and_drag());
        let param = &step.pitch;
        if resp.double_clicked() {
            s.begin_set_parameter(param);
            s.set_parameter(param, 0);
            s.end_set_parameter(param);
        } else if resp.drag_started() {
            s.begin_set_parameter(param);
        }
        if resp.dragged() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let v = (((mid - pos.y) / (r.height() * 0.5)) * 24.0)
                    .round()
                    .clamp(-24.0, 24.0) as i32;
                if v != param.value() {
                    s.set_parameter(param, v);
                }
            }
        }
        if resp.drag_stopped() {
            s.end_set_parameter(param);
        }
        let v = param.value();
        let in_len = i < len;
        let is_cur = running && cur == i as i32;
        let pt = ui.painter();
        pt.rect_filled(
            cell,
            3,
            if i % 4 == 0 {
                Color32::from_rgb(20, 19, 23)
            } else {
                Color32::from_rgb(14, 13, 16)
            },
        );
        let y = mid - v as f32 / 24.0 * r.height() * 0.5;
        let bar = Rect::from_two_pos(
            pos2(cell.left() + 2.0, mid),
            pos2(cell.right() - 2.0, if v == 0 { mid - 2.0 } else { y }),
        );
        let col = if is_cur {
            Color32::WHITE
        } else if in_len {
            VIOLET
        } else {
            EDGE
        };
        pt.rect_filled(bar, 2, col);
        if is_cur {
            pt.circle_filled(pos2(cell.center().x, y), 7.0, VIOLET.gamma_multiply(0.35));
        }
        if v != 0 || resp.hovered() {
            pt.text(
                pos2(cell.center().x, if v >= 0 { y - 8.0 } else { y + 8.0 }),
                Align2::CENTER_CENTER,
                format!("{v:+}"),
                FontId::proportional(9.0),
                if in_len { TEXT } else { DIM },
            );
        }
        if !in_len {
            pt.rect_filled(cell, 3, BG.gamma_multiply(0.6));
        }
    }
}

fn sidechain_view(p: &Painter, r: Rect, params: &StampedeParams, sh: &Shared) {
    screen(p, r);
    let rr = r.shrink(5.0);
    let depth = params.sc_depth.value();
    let rel = params.sc_release.value().max(0.02);
    let curve = params.sc_curve.value();
    let hold = params.sc_hold.value();
    let on = params.sc_on.value();
    let shape = |x: f32| {
        let f = x.fract();
        let k = if f < hold * 0.5 {
            0.0
        } else {
            ((f - hold * 0.5) / rel).min(1.0)
        };
        1.0 - depth * (1.0 - k).powf(curve)
    };
    // two pump cycles; the playhead runs with the host beat
    let pts: Vec<Pos2> = (0..=120)
        .map(|i| {
            let x = i as f32 / 120.0;
            pos2(
                rr.left() + x * rr.width(),
                rr.bottom() - shape(x * 2.0) * rr.height(),
            )
        })
        .collect();
    p.add(Shape::line(pts, stroke(1.8, if on { ROSE } else { DIM })));
    let div = params.sc_div.value().beats() as f32;
    let beat = sh.beat.load(Ordering::Relaxed);
    let phase = (beat / div).rem_euclid(2.0) / 2.0;
    let duck = sh.duck.load(Ordering::Relaxed);
    if on && sh.playing.load(Ordering::Relaxed) {
        let x = rr.left() + phase * rr.width();
        p.vline(
            x,
            rr.y_range(),
            stroke(1.0, Color32::WHITE.gamma_multiply(0.3)),
        );
        p.circle_filled(
            pos2(x, rr.bottom() - duck * rr.height()),
            4.0,
            Color32::WHITE,
        );
    }
    // gain-reduction meter
    let m = Rect::from_min_size(
        pos2(r.right() - 8.0, r.top() + 4.0),
        vec2(4.0, r.height() - 8.0),
    );
    p.rect_filled(m, 1, Color32::from_rgb(20, 20, 24));
    if on {
        let gr = (1.0 - duck).clamp(0.0, 1.0);
        p.rect_filled(
            Rect::from_min_size(m.min, vec2(4.0, m.height() * gr)),
            1,
            ROSE,
        );
        let ext = sh.ext_level.load(Ordering::Relaxed).clamp(0.0, 1.0);
        if params.sc_mode.value() != SidechainMode::Internal && ext > 0.01 {
            p.circle_filled(
                pos2(r.left() + 10.0, r.top() + 10.0),
                3.0 + ext * 3.0,
                AMBER,
            );
        }
    }
}

fn lfo_view(p: &Painter, r: Rect, lfo: &LfoParams, phase: f32, value: f32, color: Color32) {
    screen(p, r);
    let rr = r.shrink2(vec2(5.0, 8.0));
    let shape = lfo.shape.value();
    let amt = lfo.amount.value();
    let f = |x: f32| -> f32 {
        let s = match shape {
            LfoShape::Sine => (TAU * x).sin(),
            LfoShape::Triangle => 1.0 - 4.0 * ((x + 0.25).fract() - 0.5).abs(),
            LfoShape::SawUp => 2.0 * x - 1.0,
            LfoShape::SawDown => 1.0 - 2.0 * x,
            LfoShape::Square => {
                if x < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            LfoShape::SampleHold => {
                let k = (x * 8.0) as u32;
                (((k.wrapping_mul(2654435761) >> 8) & 0xff) as f32 / 127.5) - 1.0
            }
        };
        s * if amt >= 0.0 {
            amt.max(0.15)
        } else {
            amt.min(-0.15)
        }
    };
    plot(p, rr, 120, color.gamma_multiply(0.7), 1.6, f);
    if lfo.on.value() {
        let x = phase.rem_euclid(1.0);
        let px = rr.left() + x * rr.width();
        let py = rr.center().y - value.clamp(-1.0, 1.0) * rr.height() * 0.5;
        p.vline(px, rr.y_range(), stroke(1.0, color.gamma_multiply(0.25)));
        p.circle_filled(pos2(px, py), 7.0, color.gamma_multiply(0.3));
        p.circle_filled(pos2(px, py), 3.5, Color32::WHITE);
    }
}

fn fx_page(ui: &mut Ui, s: &ParamSetter, st: &mut EditorState) {
    let p = st.params.clone();
    let sh = st.shared.clone();
    let t = ui.input(|i| i.time) as f32;
    let w = (ui.available_width() - 18.0) / 4.0;

    ui.horizontal(|ui| {
        panel(
            ui,
            s,
            "DRIVE",
            Some(&p.drive_on),
            EMBER,
            vec2(w, ROW1),
            |ui| {
                choice(ui, s, &p.drive_type, 100.0);
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 80.0), Sense::hover());
                screen(ui.painter(), r);
                let amt = p.drive_amount.value();
                let ty = p.drive_type.value();
                let lvl = sh.drive_level.load(Ordering::Relaxed);
                plot(
                    ui.painter(),
                    r.shrink(6.0),
                    120,
                    EMBER.gamma_multiply(0.3),
                    1.2,
                    |x| (TAU * x).sin() * 0.8,
                );
                plot(ui.painter(), r.shrink(6.0), 120, EMBER, 1.8, |x| {
                    let v = (TAU * x).sin() * 0.8 * (1.0 + amt * 8.0);
                    match ty {
                        DriveType::Soft => v.tanh(),
                        DriveType::Hard | DriveType::Clip808 => v.clamp(-0.85, 0.85),
                        DriveType::Fold => (v * PI * 0.5).sin(),
                        DriveType::Crush => {
                            (v.tanh() * (2.0 + (1.0 - amt) * 14.0)).round()
                                / (2.0 + (1.0 - amt) * 14.0)
                        }
                        DriveType::Rectify => v.tanh().abs() * 2.0 - 1.0,
                    }
                });
                if lvl > 0.01 {
                    ui.painter().rect_stroke(
                        r,
                        5,
                        stroke(1.0 + lvl * 2.0, EMBER.gamma_multiply(lvl.min(1.0))),
                        StrokeKind::Inside,
                    );
                }
                ui.horizontal(|ui| {
                    knob(ui, s, &p.drive_amount, "Amount", EMBER);
                    knob(ui, s, &p.drive_tone, "Tone", EMBER);
                    knob(ui, s, &p.drive_mix, "Mix", EMBER);
                });
            },
        );
        panel(
            ui,
            s,
            "PHASER",
            Some(&p.phaser_on),
            VIOLET,
            vec2(w, ROW1),
            |ui| {
                ui.horizontal(|ui| {
                    small(ui, "Rate");
                    choice(ui, s, &p.phaser_div, 70.0);
                });
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 80.0), Sense::hover());
                screen(ui.painter(), r);
                let rate = p.phaser_div.value().beats() as f32;
                let beat = sh.beat.load(Ordering::Relaxed);
                let sweep = 0.5 + 0.5 * (TAU * beat / rate).sin() * p.phaser_depth.value();
                let stages = p.phaser_stages.value();
                let rr = r.shrink(6.0);
                for k in 0..(stages / 2).max(1) {
                    let x = rr.left() + rr.width() * (sweep * 0.6 + k as f32 * 0.12).fract();
                    ui.painter().vline(
                        x,
                        rr.y_range(),
                        stroke(
                            2.0,
                            VIOLET.gamma_multiply(0.3 + 0.7 * p.phaser_feedback.value()),
                        ),
                    );
                }
                ui.horizontal(|ui| {
                    knob(ui, s, &p.phaser_depth, "Depth", VIOLET);
                    knob(ui, s, &p.phaser_feedback, "Fdbk", VIOLET);
                    knob(ui, s, &p.phaser_stages, "Stages", VIOLET);
                    knob(ui, s, &p.phaser_mix, "Mix", VIOLET);
                });
            },
        );
        panel(
            ui,
            s,
            "DELAY",
            Some(&p.delay_on),
            SKY,
            vec2(w, ROW1),
            |ui| {
                ui.horizontal(|ui| {
                    small(ui, "Time");
                    choice(ui, s, &p.delay_div, 70.0);
                    pill(ui, s, &p.delay_pingpong, "PING-PONG", SKY);
                });
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 80.0), Sense::hover());
                screen(ui.painter(), r);
                let fb = p.delay_feedback.value();
                let pp = p.delay_pingpong.value();
                let lvl = sh.delay_level.load(Ordering::Relaxed);
                let rr = r.shrink(6.0);
                for k in 0..8 {
                    let a = fb.powi(k);
                    let x = rr.left() + 6.0 + k as f32 * (rr.width() - 12.0) / 8.0;
                    let h = rr.height() * a * (0.6 + 0.4 * lvl.min(1.0));
                    let yoff = if pp {
                        if k % 2 == 0 {
                            -rr.height() * 0.15
                        } else {
                            rr.height() * 0.15
                        }
                    } else {
                        0.0
                    };
                    let c = rr.center().y + yoff;
                    ui.painter().line_segment(
                        [pos2(x, c - h / 2.0), pos2(x, c + h / 2.0)],
                        stroke(4.0, SKY.gamma_multiply(0.3 + 0.7 * a)),
                    );
                }
                ui.horizontal(|ui| {
                    knob(ui, s, &p.delay_feedback, "Fdbk", SKY);
                    knob(ui, s, &p.delay_tone, "Tone", SKY);
                    knob(ui, s, &p.delay_mix, "Mix", SKY);
                });
            },
        );
        panel(
            ui,
            s,
            "REVERB",
            Some(&p.reverb_on),
            TEAL,
            vec2(ui.available_width(), ROW1),
            |ui| {
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 102.0), Sense::hover());
                screen(ui.painter(), r);
                draw_icon(
                    &ui.painter().with_clip_rect(r),
                    r,
                    Icon::Reverb,
                    TEAL,
                    sh.reverb_level
                        .load(Ordering::Relaxed)
                        .max(p.reverb_size.value() * 0.5),
                    t,
                );
                ui.horizontal(|ui| {
                    knob(ui, s, &p.reverb_size, "Size", TEAL);
                    knob(ui, s, &p.reverb_damp, "Damp", TEAL);
                    knob(ui, s, &p.reverb_lowcut, "Low Cut", TEAL);
                    knob(ui, s, &p.reverb_mix, "Mix", TEAL);
                });
            },
        );
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        panel(ui, s, "OUTPUT", None, AMBER, vec2(362.0, ROW2), |ui| {
            ui.horizontal(|ui| {
                knob(ui, s, &p.width, "Width", AMBER);
                knob(ui, s, &p.master, "Master", AMBER);
                let (r, _) = ui.allocate_exact_size(vec2(60.0, 150.0), Sense::hover());
                for ch in 0..2 {
                    let pk = sh.peak[ch].load(Ordering::Relaxed);
                    let db = util::gain_to_db(pk.max(1e-5));
                    let v = ((db + 48.0) / 54.0).clamp(0.0, 1.0);
                    let m = Rect::from_min_size(
                        pos2(r.left() + 6.0 + ch as f32 * 18.0, r.top()),
                        vec2(12.0, r.height()),
                    );
                    ui.painter().rect_filled(m, 2, Color32::from_rgb(9, 9, 11));
                    let lit =
                        Rect::from_min_max(pos2(m.left(), m.bottom() - m.height() * v), m.max);
                    let col = if db > -0.5 {
                        ROSE
                    } else if db > -6.0 {
                        AMBER
                    } else {
                        LIME
                    };
                    ui.painter().rect_filled(lit, 2, col);
                }
            });
            small(ui, "Width 0% = mono, 200% = extra wide.");
        });
        panel(
            ui,
            s,
            "SIGNAL FLOW",
            None,
            DIM,
            vec2(ui.available_width(), ROW2),
            |ui| {
                let (r, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
                signal_flow(ui.painter(), r, &p, &sh, t);
            },
        );
    });
}

/// The chain drawn left to right with each block lit when it's on and pulsing with its level.
fn signal_flow(p: &Painter, r: Rect, params: &StampedeParams, sh: &Shared, t: f32) {
    let amp = sh.amp_env.load(Ordering::Relaxed);
    let blocks: [(&str, bool, f32, Color32); 9] = [
        (
            "OSC",
            params.osc_a.on.value() || params.osc_b.on.value(),
            amp,
            EMBER,
        ),
        ("FILTER", params.filter_on.value(), amp, TEAL),
        ("AMP", true, amp, EMBER),
        (
            "GATE",
            params.gate_on.value(),
            sh.gate_level.load(Ordering::Relaxed),
            LIME,
        ),
        (
            "PUMP",
            params.sc_on.value(),
            1.0 - sh.duck.load(Ordering::Relaxed),
            ROSE,
        ),
        (
            "DRIVE",
            params.drive_on.value(),
            sh.drive_level.load(Ordering::Relaxed),
            EMBER,
        ),
        ("PHASER", params.phaser_on.value(), amp, VIOLET),
        (
            "DELAY",
            params.delay_on.value(),
            sh.delay_level.load(Ordering::Relaxed),
            SKY,
        ),
        (
            "REVERB",
            params.reverb_on.value(),
            sh.reverb_level.load(Ordering::Relaxed),
            TEAL,
        ),
    ];
    let n = blocks.len() as f32;
    let bw = (r.width() - 20.0) / n;
    let y = r.center().y - 10.0;
    for (i, (name, on, lvl, col)) in blocks.iter().enumerate() {
        let c = pos2(r.left() + 10.0 + bw * (i as f32 + 0.5), y);
        if i > 0 {
            let prev = pos2(c.x - bw, y);
            p.line_segment(
                [prev + vec2(22.0, 0.0), c - vec2(22.0, 0.0)],
                stroke(1.5, EDGE),
            );
            // signal dots travelling along the wire
            if amp > 0.01 {
                let k = (t * 1.5 + i as f32 * 0.1).fract();
                p.circle_filled(
                    pos2(prev.x + 22.0 + k * (bw - 44.0), y),
                    2.0,
                    TEXT.gamma_multiply(amp),
                );
            }
        }
        let rect = Rect::from_center_size(c, vec2(44.0, 44.0));
        let glow = if *on { lvl.clamp(0.0, 1.0) } else { 0.0 };
        if glow > 0.02 {
            p.rect_filled(
                rect.expand(3.0 + glow * 3.0),
                10,
                col.gamma_multiply(0.18 * glow),
            );
        }
        p.rect_filled(
            rect,
            8,
            if *on {
                PANEL_HI
            } else {
                Color32::from_rgb(16, 15, 18)
            },
        );
        p.rect_stroke(
            rect,
            8,
            stroke(1.0, if *on { *col } else { EDGE }),
            StrokeKind::Inside,
        );
        p.text(
            pos2(c.x, rect.bottom() + 10.0),
            Align2::CENTER_CENTER,
            *name,
            FontId::proportional(9.0),
            if *on { TEXT } else { DIM },
        );
        p.circle_filled(
            c,
            5.0 + glow * 6.0,
            if *on {
                col.gamma_multiply(0.4 + 0.6 * glow)
            } else {
                EDGE
            },
        );
    }
}

// ---------------------------------------------------------------- preset browser

fn browser(ui: &mut Ui, s: &ParamSetter, st: &mut EditorState) {
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 8, PANEL);
    ui.painter().rect_stroke(
        rect,
        8,
        stroke(1.0, EMBER.gamma_multiply(0.5)),
        StrokeKind::Inside,
    );
    let inner = rect.shrink(10.0);
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    let ctx = ui.ctx().clone();
    ui.horizontal(|ui| {
        // categories
        ui.vertical(|ui| {
            ui.set_width(180.0);
            ui.label(egui::RichText::new("CATEGORIES").size(11.0).color(DIM));
            for (i, c) in presets::CATEGORIES.iter().enumerate() {
                let count = st.presets.iter().filter(|p| p.category == *c).count();
                let sel = st.browser_cat == i;
                let b = egui::Button::new(
                    egui::RichText::new(format!("{c}  ({count})")).color(if sel {
                        Color32::BLACK
                    } else {
                        TEXT
                    }),
                )
                .fill(if sel { EMBER } else { PANEL_HI })
                .min_size(vec2(176.0, 24.0));
                if ui.add(b).clicked() {
                    st.browser_cat = i;
                }
            }
            ui.add_space(12.0);
            ui.label(
                egui::RichText::new("SAVE CURRENT SOUND")
                    .size(11.0)
                    .color(DIM),
            );
            ui.add(
                egui::TextEdit::singleline(&mut st.save_name)
                    .hint_text("Preset name")
                    .desired_width(176.0),
            );
            if ui
                .add(egui::Button::new("Save as user preset").min_size(vec2(176.0, 24.0)))
                .clicked()
            {
                let name = st.save_name.clone();
                match st.save_current(&name) {
                    Ok(()) => {
                        st.toast(&ctx, format!("Saved \"{}\"", name.trim()));
                        st.browser_cat = presets::CATEGORIES.len() - 1;
                        st.save_name.clear();
                    }
                    Err(e) => st.toast(&ctx, format!("Couldn't save: {e}")),
                }
            }
            ui.add_space(12.0);
            if ui
                .add(egui::Button::new("Close browser").min_size(vec2(176.0, 24.0)))
                .clicked()
            {
                st.browser_open = false;
            }
        });
        ui.separator();
        // presets in the selected category
        let cat = presets::CATEGORIES[st.browser_cat];
        let current = st.params.preset_name.read().clone();
        let mut load = None;
        let mut delete = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical(|ui| {
                let items: Vec<usize> = (0..st.presets.len())
                    .filter(|&i| st.presets[i].category == cat)
                    .collect();
                if items.is_empty() {
                    ui.colored_label(
                        DIM,
                        "Nothing here yet. Shape a sound and save it on the left.",
                    );
                }
                for i in items {
                    let e = &st.presets[i];
                    let sel = e.name == current;
                    let (r, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
                    let p = ui.painter();
                    p.rect_filled(
                        r,
                        6,
                        if sel {
                            EMBER.gamma_multiply(0.18)
                        } else if resp.hovered() {
                            PANEL_HI
                        } else {
                            Color32::TRANSPARENT
                        },
                    );
                    if sel {
                        p.rect_filled(Rect::from_min_size(r.min, vec2(3.0, r.height())), 1, EMBER);
                    }
                    p.text(
                        r.left_top() + vec2(12.0, 6.0),
                        Align2::LEFT_TOP,
                        &e.name,
                        FontId::proportional(14.0),
                        if sel { EMBER } else { TEXT },
                    );
                    p.text(
                        r.left_top() + vec2(12.0, 24.0),
                        Align2::LEFT_TOP,
                        &e.description,
                        FontId::proportional(11.0),
                        DIM,
                    );
                    if resp.clicked() {
                        load = Some(i);
                    }
                    if e.user {
                        resp.context_menu(|ui| {
                            if ui.button("Delete preset").clicked() {
                                delete = Some(i);
                                ui.close_menu();
                            }
                        });
                    }
                }
            });
        });
        if let Some(i) = load {
            st.load(s, i);
        }
        if let Some(i) = delete {
            st.delete_user(i);
        }
    });
}

// ---------------------------------------------------------------- footer

fn footer(ui: &mut Ui, s: &ParamSetter, st: &mut EditorState) {
    let p = st.params.clone();
    let sh = st.shared.clone();
    let t = ui.input(|i| i.time) as f32;
    let amp = sh.amp_env.load(Ordering::Relaxed);
    let voiced = |on: bool| if on { amp } else { 0.0 };
    let lfo_pos = |i: usize| sh.lfo_phase[i].load(Ordering::Relaxed).rem_euclid(1.0);

    ui.horizontal(|ui| {
        // The rack: one lit tile per module (two rows); click a tile to switch the module.
        let x = &p.x;
        let lit = |v: f32| v.clamp(0.0, 1.0);
        let lanes_lvl = (0..4).map(|i| sh.lane_value[i].load(Ordering::Relaxed)).fold(0.0f32, f32::max);
        let perc_lvl = (0..6).map(|i| sh.perc_flash[i].load(Ordering::Relaxed)).fold(0.0f32, f32::max);
        let tiles: Vec<(&str, Icon, &BoolParam, Color32, f32)> = vec![
            ("OSC A", Icon::Saw, &p.osc_a.on, EMBER, voiced(p.osc_a.on.value())),
            ("OSC B", Icon::Square, &p.osc_b.on, AMBER, voiced(p.osc_b.on.value())),
            ("SUB", Icon::Sub, &p.sub_on, LIME, voiced(p.sub_on.value())),
            ("NOISE", Icon::Noise, &p.noise_on, SKY, voiced(p.noise_on.value())),
            ("FILTER", Icon::Filter, &p.filter_on, TEAL, (sh.cutoff_hz.load(Ordering::Relaxed) / 20000.0).sqrt()),
            ("P.ENV", Icon::Env, &p.pitch_env_on, VIOLET, sh.pitch_env.load(Ordering::Relaxed).abs().min(1.0)),
            ("LFO 1", Icon::Lfo, &p.lfo1.on, SKY, lfo_pos(0)),
            ("LFO 2", Icon::Lfo, &p.lfo2.on, AMBER, lfo_pos(1)),
            ("GATE", Icon::Gate, &p.gate_on, LIME, sh.gate_level.load(Ordering::Relaxed) * amp.min(1.0)),
            ("P.SEQ", Icon::Steps, &p.pitch_seq_on, VIOLET, amp),
            ("PUMP", Icon::Pump, &p.sc_on, ROSE, 1.0 - sh.duck.load(Ordering::Relaxed)),
            ("DRIVE", Icon::Drive, &p.drive_on, EMBER, sh.drive_level.load(Ordering::Relaxed)),
            ("PHASER", Icon::Phaser, &p.phaser_on, VIOLET, voiced(p.phaser_on.value())),
            ("DELAY", Icon::Delay, &p.delay_on, SKY, sh.delay_level.load(Ordering::Relaxed)),
            ("REVERB", Icon::Reverb, &p.reverb_on, TEAL, sh.reverb_level.load(Ordering::Relaxed)),
            ("SYNTH", Icon::Saw, &x.mixer.synth_on, EMBER, amp),
            ("KICK", Icon::Pump, &x.kick.on, AMBER, sh.kick_env.load(Ordering::Relaxed)),
            ("RUMBLE", Icon::Reverb, &x.rumble.on, VIOLET, lit(sh.rumble_level.load(Ordering::Relaxed) * 4.0)),
            ("SUB+", Icon::Sub, &x.subharm.on, LIME, lit(sh.sub_level.load(Ordering::Relaxed) * 8.0)),
            ("PERC", Icon::Steps, &x.perc.on, AMBER, perc_lvl),
            ("RESO", Icon::Filter, &x.reso.on, TEAL, lit(sh.reso_level.load(Ordering::Relaxed) * 5.0)),
            ("VOCAL", Icon::Sub, &x.vox.on, SKY, lit(sh.vox_level.load(Ordering::Relaxed) * 6.0)),
            ("RITUAL", Icon::Gate, &x.ritual.on, ROSE, lit(sh.vox_level.load(Ordering::Relaxed) * 6.0)),
            ("LANE 1", Icon::Steps, &x.lanes[0].on, LIME, lanes_lvl),
            ("EVOLVE", Icon::Lfo, &x.evolve.on, VIOLET, (sh.beat.load(Ordering::Relaxed) / 16.0).fract()),
            ("ACCENT", Icon::Env, &x.accent.on, ROSE, sh.accent.load(Ordering::Relaxed)),
            ("TRANS", Icon::Env, &x.transient.on, SKY, lit(sh.transient_gain.load(Ordering::Relaxed))),
            ("FOLD", Icon::Drive, &x.fold.on, EMBER, lit(sh.fold_level.load(Ordering::Relaxed) * 4.0)),
            ("METAL", Icon::Phaser, &x.metal.on, TEAL, lit(sh.metal_level.load(Ordering::Relaxed) * 6.0)),
            ("MB DRV", Icon::Drive, &x.mbdrive.on, ROSE, lit(sh.mb_level[1].load(Ordering::Relaxed) * 20.0)),
            ("GRAIN", Icon::Noise, &x.granular.on, VIOLET, lit(sh.grain_level.load(Ordering::Relaxed) * 3.0)),
            ("FREEZE", Icon::Filter, &x.freeze.on, SKY, lit(sh.freeze_level.load(Ordering::Relaxed) * 4.0)),
            ("MOTION", Icon::Lfo, &x.stereo.on, TEAL, sh.motion_pan.load(Ordering::Relaxed).abs()),
        ];
        let per_row = tiles.len().div_ceil(2);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
            for row in tiles.chunks(per_row) {
                ui.horizontal(|ui| {
                    for (name, icon, param, col, lvl) in row {
                        let (name, icon, param, col, lvl) = (*name, *icon, *param, *col, *lvl);
                        let (r, resp) = ui.allocate_exact_size(vec2(47.0, 27.0), Sense::click());
                        let on = param.value();
                        if resp.clicked() {
                            s.begin_set_parameter(param);
                            s.set_parameter(param, !on);
                            s.end_set_parameter(param);
                        }
                        let pt = ui.painter();
                        let lvl = lvl.clamp(0.0, 1.0);
                        pt.rect_filled(r, 5, if on { PANEL_HI } else { PANEL });
                        if on && lvl > 0.02 && !matches!(icon, Icon::Lfo) {
                            pt.rect_stroke(r.expand(1.0), 6, stroke(1.0 + 1.5 * lvl, col.gamma_multiply(0.6 * lvl)), StrokeKind::Outside);
                        }
                        pt.rect_stroke(r, 5, stroke(1.0, if on { col.gamma_multiply(0.7) } else { EDGE }), StrokeKind::Inside);
                        let icon_r = Rect::from_min_size(r.min + vec2(2.0, 0.0), vec2(r.width() - 4.0, 16.0));
                        draw_icon(pt, icon_r, icon, if on { col } else { DIM.gamma_multiply(0.5) }, if on { lvl } else { 0.0 }, t);
                        pt.circle_filled(pos2(r.left() + 5.0, r.bottom() - 6.0), 2.0, if on { col } else { EDGE });
                        pt.text(
                            pos2(r.center().x + 3.0, r.bottom() - 6.0),
                            Align2::CENTER_CENTER,
                            name,
                            FontId::proportional(8.0),
                            if on { TEXT } else { DIM },
                        );
                        resp.on_hover_text(format!("{name}: click to switch {}", if on { "off" } else { "on" }));
                    }
                });
            }
        });

        // Scope
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
        screen(ui.painter(), r);
        let n = st.scope.len();
        sh.read_scope(&mut st.scope);
        let peak = st
            .scope
            .iter()
            .fold(0.0f32, |m, v| m.max(v.abs()))
            .max(0.25);
        let rr = r.shrink2(vec2(4.0, 4.0));
        let pts: Vec<Pos2> = st
            .scope
            .iter()
            .enumerate()
            .map(|(i, v)| {
                pos2(
                    rr.left() + i as f32 / (n - 1) as f32 * rr.width(),
                    rr.center().y - (v / peak) * rr.height() * 0.5,
                )
            })
            .collect();
        ui.painter().add(Shape::line(pts, stroke(1.4, AMBER)));
        let voices = sh.voices.load(Ordering::Relaxed);
        ui.painter().text(
            rr.right_top(),
            Align2::RIGHT_TOP,
            format!("{voices} voices"),
            FontId::proportional(9.0),
            DIM,
        );
    });
    ui.add_space(4.0);
    keyboard(ui, &sh, &p);
}

fn keyboard(ui: &mut Ui, sh: &Shared, p: &StampedeParams) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
    let pt = ui.painter();
    let (lo, hi) = (24u8, 108u8); // C1..C8
    let whites: Vec<u8> = (lo..hi).filter(|n| !is_black(*n)).collect();
    let ww = r.width() / whites.len() as f32;
    let chord = p.chord.value().intervals();
    for (i, &n) in whites.iter().enumerate() {
        let k = Rect::from_min_size(
            pos2(r.left() + i as f32 * ww, r.top()),
            vec2(ww - 1.0, r.height()),
        );
        let held = sh.note_held(n);
        pt.rect_filled(
            k,
            CornerRadius {
                nw: 0,
                ne: 0,
                sw: 3,
                se: 3,
            },
            if held {
                EMBER
            } else {
                Color32::from_rgb(200, 194, 186)
            },
        );
        if n % 12 == 0 {
            pt.text(
                pos2(k.center().x, k.bottom() - 6.0),
                Align2::CENTER_CENTER,
                format!("C{}", n as i32 / 12 - 1),
                FontId::proportional(8.0),
                if held { Color32::BLACK } else { DIM },
            );
        }
    }
    let mut wi = 0usize;
    for n in lo..hi {
        if !is_black(n) {
            wi += 1;
            continue;
        }
        let x = r.left() + wi as f32 * ww;
        let k = Rect::from_center_size(
            pos2(x - 0.5, r.top() + r.height() * 0.3),
            vec2(ww * 0.62, r.height() * 0.6),
        );
        pt.rect_filled(
            k,
            CornerRadius {
                nw: 0,
                ne: 0,
                sw: 2,
                se: 2,
            },
            if sh.note_held(n) {
                EMBER
            } else {
                Color32::from_rgb(22, 20, 24)
            },
        );
    }
    if chord.len() > 1 {
        let names: Vec<String> = chord.iter().map(|i| format!("{i:+}")).collect();
        pt.text(
            r.right_top() + vec2(-4.0, -1.0),
            Align2::RIGHT_BOTTOM,
            format!("chord {}", names.join(" ")),
            FontId::proportional(9.0),
            VIOLET,
        );
    }
}

fn is_black(n: u8) -> bool {
    matches!(n % 12, 1 | 3 | 6 | 8 | 10)
}

fn stroke(width: f32, color: Color32) -> Stroke {
    Stroke::new(width, color)
}

//! Editor pages for the expansion engines: KICK, PERC, VOX, SEQ, MOD, SHAPE and SPACE, plus the
//! shared step-grid / step-property widgets and the morph, variation and motion-recorder logic.
//! This is a child module of `editor`, so it uses the same palette, knobs and panels.

use super::*;
use crate::dsp::hash_unit;
use crate::patterns::*;
use crate::xparams::*;
use nih_plug::prelude::Enum;

// ---------------------------------------------------------------- editor-side state

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Prop {
    Level,
    Prob,
    Len,
    Ratchet,
    Micro,
    Vowel,
    Pitch,
    Formant,
    Breath,
    Rough,
}

impl Prop {
    fn name(self) -> &'static str {
        match self {
            Prop::Level => "Velocity",
            Prop::Prob => "Chance",
            Prop::Len => "Gate",
            Prop::Ratchet => "Ratchet",
            Prop::Micro => "Timing",
            Prop::Vowel => "Vowel",
            Prop::Pitch => "Pitch",
            Prop::Formant => "Formant",
            Prop::Breath => "Breath",
            Prop::Rough => "Rough",
        }
    }
    fn help(self) -> &'static str {
        match self {
            Prop::Level => "Velocity / value of each step",
            Prop::Prob => "Chance that the step plays (reproducible: the same bar always plays the same way)",
            Prop::Len => "Gate length of the step",
            Prop::Ratchet => "1-4 hits inside the step",
            Prop::Micro => "Microtiming: push the step early (down) or late (up)",
            Prop::Vowel => "Vowel of the step: A E I O U",
            Prop::Pitch => "Pitch of the step in semitones from the root",
            Prop::Formant => "Formant shift of the step",
            Prop::Breath => "Breathiness of the step",
            Prop::Rough => "Roughness of the step",
        }
    }
    /// Bipolar properties draw from the centre line.
    fn bipolar(self) -> bool {
        matches!(self, Prop::Micro | Prop::Pitch | Prop::Formant)
    }
}

const TRIG_PROPS: [Prop; 5] = [Prop::Level, Prop::Prob, Prop::Ratchet, Prop::Micro, Prop::Len];
const MOD_PROPS: [Prop; 4] = [Prop::Level, Prop::Prob, Prop::Len, Prop::Ratchet];
const VOX_PROPS: [Prop; 9] = [
    Prop::Vowel,
    Prop::Pitch,
    Prop::Level,
    Prop::Len,
    Prop::Prob,
    Prop::Formant,
    Prop::Breath,
    Prop::Rough,
    Prop::Micro,
];

/// Which modules the variation engine may touch.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Group {
    Synth,
    Kick,
    Rumble,
    Reso,
    Perc,
    Vocal,
    Fx,
    Mod,
    Session,
}

const GROUPS: [(Group, &str); 8] = [
    (Group::Synth, "Synth"),
    (Group::Kick, "Kick"),
    (Group::Rumble, "Rumble"),
    (Group::Reso, "Resonator"),
    (Group::Perc, "Percussion"),
    (Group::Vocal, "Vocal"),
    (Group::Fx, "Effects"),
    (Group::Mod, "Lanes / Mod"),
];

pub(super) struct XState {
    pub perc_lane: usize,
    pub perc_prop: Prop,
    pub mod_lane: usize,
    pub mod_prop: Prop,
    pub vox_prop: Prop,
    pub var_amount: f32,
    pub var_groups: [bool; 8],
    pub lock_pitch: bool,
    pub lock_rhythm: bool,
    pub lock_levels: bool,
    pub var_switches: bool,
    pub var_seed: u32,
    pub undo: Vec<Snapshot>,
    pub variations: Vec<Option<Snapshot>>,
    pub last_morph: f32,
    pub rec_armed: [bool; MOTION_SLOTS],
    pub rec_replace: bool,
    pub pad: [f32; MOTION_SLOTS],
    pub pad_touch: [bool; MOTION_SLOTS],
    pub last_rec_idx: [Option<usize>; MOTION_SLOTS],
    /// Drop targets drawn this frame: the perc lane rows and the sample panel.
    pub lane_rects: [Option<Rect>; PERC_LANES],
    pub sample_rect: Option<Rect>,
}

impl Default for XState {
    fn default() -> Self {
        Self {
            perc_lane: 0,
            perc_prop: Prop::Level,
            mod_lane: 0,
            mod_prop: Prop::Level,
            vox_prop: Prop::Vowel,
            var_amount: 0.3,
            var_groups: [true, false, false, false, false, false, true, false],
            lock_pitch: true,
            lock_rhythm: false,
            lock_levels: false,
            var_switches: false,
            var_seed: 1,
            undo: Vec::new(),
            variations: vec![None; 8],
            last_morph: -1.0,
            rec_armed: [false; MOTION_SLOTS],
            rec_replace: true,
            pad: [0.0; MOTION_SLOTS],
            pad_touch: [false; MOTION_SLOTS],
            last_rec_idx: [None; MOTION_SLOTS],
            lane_rects: [None; PERC_LANES],
            sample_rect: None,
        }
    }
}

// ---------------------------------------------------------------- pattern helpers

fn edit(st: &EditorState, f: impl FnOnce(&mut Patterns)) {
    {
        let mut w = st.params.patterns.write();
        f(&mut w);
    }
    st.shared.patterns_changed();
}

fn lane_shape_perc(p: &PercLaneParams) -> LaneShape {
    LaneShape {
        len: p.length.value().max(1) as usize,
        mode: p.mode.value(),
        hits: p.hits.value().max(0) as usize,
        rotation: p.rotation.value().max(0) as usize,
        random: 0.5,
    }
}

fn lane_shape_mod(p: &LaneParams) -> LaneShape {
    LaneShape {
        len: p.length.value().max(1) as usize,
        mode: p.mode.value(),
        hits: p.hits.value().max(0) as usize,
        rotation: p.rotation.value().max(0) as usize,
        random: p.random.value(),
    }
}

fn lane_shape_vox(p: &VoxSeqParams) -> LaneShape {
    LaneShape {
        len: p.length.value().max(1) as usize,
        mode: p.mode.value(),
        hits: p.hits.value().max(0) as usize,
        rotation: p.rotation.value().max(0) as usize,
        random: 0.5,
    }
}

/// What a lane plays right now (mode + evolution applied), for display.
fn effective(lane: &Lane, shape: &LaneShape, ev: &EvolveSnap, id: LaneId, generation: u32, cycle: i64) -> [Step; MAX_STEPS] {
    let mut out = lane.steps;
    let len = shape.len.clamp(1, MAX_STEPS) as i64;
    for i in 0..len {
        out[i as usize] = evolved_step(lane, shape, ev, id, cycle * len + i, generation).1;
    }
    out
}

fn prop_get(step: &Step, ext: Option<&VoxStep>, prop: Prop) -> f32 {
    match prop {
        Prop::Level => step.level,
        Prop::Prob => step.prob,
        Prop::Len => step.len,
        Prop::Ratchet => (step.ratchet.clamp(1, 4) - 1) as f32 / 3.0,
        Prop::Micro => step.micro + 0.5,
        Prop::Vowel => ext.map(|e| e.vowel / 4.0).unwrap_or(0.0),
        Prop::Pitch => ext.map(|e| (e.pitch as f32 + 12.0) / 24.0).unwrap_or(0.5),
        Prop::Formant => ext.map(|e| e.formant * 0.5 + 0.5).unwrap_or(0.5),
        Prop::Breath => ext.map(|e| e.breath).unwrap_or(0.0),
        Prop::Rough => ext.map(|e| e.rough).unwrap_or(0.0),
    }
}

fn prop_set(step: &mut Step, ext: Option<&mut VoxStep>, prop: Prop, v: f32) {
    let v = v.clamp(0.0, 1.0);
    match prop {
        Prop::Level => step.level = v.max(0.02),
        Prop::Prob => step.prob = v.max(0.02),
        Prop::Len => step.len = v.max(0.05),
        Prop::Ratchet => step.ratchet = 1 + (v * 3.0).round() as u8,
        Prop::Micro => step.micro = ((v - 0.5) * 20.0).round() / 20.0,
        _ => {
            if let Some(e) = ext {
                match prop {
                    Prop::Vowel => e.vowel = (v * 4.0 * 4.0).round() / 4.0,
                    Prop::Pitch => e.pitch = (v * 24.0 - 12.0).round() as i8,
                    Prop::Formant => e.formant = v * 2.0 - 1.0,
                    Prop::Breath => e.breath = v,
                    Prop::Rough => e.rough = v,
                    _ => {}
                }
            }
        }
    }
}

fn prop_text(step: &Step, ext: Option<&VoxStep>, prop: Prop) -> String {
    match prop {
        Prop::Level => format!("{:.0}%", step.level * 100.0),
        Prop::Prob => format!("{:.0}%", step.prob * 100.0),
        Prop::Len => format!("{:.0}%", step.len * 100.0),
        Prop::Ratchet => format!("x{}", step.ratchet),
        Prop::Micro => format!("{:+.0}%", step.micro * 100.0),
        Prop::Vowel => ext.map(|e| vowel_name(e.vowel)).unwrap_or_default(),
        Prop::Pitch => ext.map(|e| format!("{:+} st", e.pitch)).unwrap_or_default(),
        Prop::Formant => ext.map(|e| format!("{:+.0}%", e.formant * 100.0)).unwrap_or_default(),
        Prop::Breath => ext.map(|e| format!("{:.0}%", e.breath * 100.0)).unwrap_or_default(),
        Prop::Rough => ext.map(|e| format!("{:.0}%", e.rough * 100.0)).unwrap_or_default(),
    }
}

fn vowel_name(v: f32) -> String {
    const N: [&str; 5] = ["A", "E", "I", "O", "U"];
    let r = v.round();
    if (v - r).abs() < 0.13 {
        N[(r as usize).min(4)].to_string()
    } else {
        let a = (v.floor() as usize).min(4);
        format!("{}{}", N[a].to_lowercase(), N[(a + 1).min(4)].to_lowercase())
    }
}

// ---------------------------------------------------------------- compact widgets

/// A compact value box: drag left/right or up/down, scroll, double-click to reset.
pub(super) fn mini<P: Param>(ui: &mut Ui, s: &ParamSetter, param: &P, label: &str, w: f32, color: Color32) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 18.0), Sense::click_and_drag());
    let id = resp.id;
    let fine = ui.input(|i| i.modifiers.shift || i.modifiers.ctrl);
    if resp.double_clicked() {
        s.begin_set_parameter(param);
        s.set_parameter_normalized(param, param.default_normalized_value());
        s.end_set_parameter(param);
    } else if resp.drag_started() {
        s.begin_set_parameter(param);
        ui.memory_mut(|m| m.data.insert_temp(id, param.unmodulated_normalized_value()));
    }
    if resp.dragged() {
        let mut v: f32 = ui.memory(|m| m.data.get_temp(id)).unwrap_or(param.unmodulated_normalized_value());
        let d = resp.drag_delta();
        v = (v + (d.x - d.y) * if fine { 0.0008 } else { 0.004 }).clamp(0.0, 1.0);
        ui.memory_mut(|m| m.data.insert_temp(id, v));
        s.set_parameter_normalized(param, v);
    }
    if resp.drag_stopped() {
        s.end_set_parameter(param);
    }
    if resp.hovered() && !resp.dragged() {
        let scroll = ui.input(|i| i.raw_scroll_delta.y);
        if scroll != 0.0 {
            let v = param.unmodulated_normalized_value();
            let n = match param.step_count() {
                Some(_) if scroll > 0.0 => param.next_normalized_step(v, fine),
                Some(_) => param.previous_normalized_step(v, fine),
                None => (v + scroll.signum() * if fine { 0.002 } else { 0.02 }).clamp(0.0, 1.0),
            };
            s.begin_set_parameter(param);
            s.set_parameter_normalized(param, n);
            s.end_set_parameter(param);
        }
    }
    let v = param.modulated_normalized_value();
    let p = ui.painter();
    let hot = resp.hovered() || resp.dragged();
    p.rect_filled(r, 3, Color32::from_rgb(11, 10, 13));
    p.rect_filled(Rect::from_min_size(r.min, vec2(r.width() * v, r.height())), 3, color.gamma_multiply(if hot { 0.45 } else { 0.28 }));
    p.rect_stroke(r, 3, stroke(1.0, if hot { color.gamma_multiply(0.7) } else { EDGE }), StrokeKind::Inside);
    p.text(r.left_center() + vec2(4.0, 0.0), Align2::LEFT_CENTER, label, FontId::proportional(9.5), DIM);
    p.text(
        r.right_center() - vec2(4.0, 0.0),
        Align2::RIGHT_CENTER,
        param.normalized_value_to_string(v, true),
        FontId::proportional(9.5),
        TEXT,
    );
    resp.on_hover_text(format!("{}\nDrag, scroll, double-click = reset", param.name()))
}

fn btn(ui: &mut Ui, label: &str, on: bool, color: Color32) -> Response {
    let b = egui::Button::new(egui::RichText::new(label).size(10.0).color(if on { Color32::BLACK } else { TEXT }))
        .fill(if on { color } else { PANEL_HI })
        .min_size(vec2(0.0, 18.0));
    ui.add(b)
}

fn toggle(ui: &mut Ui, label: &str, v: &mut bool, color: Color32) -> Response {
    let r = btn(ui, label, *v, color);
    if r.clicked() {
        *v = !*v;
    }
    r
}

/// Big centered note when a module is switched off, so empty panels explain themselves.
fn hint(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).size(10.0).color(DIM).italics());
}

// ---------------------------------------------------------------- step grid

#[derive(Default)]
struct GridOut {
    toggle: Option<usize>,
    accent: Option<usize>,
    lock: Option<usize>,
    clicked: bool,
}

/// One row of up to 32 step cells. `eff` is what plays (mode/evolution applied), `orig` the
/// stored steps. Click = on/off, right-click = accent, Alt/Ctrl-click = lock.
#[allow(clippy::too_many_arguments)]
fn step_grid(
    ui: &mut Ui,
    salt: impl std::hash::Hash + Copy,
    orig: &[Step; MAX_STEPS],
    eff: &[Step; MAX_STEPS],
    len: usize,
    cur: Option<usize>,
    color: Color32,
    size: egui::Vec2,
    show_level: bool,
    labels: Option<&[String; MAX_STEPS]>,
) -> GridOut {
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    let mut out = GridOut::default();
    let cells = visible_cells(len);
    let w = r.width() / cells as f32;
    let alt = ui.input(|i| i.modifiers.alt || i.modifiers.ctrl);
    for i in 0..cells {
        let cell = Rect::from_min_size(pos2(r.left() + i as f32 * w, r.top()), vec2(w - 2.0, r.height()));
        let resp = ui.interact(cell, ui.id().with((salt, i)), Sense::click());
        if resp.clicked() {
            out.clicked = true;
            if alt {
                out.lock = Some(i);
            } else {
                out.toggle = Some(i);
            }
        }
        if resp.secondary_clicked() {
            out.accent = Some(i);
            out.clicked = true;
        }
        let in_len = i < len;
        let pt = ui.painter();
        let base = if i % 4 == 0 { Color32::from_rgb(22, 20, 25) } else { Color32::from_rgb(15, 14, 17) };
        pt.rect_filled(cell, 3, base);
        let e = &eff[i];
        let o = &orig[i];
        let is_cur = cur == Some(i) && in_len;
        if e.on && in_len {
            let h = if show_level { cell.height() * (0.25 + 0.75 * e.level) } else { cell.height() };
            let lit = Rect::from_min_max(pos2(cell.left(), cell.bottom() - h), cell.max);
            let c = if is_cur { Color32::WHITE } else { color.gamma_multiply(0.35 + 0.55 * e.prob) };
            pt.rect_filled(lit, 3, c);
            if e.ratchet > 1 {
                for k in 1..e.ratchet {
                    let y = cell.top() + 3.0 + k as f32 * 3.0;
                    pt.hline(cell.x_range().shrink(3.0), y, stroke(1.0, BG));
                }
            }
            if e.micro.abs() > 0.01 {
                let x = cell.center().x + e.micro * cell.width();
                pt.vline(x, cell.y_range().shrink(2.0), stroke(1.0, AMBER));
            }
        }
        // Evolution / random changed this step: outline it.
        if in_len && e.on != o.on {
            pt.rect_stroke(cell.shrink(1.5), 3, stroke(1.0, if e.on { LIME } else { ROSE }), StrokeKind::Inside);
        }
        if e.accent && in_len {
            pt.circle_filled(pos2(cell.center().x, cell.top() + 4.0), 2.5, ROSE);
        }
        if o.lock && in_len {
            pt.rect_filled(Rect::from_min_size(pos2(cell.right() - 5.0, cell.top() + 1.0), vec2(4.0, 4.0)), 1, SKY);
        }
        if is_cur {
            pt.rect_stroke(cell.expand(1.0), 4, stroke(1.5, color), StrokeKind::Outside);
        } else {
            pt.rect_stroke(cell, 3, stroke(1.0, if resp.hovered() { DIM } else { EDGE }), StrokeKind::Inside);
        }
        if let Some(l) = labels {
            if in_len && o.on {
                pt.text(cell.center(), Align2::CENTER_CENTER, &l[i], FontId::proportional(9.0), if e.on { BG } else { DIM });
            }
        }
        if !in_len {
            pt.rect_filled(cell, 3, BG.gamma_multiply(0.75));
        }
    }
    out
}

/// Bars for one step property; drag across to draw values. Returns the edits.
fn prop_editor(
    ui: &mut Ui,
    salt: &str,
    steps: &[Step; MAX_STEPS],
    ext: Option<&[VoxStep; MAX_STEPS]>,
    prop: Prop,
    len: usize,
    color: Color32,
    size: egui::Vec2,
) -> Vec<(usize, f32)> {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let pt = ui.painter();
    pt.rect_filled(r, 4, Color32::from_rgb(9, 9, 11));
    let cells = visible_cells(len);
    let w = r.width() / cells as f32;
    let mid = r.center().y;
    if prop.bipolar() {
        pt.hline(r.x_range(), mid, stroke(1.0, EDGE));
    }
    for i in 0..cells {
        let v = prop_get(&steps[i], ext.map(|e| &e[i]), prop);
        let cell = Rect::from_min_size(pos2(r.left() + i as f32 * w + 1.0, r.top() + 2.0), vec2(w - 3.0, r.height() - 4.0));
        let active = i < len && (steps[i].on || ext.is_some());
        let c = if active { color.gamma_multiply(if steps[i].on { 0.85 } else { 0.35 }) } else { EDGE };
        let y = cell.bottom() - v * cell.height();
        let bar = if prop.bipolar() {
            let m = cell.center().y;
            Rect::from_min_max(pos2(cell.left(), y.min(m)), pos2(cell.right(), y.max(m) + 1.0))
        } else {
            Rect::from_min_max(pos2(cell.left(), y), cell.max)
        };
        pt.rect_filled(bar, 2, c);
        if prop == Prop::Vowel && i < len {
            if let Some(e) = ext {
                pt.text(pos2(cell.center().x, cell.top() + 6.0), Align2::CENTER_CENTER, vowel_name(e[i].vowel), FontId::proportional(9.0), TEXT);
            }
        }
    }
    let mut edits = Vec::new();
    if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let i = ((pos.x - r.left()) / w).floor().clamp(0.0, cells as f32 - 1.0) as usize;
            let v = 1.0 - ((pos.y - r.top() - 2.0) / (r.height() - 4.0)).clamp(0.0, 1.0);
            edits.push((i, v));
        }
    }
    if let Some(pos) = resp.hover_pos() {
        let i = ((pos.x - r.left()) / w).floor().clamp(0.0, cells as f32 - 1.0) as usize;
        let txt = prop_text(&steps[i], ext.map(|e| &e[i]), prop);
        pt.text(r.right_top() + vec2(-4.0, 3.0), Align2::RIGHT_TOP, format!("step {}: {txt}", i + 1), FontId::proportional(9.0), TEXT);
    }
    let _ = salt;
    edits
}

fn prop_tabs(ui: &mut Ui, cur: &mut Prop, props: &[Prop], color: Color32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for p in props {
            if btn(ui, p.name(), *cur == *p, color).on_hover_text(p.help()).clicked() {
                *cur = *p;
            }
        }
    });
}

/// Applies grid clicks to a lane of the stored patterns.
fn apply_grid(st: &EditorState, out: &GridOut, lane: impl Fn(&mut Patterns) -> &mut Lane) {
    if out.toggle.is_none() && out.accent.is_none() && out.lock.is_none() {
        return;
    }
    edit(st, |p| {
        let l = lane(p);
        if let Some(i) = out.toggle {
            l.steps[i].on = !l.steps[i].on;
            if l.steps[i].on && l.steps[i].level < 0.05 {
                l.steps[i].level = 0.8;
            }
        }
        if let Some(i) = out.accent {
            l.steps[i].accent = !l.steps[i].accent;
            if l.steps[i].accent {
                l.steps[i].on = true;
            }
        }
        if let Some(i) = out.lock {
            l.steps[i].lock = !l.steps[i].lock;
        }
    });
}

/// Lanes of up to 16 steps show 16 cells (bigger targets); longer lanes show all 32.
fn visible_cells(len: usize) -> usize {
    if len <= 16 {
        16
    } else {
        MAX_STEPS
    }
}

fn grid_help(ui: &mut Ui) {
    small(ui, "click = step · right-click = accent · Ctrl/Alt-click = lock · outline = changed by euclid / evolution / random");
}

fn generation(st: &EditorState) -> u32 {
    st.shared.generation.load(Ordering::Relaxed)
}

fn running(st: &EditorState) -> bool {
    st.shared.seq_running.load(Ordering::Relaxed)
}

// ================================================================ KICK page

pub(super) fn kick_page(ui: &mut Ui, s: &ParamSetter, st: &mut EditorState) {
    let p = st.params.clone();
    let sh = st.shared.clone();
    let k = &p.x.kick;
    let c = EMBER;
    let env = sh.kick_env.load(Ordering::Relaxed);
    panel(ui, s, "KICK DESIGNER", Some(&k.on), c, vec2(ui.available_width(), ROW1), |ui| {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(230.0);
                ui.horizontal(|ui| {
                    choice(ui, s, &k.trigger, 110.0);
                    if matches!(k.trigger.value(), KickTrigger::Internal | KickTrigger::Both) {
                        choice(ui, s, &k.division, 60.0);
                    }
                });
                ui.horizontal(|ui| {
                    choice(ui, s, &k.character, 150.0);
                    pill(ui, s, &k.key_track, "KEY", c);
                });
                // Pitch (violet) and amplitude (ember) envelopes, with the live level.
                let (r, _) = ui.allocate_exact_size(vec2(226.0, 92.0), Sense::hover());
                screen(ui.painter(), r);
                let snap = crate::engines::kick::KickSnap::read(k, 48_000.0);
                let dec = snap.decay_ms.max(30.0);
                let pdec = k.pitch_decay.value().max(1.0);
                let pamt = k.pitch_amount.value() / 72.0;
                let total = (dec * 1.6 + k.hold.value()).max(100.0);
                let rr = r.shrink(6.0);
                plot(ui.painter(), rr, 80, VIOLET, 1.6, |x| {
                    let t = x * total;
                    pamt * (-(t / pdec)).exp() * 2.0 - 1.0 + 0.0
                });
                plot(ui.painter(), rr, 80, c, 1.8, |x| {
                    let t = x * total;
                    let h = k.hold.value();
                    let a = if t < h { 1.0 } else { (-(t - h) / (dec * 0.45)).exp() };
                    (a * (0.9 * (TAU * x * total * k.fundamental.value() / 1000.0).sin())) * 0.9
                });
                if env > 0.01 {
                    ui.painter().rect_stroke(r, 5, stroke(1.0 + env * 2.0, c.gamma_multiply(env)), StrokeKind::Inside);
                }
                ui.painter().text(
                    r.right_top() + vec2(-4.0, 3.0),
                    Align2::RIGHT_TOP,
                    format!("{:.0} Hz", sh.kick_freq.load(Ordering::Relaxed)),
                    FontId::proportional(9.0),
                    DIM,
                );
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    mini(ui, s, &k.vel_sens, "Vel", 72.0, c);
                    mini(ui, s, &k.phase, "Phase", 72.0, c);
                    mini(ui, s, &k.level, "Level", 74.0, c);
                });
            });
            ui.separator();
            let layer = |ui: &mut Ui, title: &str, col: Color32, f: &mut dyn FnMut(&mut Ui)| {
                ui.vertical(|ui| {
                    ui.set_width(100.0);
                    ui.label(egui::RichText::new(title).size(10.0).color(col));
                    f(ui);
                });
            };
            layer(ui, "SUB", LIME, &mut |ui: &mut Ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    knob(ui, s, &k.sub_level, "Level", LIME);
                    knob_bi(ui, s, &k.sub_tune, "Tune", LIME);
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    knob(ui, s, &k.sub_decay, "Decay", LIME);
                    knob(ui, s, &k.sub_drive, "Drive", LIME);
                });
            });
            layer(ui, "BODY", AMBER, &mut |ui: &mut Ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    knob(ui, s, &k.body_level, "Level", AMBER);
                    knob_bi(ui, s, &k.body_tune, "Tune", AMBER);
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    knob(ui, s, &k.body_decay, "Decay", AMBER);
                    knob(ui, s, &k.body_res, "Reso", AMBER);
                });
                choice(ui, s, &k.wave, 76.0);
                mini(ui, s, &k.body_drive, "Drive", 98.0, AMBER);
            });
            layer(ui, "TRANSIENT", SKY, &mut |ui: &mut Ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    knob(ui, s, &k.tr_level, "Level", SKY);
                    knob(ui, s, &k.tr_freq, "Freq", SKY);
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    knob(ui, s, &k.tr_decay, "Decay", SKY);
                    knob(ui, s, &k.tr_drive, "Drive", SKY);
                });
            });
            layer(ui, "NOISE / CLICK", TEAL, &mut |ui: &mut Ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    knob(ui, s, &k.click, "Click", TEAL);
                    knob(ui, s, &k.noise_level, "Noise", TEAL);
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    knob(ui, s, &k.noise_tone, "Tone", TEAL);
                    knob(ui, s, &k.noise_decay, "Decay", TEAL);
                });
            });
            ui.separator();
            ui.vertical(|ui| {
                small(ui, "PITCH · AMP · CHARACTER");
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    knob(ui, s, &k.fundamental, "Fund", c);
                    knob(ui, s, &k.pitch_amount, "P.Amt", VIOLET);
                    knob(ui, s, &k.pitch_decay, "P.Dec", VIOLET);
                    knob(ui, s, &k.pitch_curve, "Curve", VIOLET);
                    knob(ui, s, &k.character_amount, "Char", ROSE);
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    knob(ui, s, &k.attack, "Attack", c);
                    knob(ui, s, &k.hold, "Hold", c);
                    knob(ui, s, &k.decay, "Decay", c);
                    knob(ui, s, &k.tail, "Tail", c);
                    knob(ui, s, &k.saturation, "Sat", ROSE);
                });
                ui.horizontal(|ui| {
                    choice(ui, s, &k.dist_type, 80.0);
                    mini(ui, s, &k.distortion, "Distortion", 150.0, ROSE);
                });
            });
        });
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let r = &p.x.rumble;
        let rc = VIOLET;
        panel(ui, s, "RUMBLE ENGINE", Some(&r.on), rc, vec2(600.0, ROW2), |ui| {
            ui.horizontal(|ui| {
                choice(ui, s, &r.source, 120.0);
                pill(ui, s, &r.sync, "PUMP ON KICK", rc);
                if r.source.value() == RumbleSource::Pulse || !r.sync.value() {
                    small(ui, "pulse");
                    choice(ui, s, &r.pulse_div, 56.0);
                }
                choice(ui, s, &r.drive_type, 64.0);
                pill(ui, s, &r.multiband, "SPLIT", rc);
                let lvl = sh.rumble_level.load(Ordering::Relaxed);
                let (m, _) = ui.allocate_exact_size(vec2(60.0, 14.0), Sense::hover());
                ui.painter().rect_filled(m, 3, Color32::from_rgb(9, 9, 11));
                ui.painter().rect_filled(Rect::from_min_size(m.min, vec2(m.width() * (lvl * 3.0).min(1.0), m.height())), 3, rc);
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                knob(ui, s, &r.level, "Level", rc);
                knob(ui, s, &r.decay, "Decay", rc);
                knob(ui, s, &r.feedback, "Fdbk", rc);
                knob(ui, s, &r.drive, "Drive", rc);
                knob(ui, s, &r.lowpass, "LP", rc);
                knob(ui, s, &r.resonance, "Reso", rc);
                knob(ui, s, &r.highpass, "HP", rc);
                knob(ui, s, &r.compression, "Comp", rc);
                knob(ui, s, &r.width, "Width", rc);
                knob(ui, s, &r.pump, "Pump", ROSE);
                knob(ui, s, &r.pump_release, "Release", ROSE);
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                knob(ui, s, &r.sub_freq, "Sub Hz", LIME);
                knob(ui, s, &r.emphasis, "Low Emph", LIME);
                knob(ui, s, &r.texture, "Texture", TEAL);
                knob(ui, s, &r.noise, "Noise", TEAL);
                knob(ui, s, &r.pitch_mod, "P.Mod", SKY);
                knob_bi(ui, s, &r.filter_move, "F.Move", SKY);
                knob(ui, s, &r.feedback_mod, "Fb Mod", SKY);
                knob(ui, s, &r.vol_mod, "Vol Mod", AMBER);
                knob(ui, s, &r.mb_split, "Split", rc);
            });
            ui.horizontal(|ui| {
                small(ui, "mod rate");
                choice(ui, s, &r.mod_div, 60.0);
                small(ui, "volume rate");
                choice(ui, s, &r.vol_div, 60.0);
                small(ui, "Kick > distortion > long reverb > filters > pump");
            });
        });
        let h = &p.x.subharm;
        panel(ui, s, "SUB HARMONIC", Some(&h.on), LIME, vec2(ui.available_width(), ROW2), |ui| {
            ui.horizontal(|ui| {
                choice(ui, s, &h.source, 100.0);
                choice(ui, s, &h.division, 120.0);
            });
            ui.horizontal(|ui| {
                choice(ui, s, &h.wave, 70.0);
                choice(ui, s, &h.env_mode, 110.0);
                pill(ui, s, &h.phase_lock, "PHASE LOCK", LIME);
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                knob(ui, s, &h.level, "Mix", LIME);
                knob(ui, s, &h.harmonic, "Sub Harm", LIME);
                knob(ui, s, &h.saturation, "Sat", LIME);
                knob(ui, s, &h.lowpass, "LP", LIME);
                if h.source.value() == SubSource::Fixed {
                    knob(ui, s, &h.freq, "Freq", LIME);
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                knob(ui, s, &h.attack, "Attack", LIME);
                knob(ui, s, &h.decay, "Decay", LIME);
                knob(ui, s, &h.phase, "Phase", LIME);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().min(120.0), 50.0), Sense::hover());
                draw_icon(ui.painter(), r, Icon::Sub, if h.on.value() { LIME } else { DIM }, (sh.sub_level.load(Ordering::Relaxed) * 8.0).min(1.0), ui.input(|i| i.time) as f32);
            });
            small(ui, "Low end under the synth, the kick, a fixed note or a tracked input. Phase lock keeps it aligned.");
        });
    });
}

// ================================================================ PERC page

pub(super) fn perc_page(ui: &mut Ui, s: &ParamSetter, st: &mut EditorState) {
    let p = st.params.clone();
    let sh = st.shared.clone();
    let pc = &p.x.perc;
    let c = AMBER;
    let pats = *p.patterns.read();
    let ev = EvolveSnap::read(&p.x.evolve);
    let ev = if p.x.evolve.perc.value() { ev } else { EvolveSnap { on: false, ..ev } };
    let gen = generation(st);
    let run = running(st);
    panel(ui, s, "TRIBAL PERCUSSION", Some(&pc.on), c, vec2(ui.available_width(), 282.0), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            mini(ui, s, &pc.level, "Level", 100.0, c);
            mini(ui, s, &pc.swing, "Swing", 100.0, c);
            mini(ui, s, &pc.humanize, "Humanize", 110.0, c);
            mini(ui, s, &pc.variation, "Variation", 110.0, c);
            mini(ui, s, &pc.accent, "Accent", 100.0, c);
            mini(ui, s, &p.x.mixer.perc_fx, "FX send", 100.0, c);
            pill(ui, s, &pc.midi, "MIDI 60-65", c).on_hover_text("Notes 60-65 (C4-F4 on Stampede's keyboard, C5-F5 in FL Studio) play lanes 1-6 live");
            small(ui, if run { "playing" } else { "press play or hold a key" });
        });
        grid_help(ui);
        for li in 0..PERC_LANES {
            let lp = &p.x.perc_lanes[li];
            let shape = lane_shape_perc(lp);
            let eff = effective(&pats.perc[li], &shape, &ev, LaneId::Perc(li), gen, 0);
            let cur = sh.perc_step[li].load(Ordering::Relaxed);
            let flash = sh.perc_flash[li].load(Ordering::Relaxed);
            let sel = st.x.perc_lane == li;
            let row = ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                let lc = if sel { c } else { c.gamma_multiply(0.6) };
                power(ui, s, &lp.on, lc);
                let (lr, lresp) = ui.allocate_exact_size(vec2(14.0, 26.0), Sense::click());
                let sampled = lp.sample_mix.value() > 0.0 && sh.samples.info(li).2.is_some();
                if sampled {
                    // A square marks lanes that play a sample.
                    let r = Rect::from_center_size(lr.center(), vec2(7.0 + flash * 4.0, 7.0 + flash * 4.0));
                    ui.painter().rect_filled(r, 1, c.gamma_multiply(0.45 + flash * 0.55));
                } else {
                    ui.painter().circle_filled(lr.center(), 3.0 + flash * 3.0, c.gamma_multiply(0.25 + flash * 0.75));
                }
                let lresp = if sampled { lresp.on_hover_text(lane_label(&sh, lp, li)) } else { lresp };
                if lresp.clicked() {
                    st.x.perc_lane = li;
                }
                choice(ui, s, &lp.instrument, 84.0);
                let out = step_grid(
                    ui,
                    ("perc", li),
                    &pats.perc[li].steps,
                    &eff,
                    shape.len,
                    if run && lp.on.value() { Some(cur as usize) } else { None },
                    lc,
                    vec2(370.0, 26.0),
                    true,
                    None,
                );
                if out.clicked {
                    st.x.perc_lane = li;
                }
                apply_grid(st, &out, |p| &mut p.perc[li]);
                mini(ui, s, &lp.length, "Len", 50.0, lc);
                choice(ui, s, &lp.division, 40.0);
                choice(ui, s, &lp.mode, 54.0);
                if lp.mode.value() == LaneMode::Euclid {
                    mini(ui, s, &lp.hits, "Hits", 48.0, lc);
                    mini(ui, s, &lp.rotation, "Rot", 44.0, lc);
                } else {
                    mini(ui, s, &lp.humanize, "Humanize", 95.0, lc);
                }
                mini(ui, s, &lp.tune, "Tune", 70.0, lc);
                mini(ui, s, &lp.decay, "Dec", 52.0, lc);
                mini(ui, s, &lp.tone, "Tone", 56.0, lc);
                mini(ui, s, &lp.level, "Lvl", 50.0, lc);
                mini(ui, s, &lp.pan, "Pan", 52.0, lc);
            });
            st.x.lane_rects[li] = Some(row.response.rect);
        }
        ui.horizontal(|ui| {
            small(ui, "Polyrhythm:");
            for (label, lens) in [("4·4·4", [16, 16, 16, 16, 16, 16]), ("3:4", [16, 12, 16, 12, 16, 12]), ("4:5:7", [16, 20, 28, 16, 20, 7]), ("3:4:5:7", [12, 16, 5, 7, 16, 12])] {
                if btn(ui, label, false, c).on_hover_text("Set the lane lengths to this polyrhythm").clicked() {
                    for (i, l) in lens.iter().enumerate() {
                        let prm = &p.x.perc_lanes[i].length;
                        s.begin_set_parameter(prm);
                        s.set_parameter(prm, *l);
                        s.end_set_parameter(prm);
                    }
                }
            }
            ui.add_space(8.0);
            if btn(ui, "Clear lane", false, c).clicked() {
                let li = st.x.perc_lane;
                edit(st, |p| p.perc[li] = Lane::default());
            }
            if btn(ui, "Default lane", false, c).clicked() {
                let li = st.x.perc_lane;
                edit(st, |p| p.perc[li] = Patterns::default().perc[li]);
            }
            small(ui, "MIDI 60-65 on: those notes play lanes 1-6 live");
        });
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let li = st.x.perc_lane;
        let lp = &p.x.perc_lanes[li];
        let len = lp.length.value().max(1) as usize;
        let title = format!("STEPS · LANE {} ({})", li + 1, lane_label(&st.shared, lp, li));
        panel(ui, s, &title, None, c, vec2(392.0, 200.0), |ui| {
            prop_tabs(ui, &mut st.x.perc_prop, &TRIG_PROPS, c);
            let edits = prop_editor(ui, "pprop", &pats.perc[li].steps, None, st.x.perc_prop, len, c, vec2(ui.available_width(), 120.0));
            if !edits.is_empty() {
                let prop = st.x.perc_prop;
                edit(st, |p| {
                    for (i, v) in edits {
                        prop_set(&mut p.perc[li].steps[i], None, prop, v);
                    }
                });
            }
            small(ui, "Draw values across the steps. Chance and humanize are seeded: playback repeats.");
        });
        sample_panel(ui, s, st, li);
        let r = &p.x.reso;
        let rc = TEAL;
        panel(ui, s, "PHYSICAL RESONATOR", Some(&r.on), rc, vec2(ui.available_width(), 200.0), |ui| {
            ui.horizontal(|ui| {
                choice(ui, s, &r.model, 110.0);
                choice(ui, s, &r.trigger, 100.0);
                choice(ui, s, &r.exciter, 110.0);
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                pill(ui, s, &r.key_track, "KEY TRACK", rc);
                if matches!(r.trigger.value(), ResoTrigger::Perc | ResoTrigger::MidiPerc | ResoTrigger::All) {
                    mini(ui, s, &r.lane, "Lane", 80.0, rc);
                }
                let lvl = sh.reso_level.load(Ordering::Relaxed);
                let (m, _) = ui.allocate_exact_size(vec2(80.0, 14.0), Sense::hover());
                ui.painter().rect_filled(m, 3, Color32::from_rgb(9, 9, 11));
                ui.painter().rect_filled(Rect::from_min_size(m.min, vec2(m.width() * (lvl * 4.0).min(1.0), m.height())), 3, rc);
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                knob(ui, s, &r.freq, "Freq", rc);
                knob(ui, s, &r.decay, "Decay", rc);
                knob(ui, s, &r.damping, "Damp", rc);
                knob(ui, s, &r.stiffness, "Stiff", rc);
                knob(ui, s, &r.material, "Material", rc);
                knob(ui, s, &r.inharmonicity, "Inharm", rc);
                knob(ui, s, &r.density, "Density", rc);
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                knob(ui, s, &r.exc_amount, "Excite", rc);
                knob(ui, s, &r.exc_noise, "Exc Noise", rc);
                knob(ui, s, &r.brightness, "Bright", rc);
                knob_bi(ui, s, &r.pan, "Pan", rc);
                knob(ui, s, &r.width, "Width", rc);
                knob(ui, s, &r.level, "Level", rc);
            });
        });
    });
}

trait VariantName {
    fn variants_name(&self) -> &'static str;
}

impl<T: Enum + Copy> VariantName for T {
    fn variants_name(&self) -> &'static str {
        T::variants()[T::to_index(*self)]
    }
}

// ================================================================ SEQ page (advanced gate lanes)

pub(super) fn seq_page(ui: &mut Ui, s: &ParamSetter, st: &mut EditorState) {
    let p = st.params.clone();
    let sh = st.shared.clone();
    let pats = *p.patterns.read();
    let ev_all = EvolveSnap::read(&p.x.evolve);
    let ev = if p.x.evolve.lanes.value() { ev_all } else { EvolveSnap { on: false, ..ev_all } };
    let gen = generation(st);
    let colors = [LIME, SKY, ROSE, AMBER];
    panel(ui, s, "SEQUENCER LANES · polyrhythmic modulation", None, LIME, vec2(ui.available_width(), 284.0), |ui| {
        grid_help(ui);
        for li in 0..MOD_LANES {
            let lp = &p.x.lanes[li];
            let c = colors[li];
            let sel = st.x.mod_lane == li;
            let shape = lane_shape_mod(lp);
            let eff = effective(&pats.lanes[li], &shape, &ev, LaneId::Mod(li), gen, 0);
            let cur = sh.lane_step[li].load(Ordering::Relaxed) as usize;
            let val = sh.lane_value[li].load(Ordering::Relaxed);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                power(ui, s, &lp.on, c);
                let (lr, lresp) = ui.allocate_exact_size(vec2(14.0, 52.0), Sense::click());
                let pt = ui.painter();
                pt.rect_filled(lr, 3, Color32::from_rgb(9, 9, 11));
                if lp.on.value() {
                    pt.rect_filled(Rect::from_min_max(pos2(lr.left(), lr.bottom() - lr.height() * val), lr.max), 3, c);
                }
                if lresp.clicked() {
                    st.x.mod_lane = li;
                }
                ui.vertical(|ui| {
                    ui.set_width(200.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        small(ui, &format!("LANE {}", li + 1));
                        choice(ui, s, &lp.dest, 120.0);
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        mini(ui, s, &lp.depth, "Depth", 96.0, c);
                        mini(ui, s, &lp.smooth, "Smooth", 98.0, c);
                    });
                });
                let out = step_grid(
                    ui,
                    ("lane", li),
                    &pats.lanes[li].steps,
                    &eff,
                    shape.len,
                    if lp.on.value() { Some(cur) } else { None },
                    if sel { c } else { c.gamma_multiply(0.7) },
                    vec2(500.0, 52.0),
                    true,
                    None,
                );
                if out.clicked {
                    st.x.mod_lane = li;
                }
                apply_grid(st, &out, |p| &mut p.lanes[li]);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        mini(ui, s, &lp.length, "Steps", 64.0, c);
                        choice(ui, s, &lp.division, 52.0);
                        choice(ui, s, &lp.mode, 64.0);
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        match lp.mode.value() {
                            LaneMode::Euclid => {
                                mini(ui, s, &lp.hits, "Hits", 64.0, c);
                                mini(ui, s, &lp.rotation, "Rot", 60.0, c);
                            }
                            LaneMode::Random => {
                                mini(ui, s, &lp.random, "Random", 126.0, c);
                            }
                            LaneMode::Pattern => {
                                mini(ui, s, &lp.humanize, "Humanize", 126.0, c);
                            }
                        }
                    });
                });
            });
        }
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let li = st.x.mod_lane;
        let c = colors[li];
        let lp = &p.x.lanes[li];
        let len = lp.length.value().max(1) as usize;
        panel(ui, s, &format!("STEP EDITOR · LANE {}", li + 1), None, c, vec2(420.0, 200.0), |ui| {
            prop_tabs(ui, &mut st.x.mod_prop, &MOD_PROPS, c);
            let edits = prop_editor(ui, "mprop", &pats.lanes[li].steps, None, st.x.mod_prop, len, c, vec2(ui.available_width(), 112.0));
            if !edits.is_empty() {
                let prop = st.x.mod_prop;
                edit(st, |p| {
                    for (i, v) in edits {
                        prop_set(&mut p.lanes[li].steps[i], None, prop, v);
                        if prop == Prop::Level {
                            p.lanes[li].steps[i].on = true;
                        }
                    }
                });
            }
            ui.horizontal(|ui| {
                if btn(ui, "Slide on/off (all)", false, c).on_hover_text("Glide between steps on this lane").clicked() {
                    edit(st, |p| {
                        let on = !p.lanes[li].steps[0].slide;
                        for s in p.lanes[li].steps.iter_mut() {
                            s.slide = on;
                        }
                    });
                }
                if btn(ui, "Clear", false, c).clicked() {
                    edit(st, |p| p.lanes[li] = Lane::default());
                }
                if btn(ui, "Default", false, c).clicked() {
                    edit(st, |p| p.lanes[li] = Patterns::default().lanes[li]);
                }
            });
        });
        let e = &p.x.evolve;
        panel(ui, s, "PATTERN EVOLUTION", Some(&e.on), VIOLET, vec2(380.0, 200.0), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                small(ui, "every");
                choice(ui, s, &e.interval, 64.0);
                mini(ui, s, &e.seed, "Seed", 90.0, VIOLET);
                small(ui, &format!("gen {gen}"));
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                pill(ui, s, &e.lanes, "LANES", VIOLET);
                pill(ui, s, &e.perc, "PERC", VIOLET);
                pill(ui, s, &e.vox, "VOCAL", VIOLET);
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                knob(ui, s, &e.amount, "Amount", VIOLET);
                knob(ui, s, &e.mutation, "Mutate", VIOLET);
                knob(ui, s, &e.stability, "Stable", VIOLET);
                knob(ui, s, &e.step_var, "Steps", VIOLET);
                knob(ui, s, &e.vel_var, "Velocity", VIOLET);
                knob(ui, s, &e.prob_var, "Chance", VIOLET);
                knob(ui, s, &e.ratchet_var, "Ratchet", VIOLET);
            });
            ui.horizontal(|ui| {
                let can_keep = e.on.value() && gen > 0;
                if ui
                    .add_enabled(can_keep, egui::Button::new(egui::RichText::new("Keep evolved").size(10.0)))
                    .on_hover_text("Write the pattern as it is now into the lanes (evolution switches off; Restore undoes)")
                    .clicked()
                {
                    keep_evolved(st, s, gen);
                }
                let has_backup = st.params.gui_store.read().backup.is_some();
                if ui
                    .add_enabled(has_backup, egui::Button::new(egui::RichText::new("Restore original").size(10.0)))
                    .clicked()
                {
                    let b = st.params.gui_store.write().backup.take();
                    if let Some(b) = b {
                        edit(st, |p| *p = *b);
                    }
                }
                if btn(ui, "New seed", false, VIOLET).clicked() {
                    let v = (e.seed.value() % 9999) + 1;
                    s.begin_set_parameter(&e.seed);
                    s.set_parameter(&e.seed, v);
                    s.end_set_parameter(&e.seed);
                }
            });
        });
        let a = &p.x.accent;
        panel(ui, s, "ACCENT ENGINE", Some(&a.on), ROSE, vec2(ui.available_width(), 200.0), |ui| {
            let lvl = sh.accent.load(Ordering::Relaxed);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                mini(ui, s, &a.decay, "Decay", 110.0, ROSE);
                let (m, _) = ui.allocate_exact_size(vec2(60.0, 14.0), Sense::hover());
                ui.painter().rect_filled(m, 3, Color32::from_rgb(9, 9, 11));
                ui.painter().rect_filled(Rect::from_min_size(m.min, vec2(m.width() * lvl, m.height())), 3, ROSE);
            });
            egui::Grid::new("accent_amts").spacing(vec2(4.0, 3.0)).show(ui, |ui| {
                mini(ui, s, &a.volume, "Volume", 84.0, ROSE);
                mini(ui, s, &a.cutoff, "Cutoff", 84.0, ROSE);
                mini(ui, s, &a.drive, "Drive", 84.0, ROSE);
                ui.end_row();
                mini(ui, s, &a.pitch, "Pitch", 84.0, ROSE);
                mini(ui, s, &a.transient, "Transient", 84.0, ROSE);
                mini(ui, s, &a.fm, "FM", 84.0, ROSE);
                ui.end_row();
                mini(ui, s, &a.vox_intensity, "Vox Int", 84.0, ROSE);
                mini(ui, s, &a.breath, "Breath", 84.0, ROSE);
                mini(ui, s, &a.resonance, "Reso", 84.0, ROSE);
                ui.end_row();
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                small(ui, "from");
                pill(ui, s, &a.src_velocity, "VEL", ROSE);
                pill(ui, s, &a.src_lanes, "LANES", ROSE);
                pill(ui, s, &a.src_perc, "PERC", ROSE);
                pill(ui, s, &a.src_vox, "VOX", ROSE);
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                small(ui, "to");
                pill(ui, s, &a.to_synth, "SYNTH", ROSE);
                pill(ui, s, &a.to_kick, "KICK", ROSE);
                pill(ui, s, &a.to_perc, "PERC", ROSE);
                pill(ui, s, &a.to_vox, "VOX", ROSE);
            });
        });
    });
}

/// Writes the currently evolved patterns into the stored ones, keeping a backup.
fn keep_evolved(st: &mut EditorState, s: &ParamSetter, gen: u32) {
    let p = st.params.clone();
    let ev = EvolveSnap::read(&p.x.evolve);
    let before = *p.patterns.read();
    let mut after = before;
    if p.x.evolve.lanes.value() {
        for li in 0..MOD_LANES {
            let shape = lane_shape_mod(&p.x.lanes[li]);
            after.lanes[li].steps = effective(&before.lanes[li], &LaneShape { mode: LaneMode::Pattern, ..shape }, &ev, LaneId::Mod(li), gen, 0);
        }
    }
    if p.x.evolve.perc.value() {
        for li in 0..PERC_LANES {
            let shape = lane_shape_perc(&p.x.perc_lanes[li]);
            after.perc[li].steps = effective(&before.perc[li], &LaneShape { mode: LaneMode::Pattern, ..shape }, &ev, LaneId::Perc(li), gen, 0);
        }
    }
    if p.x.evolve.vox.value() {
        let shape = lane_shape_vox(&p.x.vox_seq);
        after.vox.steps = effective(&before.vox, &LaneShape { mode: LaneMode::Pattern, ..shape }, &ev, LaneId::Vox, gen, 0);
    }
    p.gui_store.write().backup = Some(Box::new(before));
    edit(st, |p| *p = after);
    s.begin_set_parameter(&p.x.evolve.on);
    s.set_parameter(&p.x.evolve.on, false);
    s.end_set_parameter(&p.x.evolve.on);
    st.toast(&st_ctx(), "Kept the evolved pattern (evolution off). Restore brings back the original.");
}

/// The toast helper needs a context; the editor stores the last one it saw.
fn st_ctx() -> egui::Context {
    CTX.with(|c| c.borrow().clone().unwrap_or_default())
}

thread_local! {
    pub(super) static CTX: std::cell::RefCell<Option<egui::Context>> = const { std::cell::RefCell::new(None) };
}

// ================================================================ VOX page

pub(super) fn vox_page(ui: &mut Ui, s: &ParamSetter, st: &mut EditorState) {
    let p = st.params.clone();
    let sh = st.shared.clone();
    let v = &p.x.vox;
    let c = SKY;
    let pats = *p.patterns.read();
    ui.horizontal(|ui| {
        panel(ui, s, "VOCAL ENGINE · formant synthesis", Some(&v.on), c, vec2(560.0, ROW1), |ui| {
            ui.horizontal(|ui| {
                choice(ui, s, &v.source, 150.0);
                choice(ui, s, &v.trigger, 130.0);
                mini(ui, s, &v.root, "Seq root", 100.0, c);
            });
            ui.horizontal_top(|ui| {
                vowel_pad(ui, s, v, sh.vox_vowel.load(Ordering::Relaxed), sh.vox_level.load(Ordering::Relaxed), vec2(196.0, 150.0));
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 1.0;
                        knob(ui, s, &v.tract, "Tract", c);
                        knob_bi(ui, s, &v.formant_shift, "Formant", c);
                        knob(ui, s, &v.breath, "Breath", c);
                        knob(ui, s, &v.nasality, "Nasal", c);
                        knob(ui, s, &v.roughness, "Rough", c);
                        knob(ui, s, &v.intensity, "Intensity", c);
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 1.0;
                        knob(ui, s, &v.unvoiced, "Unvoiced", c);
                        knob(ui, s, &v.resonance, "Reso", c);
                        knob(ui, s, &v.vib_rate, "Vib Rate", VIOLET);
                        knob(ui, s, &v.vib_depth, "Vib Depth", VIOLET);
                        knob(ui, s, &v.fmod_rate, "Fmt Rate", VIOLET);
                        knob(ui, s, &v.fmod_depth, "Fmt Mod", VIOLET);
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        mini(ui, s, &v.glide, "Glide", 92.0, c);
                        mini(ui, s, &v.drive, "Distort", 92.0, c);
                        mini(ui, s, &v.level, "Level", 92.0, c);
                    });
                    if v.source.value() == VoxSource::External {
                        ui.horizontal(|ui| {
                            mini(ui, s, &v.ext_pitch, "Ext pitch", 120.0, c);
                            small(ui, "filters the sidechain input");
                        });
                    }
                });
            });
            small(ui, "Vowel and chant timbres from a glottal pulse and five formants. No words, no voice cloning.");
        });
        panel(ui, s, "VOCAL LAYERS", None, c, vec2(ui.available_width(), ROW1), |ui| {
            ui.horizontal_top(|ui| {
                for li in 0..VOX_LAYERS {
                    let l = &p.x.vox_layers[li];
                    let lc = if li == 0 { c } else { TEAL };
                    ui.vertical(|ui| {
                        ui.set_width(250.0);
                        ui.horizontal(|ui| {
                            power(ui, s, &l.on, lc);
                            small(ui, &format!("LAYER {}", li + 1));
                            mini(ui, s, &l.choir, "Choir", 70.0, lc);
                            mini(ui, s, &l.detune, "Det", 70.0, lc);
                        });
                        let dim = !l.on.value();
                        ui.scope(|ui| {
                            if dim {
                                ui.multiply_opacity(0.45);
                            }
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 1.0;
                                knob_bi(ui, s, &l.pitch, "Pitch", lc);
                                knob_bi(ui, s, &l.formant, "Formant", lc);
                                knob_bi(ui, s, &l.vowel, "Vowel", lc);
                                knob(ui, s, &l.character, "Char", lc);
                                knob(ui, s, &l.breath, "Breath", lc);
                            });
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 1.0;
                                knob(ui, s, &l.intensity, "Intens", lc);
                                knob(ui, s, &l.attack, "Attack", lc);
                                knob(ui, s, &l.release, "Release", lc);
                                knob_bi(ui, s, &l.pan, "Pan", lc);
                                knob(ui, s, &l.level, "Level", lc);
                            });
                        });
                    });
                }
            });
        });
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let q = &p.x.vox_seq;
        let shape = lane_shape_vox(q);
        let ev = EvolveSnap::read(&p.x.evolve);
        let ev = if p.x.evolve.vox.value() { ev } else { EvolveSnap { on: false, ..ev } };
        let eff = effective(&pats.vox, &shape, &ev, LaneId::Vox, generation(st), 0);
        let labels: [String; MAX_STEPS] = std::array::from_fn(|i| vowel_name(pats.vox_ext[i].vowel));
        let cur = sh.vox_step.load(Ordering::Relaxed) as usize;
        panel(ui, s, "VOCAL SEQUENCER", Some(&q.on), c, vec2(640.0, ROW2), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                mini(ui, s, &q.length, "Steps", 70.0, c);
                choice(ui, s, &q.division, 52.0);
                choice(ui, s, &q.mode, 64.0);
                if q.mode.value() == LaneMode::Euclid {
                    mini(ui, s, &q.hits, "Hits", 60.0, c);
                    mini(ui, s, &q.rotation, "Rot", 56.0, c);
                }
                mini(ui, s, &q.humanize, "Humanize", 100.0, c);
                if !v.on.value() || !matches!(v.trigger.value(), VoxTrigger::Sequencer | VoxTrigger::Both) {
                    small(ui, "set Vocal Trigger to Sequencer");
                }
            });
            let out = step_grid(ui, "voxgrid", &pats.vox.steps, &eff, shape.len, if q.on.value() { Some(cur) } else { None }, c, vec2(ui.available_width(), 30.0), true, Some(&labels));
            apply_grid(st, &out, |p| &mut p.vox);
            prop_tabs(ui, &mut st.x.vox_prop, &VOX_PROPS, c);
            let edits = prop_editor(ui, "vprop", &pats.vox.steps, Some(&pats.vox_ext), st.x.vox_prop, shape.len, c, vec2(ui.available_width(), 96.0));
            if !edits.is_empty() {
                let prop = st.x.vox_prop;
                edit(st, |p| {
                    for (i, val) in edits {
                        let (steps, ext) = (&mut p.vox.steps, &mut p.vox_ext);
                        prop_set(&mut steps[i], Some(&mut ext[i]), prop, val);
                    }
                });
            }
            grid_help(ui);
        });
        let r = &p.x.ritual;
        panel(ui, s, "RITUAL ENGINE", Some(&r.on), ROSE, vec2(ui.available_width(), ROW2), |ui| {
            ui.horizontal(|ui| {
                choice(ui, s, &r.style, 130.0);
                pill(ui, s, &r.call_response, "CALL & RESPONSE", ROSE);
            });
            small(ui, match r.style.value() {
                RitualStyle::Off => "No style: the vocal plays as set.",
                RitualStyle::Chant => "Deep layered chant drifting slowly through the vowels.",
                RitualStyle::Shout => "Short shouts: pitch falls, rough and loud.",
                RitualStyle::Breath => "Breath-like: mostly air, little tone.",
                RitualStyle::Pulse => "Vowel pulses on every sixteenth, stepping the vowel.",
                RitualStyle::CallResponse => "Layer 1 calls, layer 2 answers on alternate hits.",
                RitualStyle::Stab => "Very short, accented vocal stabs.",
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                knob(ui, s, &r.intensity, "Intensity", ROSE);
                knob(ui, s, &r.organic, "Organic", ROSE);
                knob(ui, s, &r.poly_mod, "Poly Mod", ROSE);
                knob(ui, s, &r.perc_prob, "Chance", ROSE);
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                mini(ui, s, &r.perc_trigger, "Perc > vocal lane", 160.0, ROSE);
                mini(ui, s, &r.accent_cycle, "Accent every", 140.0, ROSE);
            });
            small(ui, "Organic loosens perc + vocal timing. Poly Mod bends vowels in 3-against-4.");
            small(ui, "Perc > vocal: hits on that perc lane fire vocal events.");
        });
    });
}

/// XY pad: across = vowel A..U, up = character masculine..feminine.
fn vowel_pad(ui: &mut Ui, s: &ParamSetter, v: &VoxParams, live: f32, level: f32, size: egui::Vec2) {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let pt = ui.painter();
    screen(pt, r);
    for (i, n) in ["A", "E", "I", "O", "U"].iter().enumerate() {
        let x = r.left() + 10.0 + (r.width() - 20.0) * i as f32 / 4.0;
        pt.vline(x, r.y_range().shrink(14.0), stroke(1.0, Color32::from_rgb(28, 27, 32)));
        pt.text(pos2(x, r.bottom() - 7.0), Align2::CENTER_CENTER, *n, FontId::proportional(11.0), DIM);
    }
    pt.text(r.left_top() + vec2(4.0, 3.0), Align2::LEFT_TOP, "fem", FontId::proportional(9.0), DIM);
    pt.text(pos2(r.left() + 4.0, r.center().y - 14.0), Align2::LEFT_TOP, "andro", FontId::proportional(9.0), DIM);
    pt.text(pos2(r.left() + 4.0, r.bottom() - 26.0), Align2::LEFT_TOP, "masc", FontId::proportional(9.0), DIM);
    let to_pos = |vow: f32, ch: f32| pos2(r.left() + 10.0 + (r.width() - 20.0) * vow / 4.0, r.bottom() - 16.0 - (r.height() - 30.0) * ch);
    if resp.drag_started() || resp.clicked() {
        s.begin_set_parameter(&v.vowel);
        s.begin_set_parameter(&v.character);
    }
    if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let vow = ((pos.x - r.left() - 10.0) / (r.width() - 20.0) * 4.0).clamp(0.0, 4.0);
            let ch = ((r.bottom() - 16.0 - pos.y) / (r.height() - 30.0)).clamp(0.0, 1.0);
            s.set_parameter(&v.vowel, vow);
            s.set_parameter(&v.character, ch);
        }
    }
    if resp.drag_stopped() || resp.clicked() {
        s.end_set_parameter(&v.vowel);
        s.end_set_parameter(&v.character);
    }
    let p = to_pos(v.vowel.value(), v.character.value());
    pt.circle_stroke(p, 7.0, stroke(1.5, SKY));
    if level > 0.001 {
        let lp = to_pos(live, v.character.value());
        pt.circle_filled(lp, 3.0 + (level * 30.0).min(6.0), SKY.gamma_multiply(0.6));
    }
    resp.on_hover_text("Drag: left-right = vowel (A E I O U), up-down = vocal character (masculine > androgynous > feminine)");
}

// ================================================================ MOD page

pub(super) fn mod_page(ui: &mut Ui, s: &ParamSetter, st: &mut EditorState) {
    let p = st.params.clone();
    let sh = st.shared.clone();
    ui.horizontal(|ui| {
        panel(ui, s, "MODULATION MATRIX", None, VIOLET, vec2(620.0, ROW1), |ui| {
            for i in 0..MATRIX_SLOTS {
                let m = &p.x.matrix[i];
                let active = m.source.value() != ModSource::Off && m.dest.value() != ModDest::None;
                let col = if active { VIOLET } else { DIM };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(egui::RichText::new(format!("{}", i + 1)).size(10.0).color(col));
                    choice(ui, s, &m.source, 130.0);
                    ui.label(egui::RichText::new(">").color(col));
                    choice(ui, s, &m.dest, 130.0);
                    mini(ui, s, &m.amount, "Depth", 130.0, VIOLET);
                    let v = sh.matrix_value[i].load(Ordering::Relaxed);
                    let (r, _) = ui.allocate_exact_size(vec2(110.0, 14.0), Sense::hover());
                    let pt = ui.painter();
                    pt.rect_filled(r, 3, Color32::from_rgb(9, 9, 11));
                    pt.vline(r.center().x, r.y_range(), stroke(1.0, EDGE));
                    if active {
                        let w = (v.clamp(-1.0, 1.0)) * r.width() * 0.5;
                        let bar = if w >= 0.0 {
                            Rect::from_min_max(pos2(r.center().x, r.top()), pos2(r.center().x + w, r.bottom()))
                        } else {
                            Rect::from_min_max(pos2(r.center().x + w, r.top()), pos2(r.center().x, r.bottom()))
                        };
                        pt.rect_filled(bar, 2, VIOLET);
                    }
                });
            }
            small(ui, "Sources: LFOs, envelopes, lanes, gate, vocal seq, velocity, accent, random, evolution, followers, kick, perc, motion.");
        });
        panel(ui, s, "PRESET MORPH", None, AMBER, vec2(ui.available_width(), ROW1), |ui| {
            morph_panel(ui, s, st);
        });
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        panel(ui, s, "MOTION RECORDER · parameter recording", None, TEAL, vec2(620.0, ROW2), |ui| {
            for slot in 0..MOTION_SLOTS {
                motion_slot(ui, s, st, slot);
            }
            ui.horizontal(|ui| {
                toggle(ui, "Replace while armed", &mut st.x.rec_replace, TEAL)
                    .on_hover_text("On: the armed pass overwrites the whole loop with the pad. Off: overdub only while you hold the pad.");
                small(ui, "Arm, press play, move the pad. Playback is a modulation source too.");
            });
        });
        panel(ui, s, "SOUND VARIATION", None, LIME, vec2(ui.available_width(), ROW2), |ui| {
            variation_panel(ui, s, st);
        });
    });
}

fn motion_slot(ui: &mut Ui, s: &ParamSetter, st: &mut EditorState, slot: usize) {
    let p = st.params.clone();
    let m = &p.x.motion[slot];
    let c = if slot == 0 { TEAL } else { SKY };
    let ph = st.shared.motion_phase[slot].load(Ordering::Relaxed);
    let pats = *p.patterns.read();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        power(ui, s, &m.play, c);
        small(ui, &format!("M{}", slot + 1));
        choice(ui, s, &m.dest, 110.0);
        mini(ui, s, &m.depth, "Depth", 90.0, c);
        choice(ui, s, &m.length, 60.0);
        choice(ui, s, &m.quantize, 50.0);
        let armed = st.x.rec_armed[slot];
        if btn(ui, if armed { "REC" } else { "Arm" }, armed, ROSE).clicked() {
            st.x.rec_armed[slot] = !armed;
            st.x.last_rec_idx[slot] = None;
        }
        if btn(ui, "Clear", false, c).clicked() {
            edit(st, |p| p.motion[slot] = Motion::default());
        }
    });
    ui.horizontal(|ui| {
        // Curve with playhead.
        let (r, _) = ui.allocate_exact_size(vec2(380.0, 52.0), Sense::hover());
        screen(ui.painter(), r);
        let mo = pats.motion[slot];
        if mo.recorded {
            plot(ui.painter(), r.shrink(3.0), 128, c, 1.5, |x| mo.at(x));
        }
        let x = r.left() + ph * r.width();
        ui.painter().vline(x, r.y_range(), stroke(1.0, Color32::WHITE));
        // Performance pad.
        let (pr, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click_and_drag());
        let pt = ui.painter();
        pt.rect_filled(pr, 5, Color32::from_rgb(9, 9, 11));
        pt.hline(pr.x_range(), pr.center().y, stroke(1.0, EDGE));
        if resp.dragged() || resp.is_pointer_button_down_on() {
            if let Some(pos) = resp.interact_pointer_pos() {
                st.x.pad[slot] = (1.0 - (pos.y - pr.top()) / pr.height() * 2.0).clamp(-1.0, 1.0);
            }
            st.x.pad_touch[slot] = true;
        } else {
            st.x.pad_touch[slot] = false;
        }
        let y = pr.center().y - st.x.pad[slot] * pr.height() * 0.5;
        pt.hline(pr.x_range().shrink(4.0), y, stroke(2.0, if st.x.pad_touch[slot] { Color32::WHITE } else { c }));
        pt.text(pr.left_top() + vec2(4.0, 2.0), Align2::LEFT_TOP, "pad: drag up/down", FontId::proportional(9.0), DIM);
    });
    // Write into the loop while armed and the clock runs.
    let clock = st.shared.playing.load(Ordering::Relaxed) || st.shared.seq_running.load(Ordering::Relaxed);
    if st.x.rec_armed[slot] && clock && (st.x.rec_replace || st.x.pad_touch[slot]) {
        let idx = ((ph * MOTION_POINTS as f32) as usize).min(MOTION_POINTS - 1);
        let v = st.x.pad[slot];
        let from = st.x.last_rec_idx[slot].unwrap_or(idx);
        edit(st, |p| {
            let mo = &mut p.motion[slot];
            // Fill every point passed since the last frame (handles the wrap).
            let mut i = from;
            for _ in 0..MOTION_POINTS {
                mo.set(i, v);
                if i == idx {
                    break;
                }
                i = (i + 1) % MOTION_POINTS;
            }
            mo.recorded = true;
        });
        st.x.last_rec_idx[slot] = Some(idx);
        if !m.play.value() {
            s.begin_set_parameter(&m.play);
            s.set_parameter(&m.play, true);
            s.end_set_parameter(&m.play);
        }
    } else if !st.x.pad_touch[slot] {
        st.x.last_rec_idx[slot] = None;
    }
}

// ---------------------------------------------------------------- morph

fn take_snapshot(st: &EditorState, name: &str) -> Snapshot {
    Snapshot {
        name: name.to_string(),
        values: st
            .param_map
            .iter()
            .filter(|(id, _)| !KEEP_ON_PRESET.contains(&id.as_str()) && id != "morph")
            .map(|(id, ptr)| (id.clone(), unsafe { ptr.unmodulated_normalized_value() }))
            .collect(),
        patterns: Some(Box::new(*st.params.patterns.read())),
    }
}

/// Sets every parameter in `values` (normalized) through the host.
fn apply_values(st: &EditorState, s: &ParamSetter, values: &[(String, f32)]) {
    let ctx = s.raw_context;
    for (id, ptr) in &st.param_map {
        if let Some((_, v)) = values.iter().find(|(k, _)| k == id) {
            unsafe {
                if (ptr.unmodulated_normalized_value() - v).abs() > 1e-6 {
                    ctx.raw_begin_set_parameter(*ptr);
                    ctx.raw_set_parameter_normalized(*ptr, *v);
                    ctx.raw_end_set_parameter(*ptr);
                }
            }
        }
    }
}

fn apply_snapshot(st: &EditorState, s: &ParamSetter, snap: &Snapshot) {
    apply_values(st, s, &snap.values);
    if let Some(p) = &snap.patterns {
        edit(st, |q| *q = **p);
    }
}

fn morph_panel(ui: &mut Ui, s: &ParamSetter, st: &mut EditorState) {
    let p = st.params.clone();
    let (a_name, b_name) = {
        let g = p.gui_store.read();
        (g.morph_a.as_ref().map(|x| x.name.clone()), g.morph_b.as_ref().map(|x| x.name.clone()))
    };
    let cur_name = p.preset_name.read().clone();
    for (slot, name) in [("A", a_name.clone()), ("B", b_name.clone())] {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(slot).size(16.0).strong().color(AMBER));
            let label = name.clone().unwrap_or_else(|| "empty".into());
            ui.label(egui::RichText::new(label).size(11.0).color(if name.is_some() { TEXT } else { DIM }));
            ui.add_space((ui.available_width() - 120.0).max(0.0));
            if btn(ui, "Capture current", false, AMBER).on_hover_text("Store the current sound in this slot").clicked() {
                let snap = take_snapshot(st, &cur_name);
                let mut g = p.gui_store.write();
                if slot == "A" {
                    g.morph_a = Some(snap);
                } else {
                    g.morph_b = Some(snap);
                }
                st.x.last_morph = -1.0;
            }
        });
    }
    let ready = a_name.is_some() && b_name.is_some();
    ui.horizontal(|ui| {
        knob(ui, s, &p.x.morph, "Morph", AMBER);
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 6.0, 40.0), Sense::click_and_drag());
        let pt = ui.painter();
        pt.rect_filled(r, 6, Color32::from_rgb(9, 9, 11));
        let m = p.x.morph.value();
        pt.rect_filled(Rect::from_min_size(r.min, vec2(r.width() * m, r.height())), 6, AMBER.gamma_multiply(0.3));
        pt.text(r.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, "A", FontId::proportional(14.0), TEXT);
        pt.text(r.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, "B", FontId::proportional(14.0), TEXT);
        pt.vline(r.left() + r.width() * m, r.y_range(), stroke(2.0, AMBER));
        if resp.drag_started() {
            s.begin_set_parameter(&p.x.morph);
        }
        if resp.dragged() || resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                if resp.clicked() {
                    s.begin_set_parameter(&p.x.morph);
                }
                s.set_parameter(&p.x.morph, ((pos.x - r.left()) / r.width()).clamp(0.0, 1.0));
                if resp.clicked() {
                    s.end_set_parameter(&p.x.morph);
                }
            }
        }
        if resp.drag_stopped() {
            s.end_set_parameter(&p.x.morph);
        }
    });
    if ready {
        small(ui, "Continuous controls glide between A and B; switches and choices flip at the middle.");
    } else {
        small(ui, "Capture a sound into A and another into B, then move Morph (automatable).");
    }
    small(ui, "Morphing runs in this window: keep Stampede open while automating it.");
    // Apply the morph when it moved (from the knob, the bar or host automation).
    let m = p.x.morph.value();
    if ready && (m - st.x.last_morph).abs() > 1e-4 {
        let crossed = (m >= 0.5) != (st.x.last_morph >= 0.5) || st.x.last_morph < 0.0;
        st.x.last_morph = m;
        let g = p.gui_store.read().clone();
        if let (Some(a), Some(b)) = (g.morph_a, g.morph_b) {
            let mut vals = Vec::with_capacity(a.values.len());
            for (id, va) in &a.values {
                let Some((_, vb)) = b.values.iter().find(|(k, _)| k == id) else { continue };
                let Some((_, ptr)) = st.param_map.iter().find(|(k, _)| k == id) else { continue };
                let stepped = unsafe { ptr.step_count().is_some() };
                let v = if stepped { if m < 0.5 { *va } else { *vb } } else { va + (vb - va) * m };
                vals.push((id.clone(), v));
            }
            apply_values(st, s, &vals);
            if crossed {
                let pick = if m < 0.5 { a.patterns } else { b.patterns };
                if let Some(pp) = pick {
                    edit(st, |q| *q = *pp);
                }
            }
        }
    }
    ui.horizontal(|ui| {
        small(ui, "Pattern memory:");
        for i in 0..4 {
            let has = p.gui_store.read().slots.get(i).map(|x| x.is_some()).unwrap_or(false);
            let r = btn(ui, &format!("{}", i + 1), has, AMBER).on_hover_text("Click = recall, Shift-click = store the current step data");
            if r.clicked() {
                if ui.input(|i| i.modifiers.shift) {
                    let cur = Box::new(*p.patterns.read());
                    let mut g = p.gui_store.write();
                    while g.slots.len() <= i {
                        g.slots.push(None);
                    }
                    g.slots[i] = Some(cur);
                } else if let Some(Some(pp)) = p.gui_store.read().slots.get(i).cloned() {
                    edit(st, |q| *q = *pp);
                }
            }
        }
    });
}

// ---------------------------------------------------------------- variation

fn group_of(id: &str) -> Group {
    const SESSION: &[&str] = &["tsrc", "bpm", "master", "morph", "mx_limit", "mx_synon"];
    if SESSION.contains(&id) {
        return Group::Session;
    }
    let base = id.split('_').next().unwrap_or(id);
    let arr = id.rsplit_once('_').map(|(b, n)| n.chars().all(|c| c.is_ascii_digit()) && !b.contains('_')).unwrap_or(false);
    if arr {
        if base.starts_with('p') && base != "pitch" {
            return Group::Perc;
        }
        if base.starts_with('v') {
            return Group::Vocal;
        }
        if base.starts_with('l') || base.starts_with('m') {
            return Group::Mod;
        }
    }
    match base {
        "k" => Group::Kick,
        "rb" => Group::Rumble,
        "rs" => Group::Reso,
        "pc" => Group::Perc,
        "vx" | "vs" | "rt" => Group::Vocal,
        "tr" | "wf" | "mt" | "gr" | "sf" | "mb" | "sm" | "mx" => Group::Fx,
        "ev" | "ac" | "l1" | "l2" => Group::Mod,
        _ => {
            if id.starts_with("drv") || id.starts_with("phs") || id.starts_with("dly") || id.starts_with("rvb") || id == "width" {
                Group::Fx
            } else {
                Group::Synth
            }
        }
    }
}

fn is_pitch(id: &str) -> bool {
    ["oct", "semi", "fine", "tune", "fund", "freq", "root", "pitch", "chord", "subf", "ringf", "bend", "pamt"]
        .iter()
        .any(|k| id.contains(k))
}

fn is_rhythm(id: &str) -> bool {
    ["div", "len", "steps", "swing", "gate_", "hits", "rot", "mode", "trig", "every", "seed", "gsteps", "pseqlen"]
        .iter()
        .any(|k| id.contains(k))
}

fn is_level(id: &str) -> bool {
    ["lvl", "level", "mix", "out", "sublvl", "noiselvl"].iter().any(|k| id.contains(k))
}

fn is_switch(id: &str, ptr: &ParamPtr) -> bool {
    let two = unsafe { ptr.step_count() } == Some(1);
    two && (id.ends_with("on") || id.contains("on_") || id.contains("_on") || id.starts_with("mx_"))
}

fn randomize(st: &mut EditorState, s: &ParamSetter) {
    st.x.undo.push(take_snapshot(st, "before variation"));
    if st.x.undo.len() > 16 {
        st.x.undo.remove(0);
    }
    st.x.var_seed = st.x.var_seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
    let seed = st.x.var_seed;
    let amt = st.x.var_amount;
    let mut vals = Vec::new();
    for (n, (id, ptr)) in st.param_map.iter().enumerate() {
        let g = group_of(id);
        if g == Group::Session {
            continue;
        }
        let gi = GROUPS.iter().position(|(gg, _)| *gg == g).unwrap_or(0);
        if !st.x.var_groups[gi] {
            continue;
        }
        if (st.x.lock_pitch && is_pitch(id)) || (st.x.lock_rhythm && is_rhythm(id)) || (st.x.lock_levels && is_level(id)) {
            continue;
        }
        if is_switch(id, ptr) && !st.x.var_switches {
            continue;
        }
        let r = |k: u32| hash_unit(seed, n as u32, k, 0x7A21);
        let cur = unsafe { ptr.unmodulated_normalized_value() };
        let steps = unsafe { ptr.step_count() };
        let mut v = match steps {
            None => cur + (r(0) * 2.0 - 1.0) * amt * 0.6,
            Some(k) => {
                if r(1) < amt * 0.5 {
                    (r(2) * (k + 1) as f32).floor().min(k as f32) / k.max(1) as f32
                } else {
                    cur
                }
            }
        }
        .clamp(0.0, 1.0);
        // Constraints: keep feedback and resonance out of the runaway zone, levels audible.
        if id.contains("fb") || id.contains("feedback") {
            v = v.min(0.8);
        }
        if id.ends_with("res") || id.contains("reso") {
            v = v.min(0.85);
        }
        if is_level(id) {
            v = v.max(0.25);
        }
        if (v - cur).abs() > 1e-6 {
            vals.push((id.clone(), v));
        }
    }
    apply_values(st, s, &vals);
    *st.params.preset_name.write() = "Variation".into();
}

fn variation_panel(ui: &mut Ui, s: &ParamSetter, st: &mut EditorState) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Amount").size(10.0).color(DIM));
        ui.add(egui::Slider::new(&mut st.x.var_amount, 0.02..=1.0).show_value(true).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)));
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
        for (i, (_, name)) in GROUPS.iter().enumerate() {
            toggle(ui, name, &mut st.x.var_groups[i], LIME);
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
        small(ui, "lock:");
        toggle(ui, "Pitch & tuning", &mut st.x.lock_pitch, SKY);
        toggle(ui, "Rhythm", &mut st.x.lock_rhythm, SKY);
        toggle(ui, "Levels", &mut st.x.lock_levels, SKY);
        toggle(ui, "Allow on/off", &mut st.x.var_switches, AMBER);
    });
    ui.horizontal(|ui| {
        if ui.add(egui::Button::new(egui::RichText::new("Randomize").size(12.0).color(Color32::BLACK)).fill(LIME).min_size(vec2(90.0, 24.0))).clicked() {
            randomize(st, s);
        }
        let can_undo = !st.x.undo.is_empty();
        if ui.add_enabled(can_undo, egui::Button::new("Restore previous")).clicked() {
            if let Some(snap) = st.x.undo.pop() {
                apply_snapshot(st, s, &snap);
            }
        }
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        small(ui, "variations:");
        for i in 0..8 {
            let has = st.x.variations[i].is_some();
            let r = btn(ui, &format!("{}", i + 1), has, LIME).on_hover_text("Click = compare (load), Shift-click = store the current sound here");
            if r.clicked() {
                if ui.input(|i| i.modifiers.shift) || !has {
                    st.x.variations[i] = Some(take_snapshot(st, &format!("Variation {}", i + 1)));
                } else if let Some(v) = st.x.variations[i].clone() {
                    st.x.undo.push(take_snapshot(st, "before compare"));
                    apply_snapshot(st, s, &v);
                }
            }
        }
    });
    small(ui, "Save a variation you like with the preset browser (Save as user preset).");
}

// ================================================================ SHAPE page (inserts)

pub(super) fn shape_page(ui: &mut Ui, s: &ParamSetter, st: &mut EditorState) {
    let p = st.params.clone();
    let sh = st.shared.clone();
    let t = ui.input(|i| i.time) as f32;
    ui.horizontal(|ui| {
        let tr = &p.x.transient;
        let c = SKY;
        panel(ui, s, "TRANSIENT DESIGNER", Some(&tr.on), c, vec2(540.0, ROW1), |ui| {
            ui.horizontal(|ui| {
                small(ui, "on");
                choice(ui, s, &tr.target, 150.0);
                let g = sh.transient_gain.load(Ordering::Relaxed);
                let (m, _) = ui.allocate_exact_size(vec2(80.0, 14.0), Sense::hover());
                ui.painter().rect_filled(m, 3, Color32::from_rgb(9, 9, 11));
                ui.painter().rect_filled(Rect::from_min_size(m.min, vec2(m.width() * g.min(1.0), m.height())), 3, c);
            });
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::hover());
            screen(ui.painter(), r);
            let (a, su) = (tr.attack.value(), tr.sustain.value());
            plot(ui.painter(), r.shrink(5.0), 100, c.gamma_multiply(0.35), 1.2, |x| (-x * 6.0).exp() * 1.6 - 0.8);
            plot(ui.painter(), r.shrink(5.0), 100, c, 1.8, |x| {
                let e = (-x * 6.0).exp();
                let att = if x < 0.08 { 1.0 + a * (1.0 - x / 0.08) } else { 1.0 };
                let sus = if x > 0.08 { 1.0 + su * (x - 0.08).min(0.4) * 2.0 } else { 1.0 };
                (e * att * sus).min(1.0) * 1.6 - 0.8
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                knob_bi(ui, s, &tr.attack, "Attack", c);
                knob_bi(ui, s, &tr.sustain, "Sustain", c);
                knob(ui, s, &tr.amount, "Amount", c);
                knob_bi(ui, s, &tr.body, "Body", c);
                knob(ui, s, &tr.decay, "Decay", c);
                knob(ui, s, &tr.punch, "Punch", c);
                knob(ui, s, &tr.softness, "Soft", c);
                knob(ui, s, &tr.saturation, "Sat", c);
                knob_bi(ui, s, &tr.focus, "Focus", c);
                knob(ui, s, &tr.crossover, "X-over", c);
            });
            ui.horizontal(|ui| {
                mini(ui, s, &tr.output, "Output", 120.0, c);
                small(ui, "Reacts to the signal: fast vs slow envelope followers. Focus < 0 = lows, > 0 = highs.");
            });
        });
        let f = &p.x.fold;
        let c = EMBER;
        panel(ui, s, "INDUSTRIAL WAVEFOLDER", Some(&f.on), c, vec2(ui.available_width(), ROW1), |ui| {
            ui.horizontal(|ui| {
                small(ui, "on");
                choice(ui, s, &f.target, 150.0);
                small(ui, "2x oversampled");
            });
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::hover());
            screen(ui.painter(), r);
            let (fold, sym, bias, harm) = (f.fold.value(), f.symmetry.value(), f.bias.value(), f.intensity.value());
            let lvl = sh.fold_level.load(Ordering::Relaxed);
            plot(ui.painter(), r.shrink(5.0), 160, c, 1.6, |x| {
                let u = (TAU * x).sin() * (1.0 + f.drive.value() * 6.0) * (1.0 + fold * 5.0) * 0.5 + bias * 0.8;
                let u = if u > 0.0 { u * (1.0 + sym * 0.8) } else { u * (1.0 - sym * 0.8) };
                let mut z = (u * PI * 0.5).sin();
                z += ((z * (1.0 + harm * 3.0) * PI * 0.5).sin() - z) * harm;
                z * (0.85 + lvl * 0.3 * (t * 7.0).sin())
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                knob(ui, s, &f.fold, "Fold", c);
                knob_bi(ui, s, &f.symmetry, "Symmetry", c);
                knob(ui, s, &f.drive, "Drive", c);
                knob_bi(ui, s, &f.bias, "Bias", c);
                knob(ui, s, &f.feedback, "Fdbk", c);
                knob(ui, s, &f.intensity, "Harmonic", c);
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                knob_bi(ui, s, &f.pre_filter, "Pre-Filt", c);
                knob(ui, s, &f.post_filter, "Post LP", c);
                knob(ui, s, &f.mix, "Mix", c);
                knob(ui, s, &f.output, "Output", c);
            });
        });
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let m = &p.x.metal;
        let c = TEAL;
        panel(ui, s, "METALLIC FREQUENCY SHIFTER", Some(&m.on), c, vec2(540.0, ROW2), |ui| {
            ui.horizontal(|ui| {
                small(ui, "on");
                choice(ui, s, &m.target, 150.0);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().min(200.0), 22.0), Sense::hover());
                let lvl = sh.metal_level.load(Ordering::Relaxed);
                draw_icon(ui.painter(), r, Icon::Phaser, if m.on.value() { c } else { DIM }, (lvl * 6.0).min(1.0), t);
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                knob_bi(ui, s, &m.shift, "Shift", c);
                knob_bi(ui, s, &m.offset, "Offset", c);
                knob(ui, s, &m.stereo, "Stereo", c);
                knob(ui, s, &m.feedback, "Fdbk", c);
                knob(ui, s, &m.mix, "Mix", c);
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                knob(ui, s, &m.ring, "Ring", AMBER);
                knob(ui, s, &m.ring_freq, "Ring Hz", AMBER);
                knob(ui, s, &m.fm, "FM", ROSE);
                knob(ui, s, &m.rate, "Mod Rate", ROSE);
                knob(ui, s, &m.resonance, "Metal Res", c);
                knob(ui, s, &m.tune, "Res Tune", c);
                knob(ui, s, &m.inharmonic, "Inharm", c);
            });
            small(ui, "Shifting moves every partial by the same Hz, so harmonics turn inharmonic: bells, machines, metal.");
        });
        let mb = &p.x.mbdrive;
        let c = ROSE;
        panel(ui, s, "MULTIBAND DRIVE", Some(&mb.on), c, vec2(ui.available_width(), ROW2), |ui| {
            ui.horizontal(|ui| {
                choice(ui, s, &mb.character, 90.0);
                small(ui, "on the whole mix · 2x oversampled per band");
            });
            for (b, (name, d, l)) in [("LOW", &mb.drive_low, &mb.level_low), ("MID", &mb.drive_mid, &mb.level_mid), ("HIGH", &mb.drive_high, &mb.level_high)].into_iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(egui::RichText::new(name).size(10.0).color(c));
                    ui.add_space(30.0 - name.len() as f32 * 6.0);
                    mini(ui, s, d, "Drive", 140.0, c);
                    mini(ui, s, l, "Level", 120.0, c);
                    let lvl = sh.mb_level[b].load(Ordering::Relaxed);
                    let (m, _) = ui.allocate_exact_size(vec2(60.0, 12.0), Sense::hover());
                    ui.painter().rect_filled(m, 3, Color32::from_rgb(9, 9, 11));
                    ui.painter().rect_filled(Rect::from_min_size(m.min, vec2(m.width() * (lvl * 20.0).min(1.0), m.height())), 3, c);
                });
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                knob(ui, s, &mb.x_low, "Low X", c);
                knob(ui, s, &mb.x_high, "High X", c);
                knob(ui, s, &mb.saturation, "Sat", c);
                knob(ui, s, &mb.mix, "Mix", c);
                knob(ui, s, &mb.output, "Output", c);
            });
        });
    });
}

// ================================================================ SPACE page

pub(super) fn space_page(ui: &mut Ui, s: &ParamSetter, st: &mut EditorState) {
    let p = st.params.clone();
    let sh = st.shared.clone();
    let t = ui.input(|i| i.time) as f32;
    ui.horizontal(|ui| {
        let g = &p.x.granular;
        let c = VIOLET;
        panel(ui, s, "GRANULAR TEXTURE", Some(&g.on), c, vec2(540.0, ROW1), |ui| {
            ui.horizontal(|ui| {
                choice(ui, s, &g.direction, 80.0);
                pill(ui, s, &g.freeze, "FREEZE", SKY);
                pill(ui, s, &g.sync, "TEMPO SYNC", c);
                small(ui, "on the synth + vocal path (and the perc send)");
            });
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
            screen(ui.painter(), r);
            let act = sh.grain_level.load(Ordering::Relaxed);
            let n = (8.0 + act * 60.0) as usize;
            for i in 0..n {
                let k = hash_unit(i as u32, (t * 6.0) as u32, 3, 1);
                let y = hash_unit(i as u32, (t * 6.0) as u32, 4, 1);
                let x = r.left() + r.width() * (1.0 - (g.position.value() / 3000.0 + k * g.pos_random.value()).min(1.0));
                let w = (g.size.value() / 600.0 * 40.0).max(2.0);
                ui.painter().rect_filled(
                    Rect::from_center_size(pos2(x, r.top() + 6.0 + y * (r.height() - 12.0)), vec2(w, 4.0)),
                    2,
                    c.gamma_multiply(if g.on.value() { 0.3 + act * 2.0 } else { 0.15 }),
                );
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                knob(ui, s, &g.size, "Size", c);
                knob(ui, s, &g.density, "Density", c);
                knob(ui, s, &g.position, "Position", c);
                knob(ui, s, &g.pos_random, "Pos Rnd", c);
                knob_bi(ui, s, &g.pitch, "Pitch", c);
                knob(ui, s, &g.pitch_random, "Pitch Rnd", c);
                knob(ui, s, &g.spread, "Spread", c);
                knob(ui, s, &g.feedback, "Fdbk", c);
                knob(ui, s, &g.texture, "Texture", c);
                knob(ui, s, &g.mix, "Mix", c);
            });
        });
        let f = &p.x.freeze;
        let c = SKY;
        panel(ui, s, "SPECTRAL FREEZE", Some(&f.on), c, vec2(ui.available_width(), ROW1), |ui| {
            ui.horizontal(|ui| {
                let on = f.freeze.value();
                let b = egui::Button::new(egui::RichText::new(if on { "FROZEN" } else { "FREEZE" }).size(13.0).color(if on { Color32::BLACK } else { TEXT }))
                    .fill(if on { c } else { PANEL_HI })
                    .min_size(vec2(110.0, 26.0));
                if ui.add(b).on_hover_text("Capture the spectrum and hold it (automatable)").clicked() {
                    s.begin_set_parameter(&f.freeze);
                    s.set_parameter(&f.freeze, !on);
                    s.end_set_parameter(&f.freeze);
                }
                let lvl = sh.freeze_level.load(Ordering::Relaxed);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                screen(ui.painter(), r);
                let focus = (f.focus.value() / 16000.0).sqrt();
                plot(ui.painter(), r.shrink(3.0), 80, c, 1.4, |x| {
                    let d = (x - focus) / (0.05 + f.focus_width.value() * 0.6);
                    (-(d * d)).exp() * (0.5 + lvl * 3.0).min(1.0) * 1.6 - 0.8
                });
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                knob(ui, s, &f.position, "Position", c);
                knob(ui, s, &f.focus, "Focus", c);
                knob(ui, s, &f.focus_width, "Width", c);
                knob(ui, s, &f.decay, "Decay", c);
                knob_bi(ui, s, &f.shift, "Pitch", c);
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                knob(ui, s, &f.blur, "Blur", c);
                knob(ui, s, &f.feedback, "Fdbk", c);
                knob(ui, s, &f.texture, "Texture", c);
                knob(ui, s, &f.mix, "Mix", c);
            });
            small(ui, "Position = how far back in the last ~0.25 s to capture. Off = live spectral smear.");
        });
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let m = &p.x.stereo;
        let c = TEAL;
        panel(ui, s, "STEREO MOTION", Some(&m.on), c, vec2(440.0, ROW2), |ui| {
            ui.horizontal(|ui| {
                pill(ui, s, &m.sync, "SYNC", c);
                if m.sync.value() {
                    choice(ui, s, &m.division, 64.0);
                } else {
                    mini(ui, s, &m.rate, "Speed", 110.0, c);
                }
                let pan = sh.motion_pan.load(Ordering::Relaxed);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
                screen(ui.painter(), r);
                ui.painter().circle_filled(pos2(r.center().x + pan * r.width() * 0.45, r.center().y), 5.0, if m.on.value() { c } else { DIM });
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                knob(ui, s, &m.autopan, "Auto-Pan", c);
                knob(ui, s, &m.rotate, "Rotate", c);
                knob(ui, s, &m.width_mod, "Width Mod", c);
                knob(ui, s, &m.phase, "Phase", c);
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                knob(ui, s, &m.random, "Random", c);
                knob(ui, s, &m.bass_mono, "Mono <", c);
            });
            small(ui, "Mono-safe: balance panning and M/S rotation; lows stay mono.");
        });
        let x = &p.x.mixer;
        let c = AMBER;
        panel(ui, s, "MIXER · layers", None, c, vec2(ui.available_width(), ROW2), |ui| {
            ui.horizontal(|ui| {
                power(ui, s, &x.synth_on, c);
                small(ui, "SYNTH LAYER (oscillators, filter)");
                ui.add_space(20.0);
                pill(ui, s, &x.safety, "OUTPUT SAFETY CLIP", c);
            });
            egui::Grid::new("mixer").spacing(vec2(6.0, 4.0)).show(ui, |ui| {
                for (name, lvl, pan) in [
                    ("Synth", &x.synth_level, &x.synth_pan),
                    ("Drums (kick/perc/reso)", &x.drums_level, &x.drums_pan),
                    ("Vocal", &x.vox_level, &x.vox_pan),
                ] {
                    ui.label(egui::RichText::new(name).size(10.0).color(TEXT));
                    mini(ui, s, lvl, "Level", 150.0, c);
                    mini(ui, s, pan, "Pan", 130.0, c);
                    ui.end_row();
                }
                ui.label(egui::RichText::new("Rumble").size(10.0).color(TEXT));
                mini(ui, s, &p.x.rumble.level, "Level", 150.0, c);
                mini(ui, s, &x.rumble_pan, "Pan", 130.0, c);
                ui.end_row();
                ui.label(egui::RichText::new("Perc / reso to FX").size(10.0).color(TEXT));
                mini(ui, s, &x.perc_fx, "Send", 150.0, c);
                ui.end_row();
            });
            hint(ui, "The kick, rumble and sub skip the delay/reverb/granular chain and the pump.");
        });
    });
}

// ---------------------------------------------------------------- percussion samples

/// Folder the file picker opens in (last one used).
static LAST_DIR: parking_lot::Mutex<Option<std::path::PathBuf>> = parking_lot::Mutex::new(None);
static PICKER_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Name shown for a lane: the sample's file name when it plays one, else the instrument.
fn lane_label(sh: &Shared, lp: &PercLaneParams, li: usize) -> String {
    let inst = lp.instrument.value().variants_name();
    match sh.samples.info(li) {
        (_, _, Some(d)) if lp.sample_mix.value() > 0.0 => {
            let name = std::path::Path::new(&d.name).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if lp.sample_mix.value() < 1.0 {
                format!("{inst} + {name}")
            } else {
                name
            }
        }
        (Some(_), crate::samples::SlotStatus::Failed(_), _) => format!("{inst}, sample missing"),
        _ => inst.to_string(),
    }
}

/// Points a lane at a file (or clears it) and loads it in the background.
pub(super) fn set_lane_sample(params: &StampedeParams, sh: &Shared, lane: usize, path: Option<String>) {
    params.perc_samples.write().lanes[lane] = path.clone();
    if let Some(dir) = path.as_ref().and_then(|p| std::path::Path::new(p).parent()) {
        *LAST_DIR.lock() = Some(dir.to_path_buf());
    }
    sh.samples.load_async(lane, path);
}

/// Replaces every lane's sample (preset load).
pub(super) fn set_samples(params: &StampedeParams, sh: &Shared, slots: crate::samples::SampleSlots) {
    for (lane, path) in slots.lanes.iter().enumerate() {
        if sh.samples.info(lane).0 != *path {
            sh.samples.load_async(lane, path.clone());
        }
    }
    *params.perc_samples.write() = slots;
}

/// Opens the system file picker for a lane. Runs off the GUI thread where the OS allows it, so the
/// host keeps drawing (macOS needs dialogs on the main thread).
fn pick_sample(params: Arc<StampedeParams>, sh: Arc<Shared>, lane: usize) {
    use std::sync::atomic::Ordering::SeqCst;
    if PICKER_OPEN.swap(true, SeqCst) {
        return;
    }
    let start = sh
        .samples
        .info(lane)
        .0
        .and_then(|p| std::path::Path::new(&p).parent().map(|d| d.to_path_buf()))
        .or_else(|| LAST_DIR.lock().clone())
        .or_else(dirs::audio_dir)
        .or_else(dirs::home_dir);
    let run = move || {
        let mut d = rfd::FileDialog::new()
            .set_title(format!("Sample for percussion lane {}", lane + 1))
            .add_filter("Audio", &crate::samples::EXTENSIONS);
        if let Some(dir) = start {
            d = d.set_directory(dir);
        }
        if let Some(file) = d.pick_file() {
            set_lane_sample(&params, &sh, lane, Some(file.to_string_lossy().into_owned()));
        }
        PICKER_OPEN.store(false, SeqCst);
    };
    if cfg!(target_os = "macos") {
        run();
    } else {
        std::thread::spawn(run);
    }
}

/// Steps to the previous / next audio file in the current sample's folder.
fn step_sample(params: &StampedeParams, sh: &Shared, lane: usize, dir: i32) {
    let Some(cur) = sh.samples.info(lane).0 else {
        return;
    };
    let cur = std::path::PathBuf::from(cur);
    let list = crate::samples::siblings(&cur);
    if list.is_empty() {
        return;
    }
    let i = list.iter().position(|p| *p == cur).map_or(0, |i| (i as i32 + dir).rem_euclid(list.len() as i32) as usize);
    set_lane_sample(params, sh, lane, Some(list[i].to_string_lossy().into_owned()));
    sh.samples.audition[lane].fetch_add(1, Ordering::Relaxed);
}

fn sample_panel(ui: &mut Ui, s: &ParamSetter, st: &mut EditorState, li: usize) {
    use crate::samples::SlotStatus;
    let p = st.params.clone();
    let sh = st.shared.clone();
    let lp = &p.x.perc_lanes[li];
    let c = AMBER;
    let (path, status, data) = sh.samples.info(li);
    st.x.sample_rect = Some(Rect::from_min_size(ui.cursor().min, vec2(300.0, 200.0)));
    panel(ui, s, &format!("SAMPLE · LANE {}", li + 1), None, c, vec2(300.0, 200.0), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            if btn(ui, "Load...", false, c).on_hover_text("Pick a WAV, AIFF, FLAC, MP3 or Ogg file for this lane").clicked() {
                pick_sample(p.clone(), sh.clone(), li);
            }
            let has = path.is_some();
            if btn(ui, "<", false, c).on_hover_text("Previous file in the same folder").clicked() && has {
                step_sample(&p, &sh, li, -1);
            }
            if btn(ui, ">", false, c).on_hover_text("Next file in the same folder").clicked() && has {
                step_sample(&p, &sh, li, 1);
            }
            if btn(ui, "Play", false, c).on_hover_text("Hear this lane once").clicked() {
                sh.samples.audition[li].fetch_add(1, Ordering::Relaxed);
            }
            if btn(ui, "Clear", false, c).on_hover_text("Back to the synthesized instrument").clicked() && has {
                set_lane_sample(&p, &sh, li, None);
            }
        });
        let (text, color) = match (&path, &status, &data) {
            (None, _, _) => ("No sample: the lane plays its synthesized instrument".to_string(), DIM),
            (Some(_), SlotStatus::Loading, _) => ("Loading...".to_string(), DIM),
            (Some(pth), SlotStatus::Failed(e), _) => {
                let name = std::path::Path::new(pth).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                (format!("{name}: {e}"), Color32::from_rgb(235, 90, 80))
            }
            (Some(_), _, Some(d)) => (
                format!("{}  ·  {:.2} s  ·  {} kHz {}", d.name, d.seconds(), (d.sr / 100.0).round() / 10.0, if d.stereo() { "stereo" } else { "mono" }),
                TEXT,
            ),
            _ => (String::new(), DIM),
        };
        let resp = ui.add(egui::Label::new(egui::RichText::new(text).size(11.0).color(color)).truncate());
        if let Some(pth) = &path {
            resp.on_hover_text(pth);
        }

        // Waveform: click to hear it, drag to move the start point.
        let (rect, wresp) = ui.allocate_exact_size(vec2(ui.available_width(), 74.0), Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4, Color32::from_rgb(9, 9, 11));
        if let Some(d) = &data {
            let n = d.overview.len();
            let rev = lp.sample_reverse.value();
            let start = lp.sample_start.value();
            for (i, v) in d.overview.iter().enumerate() {
                let x0 = rect.left() + rect.width() * i as f32 / n as f32;
                let frac = i as f32 / n as f32;
                let played = if rev { frac <= 1.0 - start } else { frac >= start };
                let h = (v.min(1.0)).sqrt() * rect.height() * 0.46;
                let col = if played { c.gamma_multiply(0.85) } else { c.gamma_multiply(0.25) };
                painter.rect_filled(Rect::from_min_max(egui::pos2(x0, rect.center().y - h), egui::pos2(x0 + rect.width() / n as f32 + 0.5, rect.center().y + h)), 0, col);
            }
            let sx = rect.left() + rect.width() * if rev { 1.0 - start } else { start };
            painter.line_segment([egui::pos2(sx, rect.top()), egui::pos2(sx, rect.bottom())], egui::Stroke::new(1.5f32, TEXT));
            let pos = sh.perc_sample_pos[li].load(Ordering::Relaxed);
            if pos >= 0.0 {
                let px = rect.left() + rect.width() * pos;
                painter.line_segment([egui::pos2(px, rect.top()), egui::pos2(px, rect.bottom())], egui::Stroke::new(1.0f32, Color32::WHITE));
                ui.ctx().request_repaint();
            }
            if wresp.dragged() {
                if let Some(m) = wresp.interact_pointer_pos() {
                    let f = ((m.x - rect.left()) / rect.width()).clamp(0.0, 0.99);
                    let v = if rev { 1.0 - f } else { f };
                    s.set_parameter(&lp.sample_start, v.clamp(0.0, 0.99));
                }
            }
            if wresp.drag_started() {
                s.begin_set_parameter(&lp.sample_start);
            }
            if wresp.drag_stopped() {
                s.end_set_parameter(&lp.sample_start);
            }
            if wresp.clicked() {
                sh.samples.audition[li].fetch_add(1, Ordering::Relaxed);
            }
            wresp.on_hover_text("Click: play. Drag: set the start point.");
        } else {
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, "Drop a sample here, or click to load one", egui::FontId::proportional(11.0), DIM);
            if wresp.clicked() {
                pick_sample(p.clone(), sh.clone(), li);
            }
        }
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            mini(ui, s, &lp.sample_mix, "Mix", 96.0, c).on_hover_text("0% instrument only, 50% both layers, 100% sample only");
            mini(ui, s, &lp.sample_start, "Start", 96.0, c);
            pill(ui, s, &lp.sample_reverse, "REV", c);
        });
        small(ui, "Or drag files here or onto a lane, from FL's browser too.");
    });
}

// ---------------------------------------------------------------- drag and drop

/// Called before the page is drawn: dragging files over the window opens the PERC page.
pub(super) fn drag_switch(ctx: &egui::Context, st: &mut EditorState) {
    if ctx.input(|i| !i.raw.hovered_files.is_empty()) && (st.page != Page::Perc || st.browser_open) {
        st.page = Page::Perc;
        st.browser_open = false;
    }
    st.x.lane_rects = [None; PERC_LANES];
    st.x.sample_rect = None;
}

/// Audio files from a drop, with dropped folders expanded to the audio files inside them.
fn dropped_audio(paths: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for p in paths {
        if p.is_dir() {
            let mut inner: Vec<_> = std::fs::read_dir(p)
                .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|f| f.is_file() && crate::samples::is_audio(f)).collect())
                .unwrap_or_default();
            inner.sort_by_key(|f| f.file_name().map(|n| n.to_string_lossy().to_lowercase()));
            out.extend(inner);
        } else if crate::samples::is_audio(p) {
            out.push(p.clone());
        }
    }
    out
}

/// Which lane a drop at `pos` goes to: the lane row under it, or the selected lane for the panel.
fn drop_lane(st: &EditorState, pos: Option<Pos2>) -> Option<(usize, Rect)> {
    let pos = pos?;
    for (li, r) in st.x.lane_rects.iter().enumerate() {
        if let Some(r) = r {
            if r.expand2(vec2(0.0, 2.5)).contains(pos) {
                return Some((li, *r));
            }
        }
    }
    st.x.sample_rect.filter(|r| r.contains(pos)).map(|r| (st.x.perc_lane, r))
}

/// Called after the page is drawn: highlights the drop target and loads dropped files. Several
/// files (or a folder) fill the target lane and the ones after it.
pub(super) fn handle_drops(ctx: &egui::Context, s: &ParamSetter, st: &mut EditorState) {
    #[allow(unused_mut)]
    let (mut hovered, mut dropped, mut pos) = ctx.input(|i| {
        let h: Vec<_> = i.raw.hovered_files.iter().filter_map(|f| f.path.clone()).collect();
        let d: Vec<_> = i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect();
        (h, d, i.pointer.latest_pos())
    });
    // Dev builds: STAMPEDE_DRAG / STAMPEDE_DROP="x,y:file|file" fake a drag hovering at x,y / a
    // drop there on frame 10 (baseview has no drag and drop on Linux to test with).
    #[cfg(feature = "standalone")]
    {
        let parse = |v: String| -> Option<(Pos2, Vec<std::path::PathBuf>)> {
            let (xy, files) = v.split_once(':')?;
            let (x, y) = xy.split_once(',')?;
            Some((pos2(x.parse().ok()?, y.parse().ok()?), files.split('|').map(Into::into).collect()))
        };
        if let Some((p, f)) = std::env::var("STAMPEDE_DRAG").ok().and_then(parse) {
            hovered = f;
            pos = Some(p);
        }
        if ctx.cumulative_pass_nr() == 10 {
            if let Some((p, f)) = std::env::var("STAMPEDE_DROP").ok().and_then(parse) {
                dropped = f;
                pos = Some(p);
            }
        }
    }
    if !hovered.is_empty() {
        let n = dropped_audio(&hovered).len().max(1);
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("drop")));
        let screen = ctx.screen_rect();
        let (msg, col) = match drop_lane(st, pos) {
            Some((li, r)) => {
                let last = (li + n).min(PERC_LANES);
                for lr in st.x.lane_rects.iter().take(last).skip(li).flatten() {
                    painter.rect_filled(*lr, 4, AMBER.gamma_multiply(0.12));
                }
                painter.rect_stroke(r, 6, stroke(2.0, AMBER), StrokeKind::Outside);
                let m = if last - li > 1 { format!("Drop to load lanes {}-{}", li + 1, last) } else { format!("Drop to load lane {}", li + 1) };
                (m, AMBER)
            }
            None => ("Drop on a percussion lane or the SAMPLE panel".to_string(), DIM),
        };
        let at = pos.map_or(screen.center(), |p| p + vec2(14.0, 18.0));
        let galley = painter.layout_no_wrap(msg, egui::FontId::proportional(12.0), col);
        let bg = Rect::from_min_size(at, galley.size()).expand(5.0);
        painter.rect_filled(bg, 4, PANEL_HI);
        painter.galley(at, galley, col);
        ctx.request_repaint();
    }
    if dropped.is_empty() {
        return;
    }
    let files = dropped_audio(&dropped);
    let Some((li, _)) = drop_lane(st, pos) else {
        if !files.is_empty() {
            st.toast(ctx, "Drop samples on a percussion lane or the SAMPLE panel");
        }
        return;
    };
    if files.is_empty() {
        st.toast(ctx, "Not an audio file Stampede can load (WAV, AIFF, FLAC, MP3, Ogg)");
        return;
    }
    let p = st.params.clone();
    let sh = st.shared.clone();
    let mut lanes = 0;
    for (k, f) in files.iter().take(PERC_LANES - li).enumerate() {
        let lane = li + k;
        set_lane_sample(&p, &sh, lane, Some(f.to_string_lossy().into_owned()));
        let lp = &p.x.perc_lanes[lane];
        if !lp.on.value() {
            s.begin_set_parameter(&lp.on);
            s.set_parameter(&lp.on, true);
            s.end_set_parameter(&lp.on);
        }
        if lp.sample_mix.value() <= 0.0 {
            s.begin_set_parameter(&lp.sample_mix);
            s.set_parameter(&lp.sample_mix, 1.0);
            s.end_set_parameter(&lp.sample_mix);
        }
        lanes += 1;
    }
    st.x.perc_lane = li;
    let mut msg = if lanes == 1 {
        let name = files[0].file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        format!("{name} on lane {}", li + 1)
    } else {
        format!("{lanes} samples on lanes {}-{}", li + 1, li + lanes)
    };
    if files.len() > lanes {
        msg.push_str(&format!(" ({} more did not fit)", files.len() - lanes));
    }
    if !p.x.perc.on.value() {
        msg.push_str(". Percussion is switched off: turn it on to hear the pattern");
    }
    st.toast(ctx, msg);
    // Hear the first one once it has loaded (the load runs in the background).
    PENDING_AUDITION.store(li as i32, Ordering::Relaxed);
}

/// Lane to audition as soon as its dropped sample finishes loading (-1 = none).
static PENDING_AUDITION: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// Plays a freshly dropped sample once it is decoded. Called every frame.
pub(super) fn pending_audition(st: &EditorState) {
    let li = PENDING_AUDITION.load(Ordering::Relaxed);
    if li < 0 {
        return;
    }
    let li = li as usize;
    match st.shared.samples.info(li).1 {
        crate::samples::SlotStatus::Loading => {}
        crate::samples::SlotStatus::Ready => {
            st.shared.samples.audition[li].fetch_add(1, Ordering::Relaxed);
            PENDING_AUDITION.store(-1, Ordering::Relaxed);
        }
        _ => PENDING_AUDITION.store(-1, Ordering::Relaxed),
    }
}

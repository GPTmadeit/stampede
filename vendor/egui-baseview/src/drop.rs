//! Stampede patch: file drag and drop. baseview reports drops on Windows and macOS but
//! egui-baseview ignored them; baseview's drop positions are also not in view coordinates
//! (screen coordinates on Windows, window coordinates with a bottom-left origin on macOS), so
//! they are converted here to the same logical coordinates `CursorMoved` uses.

use std::path::PathBuf;

pub(crate) fn files(data: &baseview::DropData) -> impl Iterator<Item = PathBuf> + '_ {
    let list: &[PathBuf] = match data {
        baseview::DropData::Files(f) => f,
        baseview::DropData::None => &[],
    };
    list.iter().cloned()
}

#[allow(unused_variables)]
pub(crate) fn drag_position(window: &baseview::Window, p: baseview::Point, scale: f64) -> egui::Pos2 {
    #[cfg(target_os = "windows")]
    {
        use raw_window_handle::{HasRawWindowHandle, RawWindowHandle};
        if let RawWindowHandle::Win32(h) = window.raw_window_handle() {
            use winapi::shared::windef::{HWND, POINT};
            let scale = if scale > 0.0 { scale } else { 1.0 };
            let mut pt = POINT { x: (p.x * scale).round() as i32, y: (p.y * scale).round() as i32 };
            if unsafe { winapi::um::winuser::ScreenToClient(h.hwnd as HWND, &mut pt) } != 0 {
                return egui::pos2((pt.x as f64 / scale) as f32, (pt.y as f64 / scale) as f32);
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        use cocoa::base::{id, nil};
        use cocoa::foundation::NSPoint;
        use objc::{msg_send, sel, sel_impl};
        use raw_window_handle::{HasRawWindowHandle, RawWindowHandle};
        if let RawWindowHandle::AppKit(h) = window.raw_window_handle() {
            let view = h.ns_view as id;
            if view != nil {
                // The view is flipped, so this gives a top-left origin like mouse events.
                let v: NSPoint = unsafe { msg_send![view, convertPoint: NSPoint::new(p.x, p.y) fromView: nil] };
                return egui::pos2(v.x as f32, v.y as f32);
            }
        }
    }
    egui::pos2(p.x as f32, p.y as f32)
}

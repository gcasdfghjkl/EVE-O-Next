//! A drag owns one click-through preview. It is anchored to the destination
//! cell, not to the moving thumbnail, and never waits for the next HUD tick.
use super::{ensure_window_classes, text};
use crate::win32_util::to_wide;
use std::ptr;
use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, SetWindowPos, ShowWindow, HWND_TOPMOST, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

#[derive(Default)]
pub struct DropHint {
    hwnd: HWND,
    // The compositor retains the image while hidden. Repaint only on slot changes.
    last: Option<((i32, i32, i32, i32), usize, usize, String, bool)>,
}

impl DropHint {
    pub fn show(&mut self, rect: (i32, i32, i32, i32), slot: usize, total: usize, name: &str, en: bool) {
        let (x, y, w, h) = rect;
        unsafe {
            if self.hwnd == 0 {
                ensure_window_classes();
                self.hwnd = CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
                    to_wide("EveONextOverlayClass").as_ptr(), ptr::null(), WS_POPUP,
                    x, y, 1, 1, 0, 0, GetModuleHandleW(ptr::null()), ptr::null(),
                );
                if self.hwnd == 0 { return; }
            }
            if !self.last.as_ref().is_some_and(|(r, i, n, s, lang)| {
                (*r, *i, *n, s.as_str(), *lang) == (rect, slot, total, name, en)
            }) {
                // Submit pixels and position together to avoid flashing the old slot.
                let ok = text::drop_hint_surface(w, h, slot, total, name, en)
                    .is_some_and(|s| s.present_at(self.hwnd, &POINT { x, y }));
                if !ok { self.hide(); return; }
                self.last = Some((rect, slot, total, name.to_owned(), en));
            }
            // The dragged thumbnail can be raised on every move, even inside the same cell.
            SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
        }
    }

    pub fn hide(&self) {
        if self.hwnd != 0 { unsafe { ShowWindow(self.hwnd, SW_HIDE); } }
    }
}

impl Drop for DropHint {
    fn drop(&mut self) {
        if self.hwnd != 0 { unsafe { DestroyWindow(self.hwnd); } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, GetWindowRect, IsWindow, IsWindowVisible, GWL_EXSTYLE,
    };

    #[test]
    fn preview_moves_offscreen_without_recreating_or_capturing_input() {
        let mut hint = DropHint::default();
        hint.show((-30000, -30000, 192, 108), 2, 7, "编组", false);
        let hwnd = hint.hwnd;
        unsafe {
            assert_ne!(IsWindowVisible(hwnd), 0);
            let flags = WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TOOLWINDOW;
            assert_eq!(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & flags, flags);
            hint.hide();
            assert_eq!(IsWindowVisible(hwnd), 0);
            hint.show((-30000, -30000, 192, 108), 2, 7, "编组", false);
            assert_ne!(IsWindowVisible(hwnd), 0);
            hint.show((-29804, -30000, 64, 48), 3, 7, "Group", true);
            assert_eq!(hint.hwnd, hwnd);
            let mut r: RECT = std::mem::zeroed();
            assert_ne!(GetWindowRect(hwnd, &mut r), 0);
            assert_eq!((r.left, r.top, r.right-r.left, r.bottom-r.top), (-29804, -30000, 64, 48));
            drop(hint);
            assert_eq!(IsWindow(hwnd), 0);
        }
    }
}

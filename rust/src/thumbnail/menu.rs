//! Win32 still tracks the popup, submenus and commands. Only the rows are owner-drawn:
//! MIM_BACKGROUND alone leaves the foreground at the system's (often black) menu color.
use std::mem::{size_of, zeroed};
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_CHECKED, ODS_SELECTED, ODT_MENU};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use crate::win32_util::rgb;

#[derive(Clone, Copy)]
struct Palette {
    background: COLORREF,
    text: COLORREF,
    highlight: COLORREF,
    selected_text: COLORREF,
    divider: COLORREF,
}

impl Palette {
    fn theme(name: &str) -> Self {
        let (background, text, highlight, divider) = match name {
            "tactical" => (rgb(16, 28, 46), rgb(237, 246, 255), rgb(16, 83, 137), rgb(64, 86, 112)),
            "aurora" => (rgb(24, 20, 56), rgb(246, 242, 255), rgb(86, 59, 151), rgb(84, 74, 124)),
            "light" => (rgb(247, 249, 252), rgb(20, 33, 51), rgb(25, 80, 151), rgb(184, 197, 213)),
            _ => (rgb(12, 19, 23), rgb(239, 249, 247), rgb(0, 91, 83), rgb(57, 79, 83)),
        };
        Self { background, text, highlight, selected_text: rgb(255, 255, 255), divider }
    }

    fn colors(self, selected: bool) -> (COLORREF, COLORREF) {
        if selected { (self.highlight, self.selected_text) } else { (self.background, self.text) }
    }
}

struct Row {
    menu: HMENU,
    position: u32,
    kind: u32,
    submenu: bool,
    label: Vec<u16>,
    size: SIZE,
}

pub(super) struct PopupStyle {
    owner: HWND,
    palette: Palette,
    font: HFONT,
    brush: HBRUSH,
    dpi: i32,
    rows: Vec<Row>,
}

impl PopupStyle {
    fn px(&self, value: i32) -> i32 { (value * self.dpi + 48) / 96 }

    // Only inspect our freshly built native menu. Keep its strings, check state, IDs and
    // separator flags intact; itemData is a one-based index, not a pointer into a Vec.
    unsafe fn collect(&mut self, menu: HMENU, dc: HDC) -> bool {
        let count = GetMenuItemCount(menu);
        for position in 0..count {
            let position = position as u32;
            let mut info: MENUITEMINFOW = zeroed();
            info.cbSize = size_of::<MENUITEMINFOW>() as u32;
            info.fMask = MIIM_FTYPE | MIIM_SUBMENU | MIIM_STRING;
            if GetMenuItemInfoW(menu, position, 1, &mut info) == 0 { return false; }
            let mut label = vec![0; info.cch as usize + 1];
            let mut size: SIZE = zeroed();
            if info.fType & MFT_SEPARATOR == 0 {
                let len = GetMenuStringW(menu, position, label.as_mut_ptr(), label.len() as i32, MF_BYPOSITION);
                if len <= 0 || GetTextExtentPoint32W(dc, label.as_ptr(), len, &mut size) == 0 {
                    return false;
                }
                size.cx += self.px(44);
                size.cy = (size.cy + self.px(10)).max(self.px(30));
            } else {
                size.cy = self.px(9);
            }
            self.rows.push(Row { menu, position, kind: info.fType, submenu: info.hSubMenu != 0, label, size });
            if info.hSubMenu != 0 && !self.collect(info.hSubMenu, dc) { return false; }
        }
        count >= 0
    }

    /// The boxed state stays at a stable address until TrackPopupMenu returns. Do not
    /// customize the background if Windows must draw even one ordinary text row.
    pub(super) unsafe fn attach(owner: HWND, menu: HMENU, theme: &str, en: bool) -> Option<Box<Self>> {
        if owner == 0 { return None; }
        let mut hc: HIGHCONTRASTW = zeroed();
        hc.cbSize = size_of::<HIGHCONTRASTW>() as u32;
        if SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, (&mut hc as *mut HIGHCONTRASTW).cast(), 0) == 0
            || hc.dwFlags & HCF_HIGHCONTRASTON != 0 { return None; }
        let mut metrics: NONCLIENTMETRICSW = zeroed();
        metrics.cbSize = size_of::<NONCLIENTMETRICSW>() as u32;
        if SystemParametersInfoW(SPI_GETNONCLIENTMETRICS, metrics.cbSize, (&mut metrics as *mut NONCLIENTMETRICSW).cast(), 0) == 0 {
            return None;
        }
        let dc = GetDC(owner);
        if dc == 0 { return None; }
        let dpi = GetDeviceCaps(dc, LOGPIXELSY as i32).max(96);
        // Keep larger accessibility fonts and avoid tiny CJK bitmap strikes.
        let font = &mut metrics.lfMenuFont;
        font.lfHeight = -font.lfHeight.abs().max((15 * dpi + 48) / 96);
        font.lfQuality = CLEARTYPE_QUALITY;
        if !en {
            let face = crate::win32_util::to_wide("Microsoft YaHei UI");
            font.lfFaceName[..face.len()].copy_from_slice(&face);
        }
        let palette = Palette::theme(theme);
        let mut style = Box::new(Self {
            owner, palette, font: CreateFontIndirectW(font),
            brush: CreateSolidBrush(palette.background), dpi, rows: Vec::new(),
        });
        let prev = SelectObject(dc, style.font);
        let ok = prev != 0 && style.brush != 0 && style.collect(menu, dc);
        if prev != 0 { SelectObject(dc, prev); }
        ReleaseDC(owner, dc);
        if !ok || SetWindowSubclass(owner, Some(popup_proc), 1, &*style as *const Self as usize) == 0 {
            return None;
        }
        for (i, row) in style.rows.iter().enumerate() {
            let mut info: MENUITEMINFOW = zeroed();
            info.cbSize = size_of::<MENUITEMINFOW>() as u32;
            info.fMask = MIIM_FTYPE | MIIM_DATA;
            info.fType = row.kind | MFT_OWNERDRAW;
            info.dwItemData = i + 1;
            if SetMenuItemInfoW(row.menu, row.position, 1, &info) == 0 { return Some(style); }
        }
        let mut info: MENUINFO = zeroed();
        info.cbSize = size_of::<MENUINFO>() as u32;
        info.fMask = MIM_BACKGROUND | MIM_APPLYTOSUBMENUS;
        info.hbrBack = style.brush;
        SetMenuInfo(menu, &info);
        Some(style)
    }

    unsafe fn draw(&self, item: &DRAWITEMSTRUCT, row: &Row) {
        let dc = item.hDC;
        let saved = SaveDC(dc);
        if saved == 0 { return; }
        let (bg, fg) = self.palette.colors(item.itemState & ODS_SELECTED != 0);
        let mut rect = item.rcItem;
        let brush = GetStockObject(DC_BRUSH);
        SetDCBrushColor(dc, bg);
        FillRect(dc, &rect, brush);
        let y = (rect.top + rect.bottom) / 2;
        if row.kind & MFT_SEPARATOR != 0 {
            rect.left += self.px(10);
            rect.right -= self.px(10);
            rect.top = y;
            rect.bottom = y + 1;
            SetDCBrushColor(dc, self.palette.divider);
            FillRect(dc, &rect, brush);
        } else {
            // Win32 stamps its own black arrow *after* WM_DRAWITEM on idle rows.
            // Give it a light backing on dark themes, without drawing a second arrow.
            if row.submenu && item.itemState & ODS_SELECTED == 0 && bg & 0xff < 128 {
                let x = rect.right - self.px(9);
                let y = rect.top + self.px(12);
                let r = self.px(7);
                SelectObject(dc, GetStockObject(NULL_PEN));
                SelectObject(dc, brush);
                SetDCBrushColor(dc, self.palette.text);
                Ellipse(dc, x - r, y - r, x + r + 1, y + r + 1);
            }
            if item.itemState & ODS_CHECKED != 0 {
                let pen = CreatePen(PS_SOLID, self.px(2), fg);
                let prev = SelectObject(dc, pen);
                MoveToEx(dc, rect.left + self.px(8), y, std::ptr::null_mut());
                LineTo(dc, rect.left + self.px(12), y + self.px(4));
                LineTo(dc, rect.left + self.px(19), y - self.px(4));
                SelectObject(dc, prev);
                DeleteObject(pen);
            }
            SelectObject(dc, self.font);
            SetTextColor(dc, fg);
            SetBkMode(dc, TRANSPARENT as i32);
            rect.left += self.px(27);
            rect.right -= self.px(16); // Win32 paints the submenu arrow.
            DrawTextW(dc, row.label.as_ptr(), -1, &mut rect, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
        }
        RestoreDC(dc, saved);
    }
}

impl Drop for PopupStyle {
    fn drop(&mut self) {
        unsafe {
            RemoveWindowSubclass(self.owner, Some(popup_proc), 1);
            if self.font != 0 { DeleteObject(self.font); }
            if self.brush != 0 { DeleteObject(self.brush); }
        }
    }
}

unsafe extern "system" fn popup_proc(
    hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, data: usize,
) -> LRESULT {
    let style = &*(data as *const PopupStyle);
    if wp == 0 && lp != 0 && msg == WM_MEASUREITEM {
        let m = &mut *(lp as *mut MEASUREITEMSTRUCT);
        if m.CtlType == ODT_MENU {
            if let Some(row) = style.rows.get(m.itemData.wrapping_sub(1)) {
                m.itemWidth = row.size.cx as u32;
                m.itemHeight = row.size.cy as u32;
                return 1;
            }
        }
    } else if wp == 0 && lp != 0 && msg == WM_DRAWITEM {
        let d = &*(lp as *const DRAWITEMSTRUCT);
        if d.CtlType == ODT_MENU {
            if let Some(row) = style.rows.get(d.itemData.wrapping_sub(1)) {
                style.draw(d, row);
                return 1;
            }
        }
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: COLORREF) -> f64 {
        let channel = |v: u32| {
            let x = (v & 255) as f64 / 255.0;
            if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * channel(color) + 0.7152 * channel(color >> 8) + 0.0722 * channel(color >> 16)
    }

    #[test]
    fn all_menu_themes_have_high_text_contrast() {
        for theme in ["obsidian", "tactical", "aurora", "light", "unknown"] {
            for selected in [false, true] {
                let (bg, fg) = Palette::theme(theme).colors(selected);
                let (a, b) = (luminance(bg), luminance(fg));
                let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(ratio >= 7.0, "{theme} selected={selected}: {ratio}:1");
            }
        }
    }
}

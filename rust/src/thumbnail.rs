use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
    DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint, FillRect, FrameRect,
    GetDC, InvalidateRect, LineTo, MoveToEx, ReleaseDC, SelectObject, SetBkMode, SetTextColor,
    StretchBlt, UpdateWindow, ANTIALIASED_QUALITY, DEFAULT_CHARSET, DEFAULT_PITCH, DT_CALCRECT,
    DT_LEFT, DT_NOCLIP, DT_SINGLELINE, FF_DONTCARE, FW_BOLD, FW_NORMAL, HALFTONE,
    OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VK_CONTROL, VK_RBUTTON, VK_SHIFT,
};
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    GetClientRect, GetCursorPos, GetWindowLongW, GetWindowRect, LoadCursorW, PostMessageW,
    RegisterClassExW, SetForegroundWindow, SetLayeredWindowAttributes, SetMenuInfo, SetWindowLongW,
    SetWindowPos, ShowWindow, TrackPopupMenu, CS_HREDRAW, CS_VREDRAW, GWL_STYLE, HWND_NOTOPMOST,
    HWND_TOPMOST, IDC_ARROW, IDC_SIZEALL, LWA_ALPHA, LWA_COLORKEY, MENUINFO, MF_CHECKED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MIM_APPLYTOSUBMENUS, MIM_BACKGROUND, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE,
    SW_SHOWNOACTIVATE, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CAPTURECHANGED,
    WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NULL, WM_PAINT, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_SIZE, WNDCLASSEXW, WS_BORDER, WS_CAPTION, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, WS_THICKFRAME,
};

static CONTEXT_MENU_OPEN: AtomicBool = AtomicBool::new(false);

use crate::combat_log::CharacterCombatSummary;
use crate::config::{CombatConfig, ProfileConfig, RegionConfig};
use crate::win32_util::{color_to_colorref, rgb, to_wide};

// Custom messages posted from ThumbnailWindow / RegionWindow back to AppManager's message window
pub const WM_THUMB_ACTIVATE: u32 = WM_APP + 100;
pub const WM_THUMB_MINIMIZE: u32 = WM_APP + 101;
pub const WM_THUMB_RETURN_NON_EVE: u32 = WM_APP + 102;
pub const WM_THUMB_DRAG_START: u32 = WM_APP + 103;
pub const WM_THUMB_DRAG_MOVE: u32 = WM_APP + 104;
pub const WM_THUMB_DRAG_END: u32 = WM_APP + 105;
pub const WM_THUMB_TOGGLE_SELECT: u32 = WM_APP + 106;
pub const WM_THUMB_CONTEXT_CMD: u32 = WM_APP + 107;
pub const WM_THUMB_HOVER_ENTER: u32 = WM_APP + 108;
pub const WM_THUMB_HOVER_LEAVE: u32 = WM_APP + 109;
pub const WM_REGION_CHANGED: u32 = WM_APP + 110;

// Context menu command IDs
pub const CMD_MINIMIZE: u32 = 1001;
pub const CMD_MINIMIZE_ALL: u32 = 1002;
pub const CMD_SKIP_CYCLE: u32 = 1003;
pub const CMD_MOVE: u32 = 1004;
pub const CMD_RESIZE_INDIVIDUAL_UP: u32 = 1005;
pub const CMD_RESIZE_INDIVIDUAL_DOWN: u32 = 1006;
pub const CMD_RESIZE_ALL_UP: u32 = 1007;
pub const CMD_RESIZE_ALL_DOWN: u32 = 1008;
pub const CMD_TOGGLE_ASPECT: u32 = 1009;
pub const CMD_RESET_ASPECT: u32 = 1010;
pub const CMD_RESET_DEFAULT_SIZE: u32 = 1011;
pub const CMD_UNDOCK: u32 = 1012;
pub const CMD_UNDO: u32 = 1013;

const CHROMA_KEY: COLORREF = rgb(1, 0, 1);
const PW_RENDERFULLCONTENT: u32 = 2;

#[link(name = "user32")]
extern "system" {
    fn PrintWindow(hwnd: HWND, hdc_blt: windows_sys::Win32::Graphics::Gdi::HDC, n_flags: u32) -> i32;
}

#[derive(Clone)]
pub struct OverlayRenderData {
    pub title: String,
    pub show_title: bool,
    pub font_name: String,
    pub font_size: f64,
    pub font_bold: bool,
    pub title_color: COLORREF,
    pub outline_color: COLORREF,
    pub outline_width: i32,
    pub title_offset_x: i32,
    pub title_offset_y: i32,
    pub title_position: String,
    pub active: bool,
    pub highlight_active: bool,
    pub highlight_color: COLORREF,
    pub highlight_thickness: i32,
    pub skipped: bool,
    pub skip_style: String,
    pub skip_color: COLORREF,
    pub selected: bool,
    pub dock_hint: Option<String>,
    pub combat: CharacterCombatSummary,
    pub combat_cfg: CombatConfig,
}

impl Default for OverlayRenderData {
    fn default() -> Self {
        Self {
            title: String::new(),
            show_title: true,
            font_name: "Microsoft YaHei UI".into(),
            font_size: 13.0,
            font_bold: true,
            title_color: rgb(226, 241, 255),
            outline_color: rgb(5, 7, 11),
            outline_width: 2,
            title_offset_x: 8,
            title_offset_y: 6,
            title_position: "top-left".into(),
            active: false,
            highlight_active: true,
            highlight_color: rgb(56, 189, 248),
            highlight_thickness: 3,
            skipped: false,
            skip_style: "slash".into(),
            skip_color: rgb(255, 91, 91),
            selected: false,
            dock_hint: None,
            combat: CharacterCombatSummary::default(),
            combat_cfg: CombatConfig::default(),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct OverlayVisualStamp {
    title: String,
    show_title: bool,
    font_name: String,
    font_size_x10: i32,
    font_bold: bool,
    title_color: COLORREF,
    outline_color: COLORREF,
    outline_width: i32,
    title_offset_x: i32,
    title_offset_y: i32,
    title_position: String,
    active: bool,
    highlight_active: bool,
    highlight_color: COLORREF,
    highlight_thickness: i32,
    skipped: bool,
    skip_style: String,
    skip_color: COLORREF,
    selected: bool,
    dock_hint: Option<String>,
    combat_enabled: bool,
    solar_system: String,
    in_dps_int: i64,
    out_dps_int: i64,
    rep_int: i64,
    latest_event_line: String,
    show_in: bool,
    show_out: bool,
    show_rep: bool,
    show_sys: bool,
    show_events: bool,
    hud_pos: String,
    hud_font_size: u32,
    in_col: String,
    out_col: String,
    rep_col: String,
    sys_col: String,
    flashing: bool,
    flash_step: i32,
    flash_opacity_pct: u32,
    flash_target: String,
    flash_color: String,
}

impl OverlayRenderData {
    fn visual_stamp(&self) -> OverlayVisualStamp {
        let hud_on = self.combat_cfg.enabled || self.combat_cfg.simulating;
        let flash_on = self.combat.flashing && self.combat.flash_intensity > 0.04;
        OverlayVisualStamp {
            title: self.title.clone(),
            show_title: self.show_title,
            font_name: self.font_name.clone(),
            font_size_x10: (self.font_size * 10.0).round() as i32,
            font_bold: self.font_bold,
            title_color: self.title_color,
            outline_color: self.outline_color,
            outline_width: self.outline_width,
            title_offset_x: self.title_offset_x,
            title_offset_y: self.title_offset_y,
            title_position: self.title_position.clone(),
            active: self.active,
            highlight_active: self.highlight_active,
            highlight_color: self.highlight_color,
            highlight_thickness: self.highlight_thickness,
            skipped: self.skipped,
            skip_style: self.skip_style.clone(),
            skip_color: self.skip_color,
            selected: self.selected,
            dock_hint: self.dock_hint.clone(),
            combat_enabled: hud_on,
            solar_system: if hud_on && self.combat_cfg.show_solar_system {
                self.combat.solar_system.clone()
            } else {
                String::new()
            },
            in_dps_int: if hud_on && self.combat_cfg.show_incoming {
                self.combat.incoming_dps.round() as i64
            } else {
                0
            },
            out_dps_int: if hud_on && self.combat_cfg.show_outgoing {
                self.combat.outgoing_dps.round() as i64
            } else {
                0
            },
            rep_int: if hud_on && self.combat_cfg.show_repairs {
                (self.combat.incoming_rep + self.combat.outgoing_rep).round() as i64
            } else {
                0
            },
            latest_event_line: if hud_on && self.combat_cfg.show_damage_events {
                self.combat.latest_event_line.clone()
            } else {
                String::new()
            },
            show_in: self.combat_cfg.show_incoming,
            show_out: self.combat_cfg.show_outgoing,
            show_rep: self.combat_cfg.show_repairs,
            show_sys: self.combat_cfg.show_solar_system,
            show_events: self.combat_cfg.show_damage_events,
            hud_pos: self.combat_cfg.overlay_position.clone(),
            hud_font_size: self.combat_cfg.font_size,
            in_col: self.combat_cfg.incoming_color.clone(),
            out_col: self.combat_cfg.outgoing_color.clone(),
            rep_col: self.combat_cfg.repair_color.clone(),
            sys_col: self.combat_cfg.system_color.clone(),
            flashing: flash_on,
            flash_step: if flash_on {
                (self.combat.flash_intensity.clamp(0.0, 1.0) * 20.0).round() as i32
            } else {
                0
            },
            flash_opacity_pct: self.combat_cfg.flash_opacity_percent,
            flash_target: self.combat_cfg.flash_target.clone(),
            flash_color: self.combat_cfg.flash_color.clone(),
        }
    }
}

struct ThumbWindowState {
    source_hwnd: HWND,
    notify_hwnd: HWND,
    compatibility_mode: bool,
    lbutton_down: bool,
    rbutton_down: bool,
    interactive_move: bool,
    dragging: bool,
    drag_start_cursor: POINT,
    hover_tracked: bool,
    menu_order: Vec<String>,
    menu_language: String,
    menu_theme: String,
    maintain_aspect: bool,
    is_skipped: bool,
    is_docked: bool,
}

thread_local! {
    static CLASSES_REGISTERED: RefCell<bool> = const { RefCell::new(false) };
    static THUMB_STATES: RefCell<HashMap<HWND, ThumbWindowState>> = RefCell::new(HashMap::new());
    static OVERLAY_STATES: RefCell<HashMap<HWND, (OverlayRenderData, OverlayVisualStamp)>> = RefCell::new(HashMap::new());
    static REGION_STATES: RefCell<HashMap<HWND, (String, String, HWND)>> = RefCell::new(HashMap::new());
}

pub fn ensure_window_classes() {
    CLASSES_REGISTERED.with(|reg| {
        if *reg.borrow() {
            return;
        }
        unsafe {
            let hinst = GetModuleHandleW(ptr::null());

            let thumb_cls = to_wide("EveONextThumbnailClass");
            let wc_thumb = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(thumb_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: 0,
                hCursor: LoadCursorW(0, IDC_ARROW),
                hbrBackground: 0,
                lpszMenuName: ptr::null(),
                lpszClassName: thumb_cls.as_ptr(),
                hIconSm: 0,
            };
            RegisterClassExW(&wc_thumb);

            let ov_cls = to_wide("EveONextOverlayClass");
            let wc_ov = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(overlay_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: 0,
                hCursor: LoadCursorW(0, IDC_ARROW),
                hbrBackground: 0,
                lpszMenuName: ptr::null(),
                lpszClassName: ov_cls.as_ptr(),
                hIconSm: 0,
            };
            RegisterClassExW(&wc_ov);

            let reg_cls = to_wide("EveONextRegionClass");
            let wc_reg = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(region_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: 0,
                hCursor: LoadCursorW(0, IDC_SIZEALL),
                hbrBackground: 0,
                lpszMenuName: ptr::null(),
                lpszClassName: reg_cls.as_ptr(),
                hIconSm: 0,
            };
            RegisterClassExW(&wc_reg);
        }
        *reg.borrow_mut() = true;
    });
}

/// Native Win32 DWM live thumbnail window + paired layered GDI overlay window.
pub struct ThumbnailWindow {
    pub source_hwnd: HWND,
    pub thumb_hwnd: HWND,
    pub overlay_hwnd: HWND,
    pub dwm_handle: isize,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub zoomed: bool,
    pub visible: bool,
    pub compatibility_mode: bool,
    always_on_top: bool,
    show_frames: bool,
    maintain_aspect: bool,
    alpha: u8,
}

impl ThumbnailWindow {
    pub fn create(
        source_hwnd: HWND,
        notify_hwnd: HWND,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        always_on_top: bool,
        show_frames: bool,
        opacity: f64,
        compatibility_mode: bool,
    ) -> Result<Self, String> {
        ensure_window_classes();
        unsafe {
            let hinst = GetModuleHandleW(ptr::null());
            let cls = to_wide("EveONextThumbnailClass");
            let title = to_wide("EVE-O Next Thumbnail");
            let mut ex_style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
            if always_on_top {
                ex_style |= WS_EX_TOPMOST;
            }
            let mut style = WS_POPUP;
            if show_frames {
                style |= WS_BORDER;
            }

            let thumb_hwnd = CreateWindowExW(
                ex_style,
                cls.as_ptr(),
                title.as_ptr(),
                style,
                x,
                y,
                width.max(64),
                height.max(48),
                0,
                0,
                hinst,
                ptr::null(),
            );
            if thumb_hwnd == 0 {
                return Err("CreateWindowExW for thumbnail failed".into());
            }

            let alpha = (opacity.clamp(0.1, 1.0) * 255.0).round() as u8;
            SetLayeredWindowAttributes(thumb_hwnd, 0, alpha, LWA_ALPHA);

            let ov_cls = to_wide("EveONextOverlayClass");
            let mut ov_ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            if always_on_top {
                ov_ex |= WS_EX_TOPMOST;
            }
            let overlay_hwnd = CreateWindowExW(
                ov_ex,
                ov_cls.as_ptr(),
                ptr::null(),
                WS_POPUP,
                x,
                y,
                width.max(64),
                height.max(48),
                thumb_hwnd,
                0,
                hinst,
                ptr::null(),
            );
            if overlay_hwnd != 0 {
                SetLayeredWindowAttributes(overlay_hwnd, CHROMA_KEY, 255, LWA_COLORKEY);
            }

            THUMB_STATES.with(|m| {
                m.borrow_mut().insert(
                    thumb_hwnd,
                    ThumbWindowState {
                        source_hwnd,
                        notify_hwnd,
                        compatibility_mode,
                        lbutton_down: false,
                        rbutton_down: false,
                        interactive_move: false,
                        dragging: false,
                        drag_start_cursor: POINT { x: 0, y: 0 },
                        hover_tracked: false,
                        menu_order: Vec::new(),
                        menu_language: "zh-CN".into(),
                        menu_theme: "obsidian".into(),
                        maintain_aspect: false,
                        is_skipped: false,
                        is_docked: false,
                    },
                );
            });
            if overlay_hwnd != 0 {
                OVERLAY_STATES.with(|m| {
                    let def = OverlayRenderData::default();
                    let stamp = def.visual_stamp();
                    m.borrow_mut().insert(overlay_hwnd, (def, stamp));
                });
            }

            let mut dwm_handle: isize = 0;
            if !compatibility_mode {
                let hr = DwmRegisterThumbnail(thumb_hwnd, source_hwnd, &mut dwm_handle);
                if hr == 0 && dwm_handle != 0 {
                    update_dwm_props(dwm_handle, width, height, alpha, false);
                } else {
                    dwm_handle = 0;
                }
            }

            Ok(Self {
                source_hwnd,
                thumb_hwnd,
                overlay_hwnd,
                dwm_handle,
                x,
                y,
                width,
                height,
                zoomed: false,
                visible: false,
                compatibility_mode,
                always_on_top,
                show_frames,
                maintain_aspect: false,
                alpha,
            })
        }
    }

    pub fn set_show_frames(&mut self, show_frames: bool) {
        if self.show_frames == show_frames {
            return;
        }
        self.show_frames = show_frames;
        unsafe {
            let cur = GetWindowLongW(self.thumb_hwnd, GWL_STYLE) as u32;
            let next = if show_frames { cur | WS_BORDER } else { cur & !WS_BORDER };
            if next != cur {
                SetWindowLongW(self.thumb_hwnd, GWL_STYLE, next as i32);
                SetWindowPos(
                    self.thumb_hwnd,
                    0,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }

    pub fn set_bounds(&mut self, x: i32, y: i32, width: i32, height: i32, always_on_top: bool, opacity: f64) {
        let new_w = width.max(64);
        let new_h = height.max(48);
        let new_alpha = (opacity.clamp(0.1, 1.0) * 255.0).round() as u8;
        let geom_changed = self.x != x || self.y != y || self.width != new_w || self.height != new_h;
        let z_changed = self.always_on_top != always_on_top;
        let alpha_changed = self.alpha != new_alpha;

        if !geom_changed && !z_changed && !alpha_changed {
            return;
        }

        self.x = x;
        self.y = y;
        self.width = new_w;
        self.height = new_h;
        self.always_on_top = always_on_top;
        self.alpha = new_alpha;

        let z = if always_on_top { HWND_TOPMOST } else { HWND_NOTOPMOST };
        let menu_open = CONTEXT_MENU_OPEN.load(Ordering::Acquire);
        let swp_flags = if menu_open || !z_changed {
            SWP_NOACTIVATE | SWP_NOZORDER
        } else {
            SWP_NOACTIVATE
        };
        unsafe {
            if geom_changed || (z_changed && !menu_open) {
                SetWindowPos(self.thumb_hwnd, z, self.x, self.y, self.width, self.height, swp_flags);
                if self.overlay_hwnd != 0 {
                    SetWindowPos(self.overlay_hwnd, z, self.x, self.y, self.width, self.height, swp_flags);
                }
            }
            if alpha_changed {
                SetLayeredWindowAttributes(self.thumb_hwnd, 0, new_alpha, LWA_ALPHA);
            }
            if (geom_changed || alpha_changed) && self.dwm_handle != 0 && !self.compatibility_mode {
                update_dwm_props(self.dwm_handle, self.width, self.height, new_alpha, self.maintain_aspect);
            }
        }
    }

    pub fn set_maintain_aspect(&mut self, maintain: bool) {
        if self.maintain_aspect == maintain {
            return;
        }
        self.maintain_aspect = maintain;
        if self.dwm_handle != 0 && !self.compatibility_mode {
            unsafe {
                update_dwm_props(self.dwm_handle, self.width, self.height, self.alpha, self.maintain_aspect);
            }
        }
    }

    pub fn begin_interactive_move(&self) {
        unsafe {
            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            SetCapture(self.thumb_hwnd);
            THUMB_STATES.with(|m| {
                if let Some(st) = m.borrow_mut().get_mut(&self.thumb_hwnd) {
                    st.interactive_move = true;
                    st.dragging = true;
                    st.lbutton_down = false;
                    st.rbutton_down = false;
                    st.drag_start_cursor = pt;
                }
            });
        }
    }

    pub fn set_visible(&mut self, show: bool) {
        if self.visible == show {
            return;
        }
        self.visible = show;
        let cmd = if show { SW_SHOWNOACTIVATE } else { SW_HIDE };
        unsafe {
            ShowWindow(self.thumb_hwnd, cmd);
            if self.overlay_hwnd != 0 {
                ShowWindow(self.overlay_hwnd, cmd);
            }
        }
    }

    pub fn set_compatibility_mode(&mut self, compat: bool, opacity: f64) {
        if self.compatibility_mode == compat {
            return;
        }
        self.compatibility_mode = compat;
        THUMB_STATES.with(|m| {
            if let Some(st) = m.borrow_mut().get_mut(&self.thumb_hwnd) {
                st.compatibility_mode = compat;
            }
        });
        unsafe {
            if compat {
                if self.dwm_handle != 0 {
                    let _ = DwmUnregisterThumbnail(self.dwm_handle);
                    self.dwm_handle = 0;
                }
                InvalidateRect(self.thumb_hwnd, ptr::null(), 0);
            } else if self.dwm_handle == 0 {
                let mut h = 0isize;
                if DwmRegisterThumbnail(self.thumb_hwnd, self.source_hwnd, &mut h) == 0 && h != 0 {
                    self.dwm_handle = h;
                    let alpha = (opacity.clamp(0.1, 1.0) * 255.0).round() as u8;
                    update_dwm_props(h, self.width, self.height, alpha, self.maintain_aspect);
                }
            }
        }
    }

    pub fn refresh_compat_capture(&self) {
        if self.compatibility_mode && self.visible {
            unsafe {
                InvalidateRect(self.thumb_hwnd, ptr::null(), 0);
            }
        }
    }

    pub fn update_context_meta(
        &self,
        menu_order: &[String],
        language: &str,
        menu_theme: &str,
        maintain_aspect: bool,
        is_skipped: bool,
        is_docked: bool,
    ) {
        THUMB_STATES.with(|m| {
            if let Some(st) = m.borrow_mut().get_mut(&self.thumb_hwnd) {
                st.menu_order = menu_order.to_vec();
                st.menu_language = language.to_string();
                st.menu_theme = menu_theme.to_string();
                st.maintain_aspect = maintain_aspect;
                st.is_skipped = is_skipped;
                st.is_docked = is_docked;
            }
        });
    }

    pub fn update_overlay(&self, data: OverlayRenderData) {
        if self.overlay_hwnd == 0 {
            return;
        }
        let next_stamp = data.visual_stamp();
        let changed = OVERLAY_STATES.with(|m| {
            let mut map = m.borrow_mut();
            if let Some(existing) = map.get(&self.overlay_hwnd) {
                if existing.1 == next_stamp {
                    return false;
                }
            }
            map.insert(self.overlay_hwnd, (data, next_stamp));
            true
        });
        if changed {
            unsafe {
                InvalidateRect(self.overlay_hwnd, ptr::null(), 0);
                if self.visible {
                    // Paint active border / HUD synchronously (<0.2ms) so hotkey switches show zero visual lag
                    UpdateWindow(self.overlay_hwnd);
                }
            }
        }
    }

    pub fn query_source_aspect(&self) -> Option<f64> {
        unsafe {
            if self.dwm_handle != 0 {
                let mut sz = SIZE { cx: 0, cy: 0 };
                if DwmQueryThumbnailSourceSize(self.dwm_handle, &mut sz) == 0 && sz.cx > 0 && sz.cy > 0 {
                    return Some(sz.cx as f64 / sz.cy as f64);
                }
            }
            let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            if GetWindowRect(self.source_hwnd, &mut rc) != 0 {
                let w = rc.right - rc.left;
                let h = rc.bottom - rc.top;
                if w > 0 && h > 0 {
                    return Some(w as f64 / h as f64);
                }
            }
        }
        None
    }
}

impl Drop for ThumbnailWindow {
    fn drop(&mut self) {
        unsafe {
            if self.dwm_handle != 0 {
                let _ = DwmUnregisterThumbnail(self.dwm_handle);
                self.dwm_handle = 0;
            }
            if self.overlay_hwnd != 0 {
                OVERLAY_STATES.with(|m| { m.borrow_mut().remove(&self.overlay_hwnd); });
                DestroyWindow(self.overlay_hwnd);
                self.overlay_hwnd = 0;
            }
            if self.thumb_hwnd != 0 {
                THUMB_STATES.with(|m| { m.borrow_mut().remove(&self.thumb_hwnd); });
                DestroyWindow(self.thumb_hwnd);
                self.thumb_hwnd = 0;
            }
        }
    }
}

unsafe fn update_dwm_props(dwm_handle: isize, width: i32, height: i32, opacity: u8, maintain_aspect: bool) {
    let dst_w = width.max(1);
    let dst_h = height.max(1);
    let mut rc_dest = RECT { left: 0, top: 0, right: dst_w, bottom: dst_h };
    if maintain_aspect {
        let mut sz = SIZE { cx: 0, cy: 0 };
        if DwmQueryThumbnailSourceSize(dwm_handle, &mut sz) == 0 && sz.cx > 0 && sz.cy > 0 {
            let src_aspect = sz.cx as f64 / sz.cy as f64;
            let dst_aspect = dst_w as f64 / dst_h as f64;
            if (src_aspect - dst_aspect).abs() > 0.01 {
                if dst_aspect > src_aspect {
                    let fit_w = ((dst_h as f64) * src_aspect).round().max(1.0) as i32;
                    let pad_x = (dst_w - fit_w) / 2;
                    rc_dest = RECT { left: pad_x, top: 0, right: pad_x + fit_w, bottom: dst_h };
                } else {
                    let fit_h = ((dst_w as f64) / src_aspect).round().max(1.0) as i32;
                    let pad_y = (dst_h - fit_h) / 2;
                    rc_dest = RECT { left: 0, top: pad_y, right: dst_w, bottom: pad_y + fit_h };
                }
            }
        }
    }
    let props = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
        rcDestination: rc_dest,
        rcSource: RECT { left: 0, top: 0, right: 0, bottom: 0 },
        opacity,
        fVisible: 1,
        fSourceClientAreaOnly: 1,
    };
    let _ = DwmUpdateThumbnailProperties(dwm_handle, &props);
}

/// On-screen draggable/resizable yellow region editor window.
pub struct RegionEditorWindow {
    pub id: String,
    pub hwnd: HWND,
}

impl RegionEditorWindow {
    pub fn create(reg: &RegionConfig, notify_hwnd: HWND) -> Option<Self> {
        ensure_window_classes();
        unsafe {
            let hinst = GetModuleHandleW(ptr::null());
            let cls = to_wide("EveONextRegionClass");
            let title = to_wide(&format!("Region: {}", reg.name));
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                cls.as_ptr(),
                title.as_ptr(),
                WS_POPUP | WS_CAPTION | WS_THICKFRAME,
                reg.x,
                reg.y,
                reg.width.max(100),
                reg.height.max(70),
                0,
                0,
                hinst,
                ptr::null(),
            );
            if hwnd == 0 {
                return None;
            }
            SetLayeredWindowAttributes(hwnd, 0, 185, LWA_ALPHA);
            REGION_STATES.with(|m| {
                m.borrow_mut().insert(hwnd, (reg.id.clone(), reg.name.clone(), notify_hwnd));
            });
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Some(Self { id: reg.id.clone(), hwnd })
        }
    }

    pub fn current_rect(&self) -> (i32, i32, i32, i32) {
        unsafe {
            let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            GetWindowRect(self.hwnd, &mut rc);
            (rc.left, rc.top, (rc.right - rc.left).max(80), (rc.bottom - rc.top).max(60))
        }
    }
}

impl Drop for RegionEditorWindow {
    fn drop(&mut self) {
        if self.hwnd != 0 {
            REGION_STATES.with(|m| { m.borrow_mut().remove(&self.hwnd); });
            unsafe {
                DestroyWindow(self.hwnd);
            }
        }
    }
}

unsafe extern "system" fn thumb_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            GetClientRect(hwnd, &mut rc);

            let (compat, src_hwnd) = THUMB_STATES.with(|m| {
                m.borrow()
                    .get(&hwnd)
                    .map(|s| (s.compatibility_mode, s.source_hwnd))
                    .unwrap_or((false, 0))
            });

            if compat && src_hwnd != 0 {
                paint_compat_capture(hdc, src_hwnd, rc.right - rc.left, rc.bottom - rc.top);
            } else {
                let bg = CreateSolidBrush(rgb(10, 14, 22));
                FillRect(hdc, &rc, bg);
                DeleteObject(bg);
            }
            EndPaint(hwnd, &ps);
            return 0;
        }
        WM_LBUTTONDOWN => {
            let finish_move = THUMB_STATES.with(|m| {
                if let Some(st) = m.borrow_mut().get_mut(&hwnd) {
                    if st.interactive_move {
                        st.interactive_move = false;
                        st.dragging = false;
                        st.lbutton_down = false;
                        st.rbutton_down = false;
                        return Some((st.notify_hwnd, st.source_hwnd));
                    }
                    st.lbutton_down = true;
                }
                None
            });
            if let Some((notify, src)) = finish_move {
                ReleaseCapture();
                PostMessageW(notify, WM_THUMB_DRAG_END, src as WPARAM, 0);
            }
            return 0;
        }
        WM_LBUTTONUP => {
            let ctrl = (GetKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
            let shift = (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
            let info = THUMB_STATES.with(|m| {
                if let Some(st) = m.borrow_mut().get_mut(&hwnd) {
                    let was_down = st.lbutton_down;
                    st.lbutton_down = false;
                    if was_down && !st.interactive_move {
                        return Some((st.notify_hwnd, st.source_hwnd));
                    }
                }
                None
            });
            if let Some((notify, src)) = info {
                if ctrl && shift {
                    PostMessageW(notify, WM_THUMB_RETURN_NON_EVE, src as WPARAM, 0);
                } else if ctrl {
                    PostMessageW(notify, WM_THUMB_MINIMIZE, src as WPARAM, 0);
                } else {
                    PostMessageW(notify, WM_THUMB_ACTIVATE, src as WPARAM, 0);
                }
            }
            return 0;
        }
        WM_RBUTTONDOWN => {
            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            let finish_move = THUMB_STATES.with(|m| {
                if let Some(st) = m.borrow_mut().get_mut(&hwnd) {
                    if st.interactive_move {
                        st.interactive_move = false;
                        st.dragging = false;
                        st.lbutton_down = false;
                        st.rbutton_down = false;
                        return Some((st.notify_hwnd, st.source_hwnd));
                    }
                    st.rbutton_down = true;
                    st.dragging = false;
                    st.drag_start_cursor = pt;
                }
                None
            });
            if let Some((notify, src)) = finish_move {
                ReleaseCapture();
                PostMessageW(notify, WM_THUMB_DRAG_END, src as WPARAM, 0);
                return 0;
            }
            SetCapture(hwnd);
            return 0;
        }
        WM_CAPTURECHANGED => {
            let lost_drag = THUMB_STATES.with(|m| {
                if let Some(st) = m.borrow_mut().get_mut(&hwnd) {
                    let was_dragging = st.dragging || st.interactive_move;
                    st.lbutton_down = false;
                    st.rbutton_down = false;
                    st.interactive_move = false;
                    st.dragging = false;
                    if was_dragging {
                        return Some((st.notify_hwnd, st.source_hwnd));
                    }
                }
                None
            });
            if let Some((notify, src)) = lost_drag {
                PostMessageW(notify, WM_THUMB_DRAG_END, src as WPARAM, 0);
            }
            return 0;
        }
        WM_MOUSEMOVE => {
            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            let rbutton_physically_down = (GetKeyState(VK_RBUTTON as i32) as u16 & 0x8000) != 0;

            let mut start_drag: Option<(HWND, HWND)> = None;
            let mut move_drag: Option<(HWND, HWND, i32, i32)> = None;
            let mut end_stale_drag: Option<(HWND, HWND)> = None;
            let mut enter_hover: Option<(HWND, HWND)> = None;

            THUMB_STATES.with(|m| {
                if let Some(st) = m.borrow_mut().get_mut(&hwnd) {
                    if !st.hover_tracked {
                        st.hover_tracked = true;
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        TrackMouseEvent(&mut tme);
                        enter_hover = Some((st.notify_hwnd, st.source_hwnd));
                    }
                    if st.interactive_move {
                        move_drag = Some((st.notify_hwnd, st.source_hwnd, pt.x, pt.y));
                    } else if st.rbutton_down {
                        if !rbutton_physically_down {
                            let was_dragging = st.dragging;
                            st.rbutton_down = false;
                            st.dragging = false;
                            if was_dragging {
                                end_stale_drag = Some((st.notify_hwnd, st.source_hwnd));
                            }
                        } else {
                            let dx = pt.x - st.drag_start_cursor.x;
                            let dy = pt.y - st.drag_start_cursor.y;
                            if !st.dragging && (dx.abs() > 4 || dy.abs() > 4) {
                                st.dragging = true;
                                start_drag = Some((st.notify_hwnd, st.source_hwnd));
                            }
                            if st.dragging {
                                move_drag = Some((st.notify_hwnd, st.source_hwnd, pt.x, pt.y));
                            }
                        }
                    }
                }
            });

            if let Some((notify, src)) = enter_hover {
                PostMessageW(notify, WM_THUMB_HOVER_ENTER, src as WPARAM, 0);
            }
            if let Some((notify, src)) = end_stale_drag {
                ReleaseCapture();
                PostMessageW(notify, WM_THUMB_DRAG_END, src as WPARAM, 0);
            }
            if let Some((notify, src)) = start_drag {
                PostMessageW(notify, WM_THUMB_DRAG_START, src as WPARAM, 0);
            }
            if let Some((notify, src, cx, cy)) = move_drag {
                let packed = ((cy as u32 & 0xFFFF) << 16) | (cx as u32 & 0xFFFF);
                PostMessageW(notify, WM_THUMB_DRAG_MOVE, src as WPARAM, packed as LPARAM);
            }
            return 0;
        }
        WM_MOUSELEAVE => {
            let leave = THUMB_STATES.with(|m| {
                if let Some(st) = m.borrow_mut().get_mut(&hwnd) {
                    st.hover_tracked = false;
                    st.lbutton_down = false;
                    return Some((st.notify_hwnd, st.source_hwnd));
                }
                None
            });
            if let Some((notify, src)) = leave {
                PostMessageW(notify, WM_THUMB_HOVER_LEAVE, src as WPARAM, 0);
            }
            return 0;
        }
        WM_RBUTTONUP => {
            ReleaseCapture();
            let shift = (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
            let state = THUMB_STATES.with(|m| {
                if let Some(st) = m.borrow_mut().get_mut(&hwnd) {
                    let was_dragging = st.dragging || st.interactive_move;
                    let had_rbutton = st.rbutton_down;
                    st.rbutton_down = false;
                    st.interactive_move = false;
                    st.dragging = false;
                    if !was_dragging && !had_rbutton {
                        return None;
                    }
                    return Some((
                        was_dragging,
                        st.notify_hwnd,
                        st.source_hwnd,
                        st.menu_order.clone(),
                        st.menu_language.clone(),
                        st.menu_theme.clone(),
                        st.maintain_aspect,
                        st.is_skipped,
                        st.is_docked,
                    ));
                }
                None
            });
            if let Some((was_dragging, notify, src, menu_order, lang, menu_theme, maintain_aspect, is_skipped, is_docked)) = state {
                if was_dragging {
                    PostMessageW(notify, WM_THUMB_DRAG_END, src as WPARAM, 0);
                } else if shift {
                    PostMessageW(notify, WM_THUMB_TOGGLE_SELECT, src as WPARAM, 0);
                } else {
                    show_thumbnail_context_menu(
                        hwnd,
                        notify,
                        src,
                        &menu_order,
                        &lang,
                        &menu_theme,
                        maintain_aspect,
                        is_skipped,
                        is_docked,
                    );
                }
            }
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn show_thumbnail_context_menu(
    owner: HWND,
    notify: HWND,
    src_hwnd: HWND,
    order: &[String],
    language: &str,
    menu_theme: &str,
    maintain_aspect: bool,
    is_skipped: bool,
    is_docked: bool,
) {
    let menu = CreatePopupMenu();
    if menu == 0 {
        return;
    }
    let en = language == "en";

    let default_order = [
        "minimize", "minimizeAll", "---", "skipCycle", "---",
        "move", "resizeAll", "resizeMenu", "undock", "undo",
    ];
    let items: Vec<&str> = if order.is_empty() {
        default_order.to_vec()
    } else {
        order.iter().map(|s| s.as_str()).collect()
    };

    for item in items {
        match item {
            "---" => { AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null()); }
            "minimize" => {
                let s = to_wide(if en { "Minimize Client" } else { "最小化当前窗口" });
                AppendMenuW(menu, MF_STRING, CMD_MINIMIZE as usize, s.as_ptr());
            }
            "minimizeAll" => {
                let s = to_wide(if en { "Minimize All Clients" } else { "最小化全部客户端" });
                AppendMenuW(menu, MF_STRING, CMD_MINIMIZE_ALL as usize, s.as_ptr());
            }
            "skipCycle" => {
                let label = match (en, is_skipped) {
                    (true, true) => "Resume Cycling",
                    (true, false) => "Skip Cycling",
                    (false, true) => "恢复轮换",
                    (false, false) => "跳过轮换",
                };
                let s = to_wide(label);
                AppendMenuW(menu, MF_STRING, CMD_SKIP_CYCLE as usize, s.as_ptr());
            }
            "move" => {
                let s = to_wide(if en { "Move Thumbnail" } else { "移动缩略图" });
                AppendMenuW(menu, MF_STRING, CMD_MOVE as usize, s.as_ptr());
            }
            "resizeAll" => {
                let s1 = to_wide(if en { "Resize All (+10%)" } else { "统一放大 (+10%)" });
                AppendMenuW(menu, MF_STRING, CMD_RESIZE_ALL_UP as usize, s1.as_ptr());
                let s2 = to_wide(if en { "Resize All (-10%)" } else { "统一缩小 (-10%)" });
                AppendMenuW(menu, MF_STRING, CMD_RESIZE_ALL_DOWN as usize, s2.as_ptr());
            }
            "resizeMenu" => {
                let sub = CreatePopupMenu();
                if sub != 0 {
                    AppendMenuW(sub, MF_STRING, CMD_RESIZE_INDIVIDUAL_UP as usize, to_wide(if en { "Enlarge (+10%)" } else { "单独放大 (+10%)" }).as_ptr());
                    AppendMenuW(sub, MF_STRING, CMD_RESIZE_INDIVIDUAL_DOWN as usize, to_wide(if en { "Shrink (-10%)" } else { "单独缩小 (-10%)" }).as_ptr());
                    AppendMenuW(sub, MF_SEPARATOR, 0, ptr::null());
                    let aspect_flags = MF_STRING | if maintain_aspect { MF_CHECKED } else { MF_UNCHECKED };
                    AppendMenuW(sub, aspect_flags, CMD_TOGGLE_ASPECT as usize, to_wide(if en { "Maintain Aspect Ratio" } else { "保持纵横比" }).as_ptr());
                    AppendMenuW(sub, MF_STRING, CMD_RESET_ASPECT as usize, to_wide(if en { "Match Source Aspect" } else { "匹配游戏源比例" }).as_ptr());
                    AppendMenuW(sub, MF_STRING, CMD_RESET_DEFAULT_SIZE as usize, to_wide(if en { "Reset Default Size" } else { "恢复默认尺寸" }).as_ptr());
                    AppendMenuW(menu, MF_POPUP, sub as usize, to_wide(if en { "Resize Options" } else { "尺寸调整" }).as_ptr());
                }
            }
            "undock" if is_docked => {
                let s = to_wide(if en { "Undock from Region" } else { "从区域解除停靠" });
                AppendMenuW(menu, MF_STRING, CMD_UNDOCK as usize, s.as_ptr());
            }
            "undo" => {
                let s = to_wide(if en { "Undo Last Layout Change" } else { "撤销上次布局改动" });
                AppendMenuW(menu, MF_STRING, CMD_UNDO as usize, s.as_ptr());
            }
            _ => {}
        }
    }

    let bg_col = match menu_theme {
        "tactical" => rgb(16, 28, 46),
        "aurora" => rgb(24, 20, 56),
        "light" => rgb(241, 245, 249),
        _ => rgb(12, 19, 23), // obsidian
    };
    let menu_brush = CreateSolidBrush(bg_col);
    if menu_brush != 0 {
        let mi = MENUINFO {
            cbSize: std::mem::size_of::<MENUINFO>() as u32,
            fMask: MIM_BACKGROUND | MIM_APPLYTOSUBMENUS,
            dwStyle: 0,
            cyMax: 0,
            hbrBack: menu_brush,
            dwContextHelpID: 0,
            dwMenuData: 0,
        };
        let _ = SetMenuInfo(menu, &mi);
    }

    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);

    // Host the Win32 popup menu on a fresh temporary WS_EX_TOPMOST window (without WS_EX_NOACTIVATE)
    // brought to the absolute top of the HWND_TOPMOST band + foreground, so it ALWAYS renders above
    // all WS_EX_TOPMOST thumbnails and layered HUD overlays.
    CONTEXT_MENU_OPEN.store(true, Ordering::Release);
    let hinst = GetModuleHandleW(ptr::null());
    let static_cls = to_wide("STATIC");
    let menu_owner = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
        static_cls.as_ptr(),
        ptr::null(),
        WS_POPUP,
        pt.x,
        pt.y,
        1,
        1,
        0,
        0,
        hinst,
        ptr::null(),
    );
    if menu_owner != 0 && menu_theme != "light" {
        crate::win32_util::enable_dark_titlebar(menu_owner);
    }
    let effective_owner = if menu_owner != 0 { menu_owner } else { owner };
    SetWindowPos(
        effective_owner,
        HWND_TOPMOST,
        pt.x,
        pt.y,
        0,
        0,
        SWP_NOSIZE | SWP_SHOWWINDOW,
    );
    SetForegroundWindow(effective_owner);
    let cmd = TrackPopupMenu(
        menu,
        TPM_LEFTALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD,
        pt.x,
        pt.y,
        0,
        effective_owner,
        ptr::null(),
    );
    PostMessageW(effective_owner, WM_NULL, 0, 0);
    DestroyMenu(menu);
    if menu_brush != 0 {
        DeleteObject(menu_brush);
    }
    if menu_owner != 0 {
        DestroyWindow(menu_owner);
    }
    CONTEXT_MENU_OPEN.store(false, Ordering::Release);
    if cmd > 0 {
        PostMessageW(notify, WM_THUMB_CONTEXT_CMD, src_hwnd as WPARAM, cmd as LPARAM);
    }
}

unsafe fn paint_compat_capture(hdc: windows_sys::Win32::Graphics::Gdi::HDC, src_hwnd: HWND, dst_w: i32, dst_h: i32) {
    let mut src_rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    if GetWindowRect(src_hwnd, &mut src_rc) == 0 {
        return;
    }
    let sw = (src_rc.right - src_rc.left).max(1);
    let sh = (src_rc.bottom - src_rc.top).max(1);
    let screen_dc = GetDC(0);
    let mem_dc = CreateCompatibleDC(screen_dc);
    let bmp = CreateCompatibleBitmap(screen_dc, sw, sh);
    let old = SelectObject(mem_dc, bmp);

    let ok = PrintWindow(src_hwnd, mem_dc, PW_RENDERFULLCONTENT);
    if ok == 0 {
        let src_dc = GetDC(src_hwnd);
        if src_dc != 0 {
            BitBlt(mem_dc, 0, 0, sw, sh, src_dc, 0, 0, SRCCOPY);
            ReleaseDC(src_hwnd, src_dc);
        }
    }
    windows_sys::Win32::Graphics::Gdi::SetStretchBltMode(hdc, HALFTONE as i32);
    StretchBlt(hdc, 0, 0, dst_w.max(1), dst_h.max(1), mem_dc, 0, 0, sw, sh, SRCCOPY);

    SelectObject(mem_dc, old);
    DeleteObject(bmp);
    DeleteDC(mem_dc);
    ReleaseDC(0, screen_dc);
}

#[inline]
fn blend_colorref(base: COLORREF, over: COLORREF, t: f32) -> COLORREF {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    let r = (((base & 0xFF) as f32) * inv + ((over & 0xFF) as f32) * t).round() as u8;
    let g = ((((base >> 8) & 0xFF) as f32) * inv + (((over >> 8) & 0xFF) as f32) * t).round() as u8;
    let b = ((((base >> 16) & 0xFF) as f32) * inv + (((over >> 16) & 0xFF) as f32) * t).round() as u8;
    let mut c = rgb(r, g, b);
    if c == CHROMA_KEY {
        c = rgb(2, 0, 2);
    }
    c
}

/// Normalize any 9-point anchor name (including legacy cardinal names and center/middle variants)
/// into the canonical `CONTRACT.md` 9-point identifier.
pub fn normalize_anchor(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "top-left" | "north-west" | "northwest" => "top-left",
        "top-center" | "top" | "north" => "top-center",
        "top-right" | "north-east" | "northeast" => "top-right",
        "middle-left" | "center-left" | "left" | "west" => "middle-left",
        "center" | "middle" | "middle-center" | "center-center" => "center",
        "middle-right" | "center-right" | "right" | "east" => "middle-right",
        "bottom-left" | "south-west" | "southwest" => "bottom-left",
        "bottom-center" | "bottom" | "south" => "bottom-center",
        "bottom-right" | "south-east" | "southeast" => "bottom-right",
        _ => "top-left",
    }
}

unsafe extern "system" fn overlay_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_ERASEBKGND {
        return 1;
    }
    if msg == WM_PAINT {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let screen_hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        GetClientRect(hwnd, &mut rc);
        let w = (rc.right - rc.left).max(1);
        let h = (rc.bottom - rc.top).max(1);

        // Offscreen double-buffer eliminates GDI chroma-key erase flicker!
        let mem_dc = CreateCompatibleDC(screen_hdc);
        let mem_bmp = CreateCompatibleBitmap(screen_hdc, w, h);
        let (hdc, old_bmp) = if mem_dc != 0 && mem_bmp != 0 {
            (mem_dc, SelectObject(mem_dc, mem_bmp))
        } else {
            (screen_hdc, 0)
        };

        // Fill with transparent chroma key
        let key_br = CreateSolidBrush(CHROMA_KEY);
        let full_rc = RECT { left: 0, top: 0, right: w, bottom: h };
        FillRect(hdc, &full_rc, key_br);
        DeleteObject(key_br);

        let data = OVERLAY_STATES.with(|m| m.borrow().get(&hwnd).map(|x| x.0.clone()));
        if let Some(d) = data {
            SetBkMode(hdc, TRANSPARENT as i32);

            let op_scale = (d.combat_cfg.flash_opacity_percent.clamp(5, 100) as f32) / 100.0;
            let raw_int = d.combat.flash_intensity.clamp(0.0, 1.0);
            let flash_active = d.combat.flashing && raw_int > 0.04;
            let flash_weight = (raw_int * (0.35 + 0.65 * op_scale)).clamp(0.0, 1.0);

            // 1. Active highlight border
            if d.active && d.highlight_active && d.highlight_thickness > 0 {
                let br = CreateSolidBrush(d.highlight_color);
                for i in 0..d.highlight_thickness.clamp(1, 12) {
                    let r = RECT { left: i, top: i, right: w - i, bottom: h - i };
                    FrameRect(hdc, &r, br);
                }
                DeleteObject(br);
            }

            // 2. Damage flash border (drawn over/inside active border with live fade/blink & opacity scaling!)
            if flash_active {
                let raw_flash = color_to_colorref(&d.combat_cfg.flash_color, rgb(255, 91, 91));
                let target = d.combat_cfg.flash_target.as_str();
                if target == "thumbnail" || target == "both" {
                    let base_col = if d.active && d.highlight_active {
                        d.highlight_color
                    } else {
                        rgb(24, 10, 14)
                    };
                    let effective_col = blend_colorref(base_col, raw_flash, flash_weight);
                    let band = (2.0 + 4.0 * op_scale * raw_int).round().clamp(2.0, 6.0) as i32;
                    let br = CreateSolidBrush(effective_col);
                    for i in 0..band {
                        let r = RECT { left: i, top: i, right: w - i, bottom: h - i };
                        FrameRect(hdc, &r, br);
                    }
                    DeleteObject(br);
                }
            }

            // 3. Multi-select yellow outline
            if d.selected {
                let br = CreateSolidBrush(rgb(250, 204, 21));
                for i in 0..3 {
                    let r = RECT { left: i + 2, top: i + 2, right: w - i - 2, bottom: h - i - 2 };
                    FrameRect(hdc, &r, br);
                }
                DeleteObject(br);
            }

            // 4. Character title with crisp GDI outline & canonical 9-point positioning
            if d.show_title && !d.title.is_empty() {
                let weight = if d.font_bold { FW_BOLD } else { FW_NORMAL };
                let font_h = -(d.font_size.clamp(8.0, 36.0) * 1.33).round() as i32;
                let fname = to_wide(&d.font_name);
                let hfont = CreateFontW(
                    font_h, 0, 0, 0, weight as i32, 0, 0, 0, DEFAULT_CHARSET as u32,
                    OUT_DEFAULT_PRECIS as u32, 0, ANTIALIASED_QUALITY as u32,
                    (DEFAULT_PITCH | FF_DONTCARE) as u32, fname.as_ptr(),
                );
                let old_font = SelectObject(hdc, hfont);
                let title_col = if flash_active && (d.combat_cfg.flash_target == "title" || d.combat_cfg.flash_target == "both") {
                    let raw_flash = color_to_colorref(&d.combat_cfg.flash_color, d.title_color);
                    blend_colorref(d.title_color, raw_flash, flash_weight)
                } else {
                    d.title_color
                };
                let (tx, ty) = compute_9point_pos(hdc, &d.title, w, h, &d.title_position, d.title_offset_x, d.title_offset_y);
                draw_outlined_text(hdc, &d.title, tx, ty, title_col, d.outline_color, d.outline_width.clamp(0, 3));
                SelectObject(hdc, old_font);
                DeleteObject(hfont);
            }

            // 5. Skip cycling indicator (all 5 styles: slash, cross, badge, dim, none)
            if d.skipped && d.skip_style != "none" {
                match d.skip_style.as_str() {
                    "badge" => {
                        let bw = 36;
                        let bh = 16;
                        let bx = (w - bw - 6).max(4);
                        let by = 6;
                        let pill = RECT { left: bx, top: by, right: bx + bw, bottom: by + bh };
                        let br = CreateSolidBrush(d.skip_color);
                        FillRect(hdc, &pill, br);
                        DeleteObject(br);
                        let fname = to_wide("Segoe UI");
                        let bfont = CreateFontW(
                            -11, 0, 0, 0, FW_BOLD as i32, 0, 0, 0, DEFAULT_CHARSET as u32,
                            OUT_DEFAULT_PRECIS as u32, 0, ANTIALIASED_QUALITY as u32,
                            (DEFAULT_PITCH | FF_DONTCARE) as u32, fname.as_ptr(),
                        );
                        let old_f = SelectObject(hdc, bfont);
                        draw_outlined_text(hdc, "SKIP", bx + 5, by + 1, rgb(255, 255, 255), rgb(10, 12, 18), 1);
                        SelectObject(hdc, old_f);
                        DeleteObject(bfont);
                    }
                    "dim" => {
                        let dim_col = blend_colorref(rgb(18, 22, 30), d.skip_color, 0.65);
                        let br = CreateSolidBrush(dim_col);
                        let r1 = RECT { left: 3, top: 3, right: w - 3, bottom: h - 3 };
                        let r2 = RECT { left: 5, top: 5, right: w - 5, bottom: h - 5 };
                        FrameRect(hdc, &r1, br);
                        FrameRect(hdc, &r2, br);
                        DeleteObject(br);
                        let fname = to_wide("Segoe UI");
                        let bfont = CreateFontW(
                            -11, 0, 0, 0, FW_BOLD as i32, 0, 0, 0, DEFAULT_CHARSET as u32,
                            OUT_DEFAULT_PRECIS as u32, 0, ANTIALIASED_QUALITY as u32,
                            (DEFAULT_PITCH | FF_DONTCARE) as u32, fname.as_ptr(),
                        );
                        let old_f = SelectObject(hdc, bfont);
                        draw_outlined_text(hdc, "SKIP", (w - 38).max(6), 7, d.skip_color, rgb(5, 7, 11), 1);
                        SelectObject(hdc, old_f);
                        DeleteObject(bfont);
                    }
                    "cross" => {
                        let pen = CreatePen(PS_SOLID as i32, 2, d.skip_color);
                        let old_pen = SelectObject(hdc, pen);
                        let cx = (w - 16).max(12);
                        let cy = 14;
                        MoveToEx(hdc, cx - 6, cy - 6, ptr::null_mut());
                        LineTo(hdc, cx + 6, cy + 6);
                        MoveToEx(hdc, cx + 6, cy - 6, ptr::null_mut());
                        LineTo(hdc, cx - 6, cy + 6);
                        SelectObject(hdc, old_pen);
                        DeleteObject(pen);
                    }
                    _ => {
                        let pen = CreatePen(PS_SOLID as i32, 2, d.skip_color);
                        let old_pen = SelectObject(hdc, pen);
                        let cx = (w - 16).max(12);
                        let cy = 14;
                        let hollow = windows_sys::Win32::Graphics::Gdi::GetStockObject(
                            windows_sys::Win32::Graphics::Gdi::NULL_BRUSH as i32,
                        );
                        let old_br = SelectObject(hdc, hollow);
                        Ellipse(hdc, cx - 7, cy - 7, cx + 7, cy + 7);
                        MoveToEx(hdc, cx - 5, cy - 5, ptr::null_mut());
                        LineTo(hdc, cx + 5, cy + 5);
                        SelectObject(hdc, old_br);
                        SelectObject(hdc, old_pen);
                        DeleteObject(pen);
                    }
                }
            }

            // 6. Combat telemetry HUD overlay (Solar System, IN/OUT DPS, Repairs, Recent Damage Event)
            if d.combat_cfg.enabled || d.combat_cfg.simulating {
                let mut lines: Vec<(String, COLORREF)> = Vec::new();
                if d.combat_cfg.show_solar_system && !d.combat.solar_system.is_empty() {
                    lines.push((
                        format!("SYS {}", d.combat.solar_system),
                        color_to_colorref(&d.combat_cfg.system_color, rgb(192, 132, 252)),
                    ));
                }
                if d.combat_cfg.show_incoming && d.combat.incoming_dps > 0.0 {
                    lines.push((
                        format!("IN {:.0}/s", d.combat.incoming_dps),
                        color_to_colorref(&d.combat_cfg.incoming_color, rgb(255, 122, 112)),
                    ));
                }
                if d.combat_cfg.show_outgoing && d.combat.outgoing_dps > 0.0 {
                    lines.push((
                        format!("OUT {:.0}/s", d.combat.outgoing_dps),
                        color_to_colorref(&d.combat_cfg.outgoing_color, rgb(99, 230, 190)),
                    ));
                }
                if d.combat_cfg.show_repairs && (d.combat.incoming_rep > 0.0 || d.combat.outgoing_rep > 0.0) {
                    lines.push((
                        format!("REP +{:.0}/s", d.combat.incoming_rep + d.combat.outgoing_rep),
                        color_to_colorref(&d.combat_cfg.repair_color, rgb(99, 179, 255)),
                    ));
                }
                if d.combat_cfg.show_damage_events && !d.combat.latest_event_line.is_empty() {
                    let ev_col = if d.combat.latest_event_line.starts_with('-') {
                        color_to_colorref(&d.combat_cfg.incoming_color, rgb(255, 150, 138))
                    } else {
                        color_to_colorref(&d.combat_cfg.outgoing_color, rgb(134, 239, 206))
                    };
                    lines.push((d.combat.latest_event_line.clone(), ev_col));
                }
                if !lines.is_empty() {
                    let fh = -(d.combat_cfg.font_size.clamp(9, 24) as f64 * 1.25).round() as i32;
                    let fname = to_wide("Microsoft YaHei UI");
                    let hfont = CreateFontW(
                        fh, 0, 0, 0, FW_BOLD as i32, 0, 0, 0, DEFAULT_CHARSET as u32,
                        OUT_DEFAULT_PRECIS as u32, 0, ANTIALIASED_QUALITY as u32,
                        (DEFAULT_PITCH | FF_DONTCARE) as u32, fname.as_ptr(),
                    );
                    let old_font = SelectObject(hdc, hfont);
                    let line_h = (d.combat_cfg.font_size.clamp(9, 24) + 3) as i32;
                    let block_h = lines.len() as i32 * line_h;
                    let norm_pos = normalize_anchor(&d.combat_cfg.overlay_position);
                    let start_y = if norm_pos.starts_with("top") {
                        26
                    } else if norm_pos.starts_with("middle") || norm_pos == "center" {
                        ((h - block_h) / 2).max(16)
                    } else {
                        (h - 6 - block_h).max(24)
                    };
                    for (idx, (text, col)) in lines.iter().enumerate() {
                        let wide = to_wide(text);
                        let mut calc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                        DrawTextW(hdc, wide.as_ptr(), (wide.len() - 1) as i32, &mut calc, DT_CALCRECT | DT_SINGLELINE);
                        let tw = calc.right - calc.left;
                        let tx = if norm_pos.ends_with("right") {
                            (w - tw - 8).max(6)
                        } else if norm_pos.ends_with("center") || norm_pos == "center" {
                            ((w - tw) / 2).max(6)
                        } else {
                            8
                        };
                        draw_outlined_text(hdc, text, tx, start_y + idx as i32 * line_h, *col, rgb(4, 6, 10), 1);
                    }
                    SelectObject(hdc, old_font);
                    DeleteObject(hfont);
                }
            }

            // 7. Drag-docking hint ("Release to dock")
            if let Some(ref hint) = d.dock_hint {
                let banner = RECT { left: 4, top: h / 2 - 14, right: w - 4, bottom: h / 2 + 14 };
                let br = CreateSolidBrush(rgb(250, 204, 21));
                FillRect(hdc, &banner, br);
                DeleteObject(br);
                draw_outlined_text(hdc, hint, 10, h / 2 - 9, rgb(10, 14, 22), rgb(250, 204, 21), 0);
            }
        }

        if hdc == mem_dc {
            BitBlt(screen_hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
            SelectObject(mem_dc, old_bmp);
            DeleteObject(mem_bmp);
            DeleteDC(mem_dc);
        } else {
            if mem_bmp != 0 {
                DeleteObject(mem_bmp);
            }
            if mem_dc != 0 {
                DeleteDC(mem_dc);
            }
        }

        EndPaint(hwnd, &ps);
        return 0;
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn compute_9point_pos(
    hdc: windows_sys::Win32::Graphics::Gdi::HDC,
    text: &str,
    w: i32,
    h: i32,
    pos: &str,
    ox: i32,
    oy: i32,
) -> (i32, i32) {
    let wide = to_wide(text);
    let mut calc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    DrawTextW(hdc, wide.as_ptr(), (wide.len() - 1) as i32, &mut calc, DT_CALCRECT | DT_SINGLELINE);
    let tw = calc.right - calc.left;
    let th = calc.bottom - calc.top;
    match normalize_anchor(pos) {
        "top-center" => ((w - tw) / 2, oy),
        "top-right" => (w - tw - ox, oy),
        "middle-left" => (ox, (h - th) / 2),
        "center" => ((w - tw) / 2, (h - th) / 2),
        "middle-right" => (w - tw - ox, (h - th) / 2),
        "bottom-left" => (ox, h - th - oy),
        "bottom-center" => ((w - tw) / 2, h - th - oy),
        "bottom-right" => (w - tw - ox, h - th - oy),
        _ => (ox, oy), // top-left
    }
}

unsafe fn draw_outlined_text(
    hdc: windows_sys::Win32::Graphics::Gdi::HDC,
    text: &str,
    x: i32,
    y: i32,
    fg: COLORREF,
    outline: COLORREF,
    width: i32,
) {
    let wide = to_wide(text);
    let len = (wide.len() - 1) as i32;
    if width > 0 {
        SetTextColor(hdc, outline);
        for dx in -width..=width {
            for dy in -width..=width {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let mut r = RECT { left: x + dx, top: y + dy, right: x + dx + 800, bottom: y + dy + 60 };
                DrawTextW(hdc, wide.as_ptr(), len, &mut r, DT_LEFT | DT_SINGLELINE | DT_NOCLIP);
            }
        }
    }
    SetTextColor(hdc, fg);
    let mut r = RECT { left: x, top: y, right: x + 800, bottom: y + 60 };
    DrawTextW(hdc, wide.as_ptr(), len, &mut r, DT_LEFT | DT_SINGLELINE | DT_NOCLIP);
}

unsafe extern "system" fn region_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            GetClientRect(hwnd, &mut rc);
            let bg = CreateSolidBrush(rgb(45, 38, 12));
            FillRect(hdc, &rc, bg);
            DeleteObject(bg);
            let border = CreateSolidBrush(rgb(250, 204, 21));
            for i in 0..3 {
                let r = RECT { left: i, top: i, right: rc.right - i, bottom: rc.bottom - i };
                FrameRect(hdc, &r, border);
            }
            DeleteObject(border);
            let label = REGION_STATES.with(|m| m.borrow().get(&hwnd).map(|(_, n, _)| n.clone()).unwrap_or_default());
            SetBkMode(hdc, TRANSPARENT as i32);
            draw_outlined_text(hdc, &label, 10, 10, rgb(254, 240, 138), rgb(10, 10, 10), 1);
            EndPaint(hwnd, &ps);
            return 0;
        }
        WM_SIZE | windows_sys::Win32::UI::WindowsAndMessaging::WM_EXITSIZEMOVE => {
            let notify = REGION_STATES.with(|m| m.borrow().get(&hwnd).map(|(_, _, n)| *n));
            if let Some(n) = notify {
                if n != 0 {
                    PostMessageW(n, WM_REGION_CHANGED, hwnd as WPARAM, 0);
                }
            }
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Compute zoomed rectangle for 9-point hover zoom anchor.
pub fn compute_zoomed_rect(x: i32, y: i32, w: i32, h: i32, factor: f64, anchor: &str) -> (i32, i32, i32, i32) {
    let f = factor.clamp(1.1, 4.0);
    let zw = (w as f64 * f).round() as i32;
    let zh = (h as f64 * f).round() as i32;
    let dw = zw - w;
    let dh = zh - h;
    let norm = if anchor.trim().is_empty() {
        "center"
    } else {
        normalize_anchor(anchor)
    };
    let (nx, ny) = match norm {
        "top-left" => (x, y),
        "top-center" => (x - dw / 2, y),
        "top-right" => (x - dw, y),
        "middle-left" => (x, y - dh / 2),
        "middle-right" => (x - dw, y - dh / 2),
        "bottom-left" => (x, y - dh),
        "bottom-center" => (x - dw / 2, y - dh),
        "bottom-right" => (x - dw, y - dh),
        _ => (x - dw / 2, y - dh / 2), // center
    };
    (nx, ny, zw, zh)
}

/// Build `OverlayRenderData` from profile, combat config, and client state.
pub fn build_overlay_data(
    profile: &ProfileConfig,
    combat_cfg: &CombatConfig,
    title: &str,
    active: bool,
    skipped: bool,
    selected: bool,
    dock_hint: Option<String>,
    combat: CharacterCombatSummary,
) -> OverlayRenderData {
    let highlight_hex = profile
        .per_client_highlight_colors
        .get(title)
        .map(|s| s.as_str())
        .unwrap_or(profile.highlight_color.as_str());

    OverlayRenderData {
        title: title.to_string(),
        show_title: profile.show_titles,
        font_name: profile.title_font_name.clone(),
        font_size: profile.title_font_size,
        font_bold: profile.title_bold,
        title_color: color_to_colorref(&profile.title_color, rgb(226, 241, 255)),
        outline_color: color_to_colorref(&profile.title_outline_color, rgb(5, 7, 11)),
        outline_width: profile.title_outline_width.round() as i32,
        title_offset_x: profile.title_offset_x,
        title_offset_y: profile.title_offset_y,
        title_position: profile.title_position.clone(),
        active,
        highlight_active: profile.highlight_active,
        highlight_color: color_to_colorref(highlight_hex, rgb(56, 189, 248)),
        highlight_thickness: profile.highlight_thickness,
        skipped,
        skip_style: profile.skip_indicator_style.clone(),
        skip_color: color_to_colorref(&profile.skip_indicator_color, rgb(255, 91, 91)),
        selected,
        dock_hint,
        combat,
        combat_cfg: combat_cfg.clone(),
    }
}

/// Headless DWM synthetic thumbnail creation/update/dispose check (used by `--self-test`).
pub fn run_dwm_synthetic_self_test() -> Result<(bool, isize), String> {
    ensure_window_classes();
    unsafe {
        let hinst = GetModuleHandleW(ptr::null());
        let cls = to_wide("EveONextThumbnailClass");
        let src = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            cls.as_ptr(),
            to_wide("SyntheticSource").as_ptr(),
            WS_POPUP,
            -32000,
            -32000,
            320,
            180,
            0,
            0,
            hinst,
            ptr::null(),
        );
        if src == 0 {
            return Err("Failed to create synthetic source HWND".into());
        }
        let thumb = ThumbnailWindow::create(src, 0, -32000, -32000, 192, 108, false, false, 0.85, false)?;
        let dwm_ok = thumb.dwm_handle != 0;
        let dwm_h = thumb.dwm_handle;
        drop(thumb);
        DestroyWindow(src);
        Ok((dwm_ok, dwm_h))
    }
}

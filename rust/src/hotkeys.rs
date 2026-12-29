use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    MOD_SHIFT, MOD_WIN, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, PeekMessageW, PostMessageW, PostThreadMessageW,
    SetWindowsHookExW, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT,
    PM_NOREMOVE, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_MBUTTONDOWN,
    WM_MBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
};

use crate::config::ProfileConfig;
use crate::win32_util::EVEO_SYNTHETIC_EXTRA;

pub const WM_HOTKEY_ACTION: u32 = WM_APP + 42;
const WM_HOOK_SYNC: u32 = WM_APP + 99;

#[derive(Debug, Clone)]
pub enum HotkeyAction {
    CycleForward(String),  // group id
    CycleBackward(String), // group id
    CycleLogin,
}

#[derive(Debug, Clone)]
pub struct BoundHotkey {
    pub id: i32,
    pub mods: u32,
    pub vk: u32,
    pub action: HotkeyAction,
}

struct HookGlobals {
    bindings: Vec<BoundHotkey>,
    on_release: bool,
    notify_hwnd: HWND,
    /// `(vk, last_keydown_tick_ms, latched_mods_on_down)`
    pressed_vks: Vec<(u32, u64, u32)>,
}

static HOOK_STATE: Mutex<HookGlobals> = Mutex::new(HookGlobals {
    bindings: Vec::new(),
    on_release: false,
    notify_hwnd: 0,
    pressed_vks: Vec::new(),
});
#[allow(dead_code)]
static HOOK_HANDLE: AtomicIsize = AtomicIsize::new(0);
static HOOK_ACTIVE: AtomicBool = AtomicBool::new(false);
#[allow(dead_code)]
static MOUSE_HOOK_HANDLE: AtomicIsize = AtomicIsize::new(0);
static MOUSE_HOOK_ACTIVE: AtomicBool = AtomicBool::new(false);
static WANT_KB_HOOK: AtomicBool = AtomicBool::new(false);
static WANT_MOUSE_HOOK: AtomicBool = AtomicBool::new(false);
static HOOK_THREAD_ID: OnceLock<u32> = OnceLock::new();
static HOTKEYS_SUSPENDED: AtomicBool = AtomicBool::new(false);

fn ensure_hook_thread() -> u32 {
    *HOOK_THREAD_ID.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<u32>(1);
        let _ = std::thread::Builder::new()
            .name("eveo-hotkey-ll".into())
            .spawn(move || unsafe {
                let mut msg: MSG = std::mem::zeroed();
                // Ensure this thread owns a Win32 message queue before returning TID
                let _ = PeekMessageW(&mut msg, -1, 0, 0, PM_NOREMOVE);
                let tid = GetCurrentThreadId();
                let _ = tx.send(tid);

                let mut kb_hook: HHOOK = 0;
                let mut mouse_hook: HHOOK = 0;

                while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                    if msg.message == WM_HOOK_SYNC {
                        let want_kb = WANT_KB_HOOK.load(Ordering::Acquire);
                        let want_mouse = WANT_MOUSE_HOOK.load(Ordering::Acquire);
                        if want_kb && kb_hook == 0 {
                            kb_hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(low_level_kb_proc), 0, 0);
                            HOOK_ACTIVE.store(kb_hook != 0, Ordering::Release);
                        } else if !want_kb && kb_hook != 0 {
                            let _ = UnhookWindowsHookEx(kb_hook);
                            kb_hook = 0;
                            HOOK_ACTIVE.store(false, Ordering::Release);
                        }
                        if want_mouse && mouse_hook == 0 {
                            mouse_hook = SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), 0, 0);
                            MOUSE_HOOK_ACTIVE.store(mouse_hook != 0, Ordering::Release);
                        } else if !want_mouse && mouse_hook != 0 {
                            let _ = UnhookWindowsHookEx(mouse_hook);
                            mouse_hook = 0;
                            MOUSE_HOOK_ACTIVE.store(false, Ordering::Release);
                        }
                    }
                }

                if kb_hook != 0 {
                    let _ = UnhookWindowsHookEx(kb_hook);
                }
                if mouse_hook != 0 {
                    let _ = UnhookWindowsHookEx(mouse_hook);
                }
            });
        rx.recv().unwrap_or(0)
    })
}

fn sync_hook_thread(want_kb: bool, want_mouse: bool) {
    WANT_KB_HOOK.store(want_kb, Ordering::Release);
    WANT_MOUSE_HOOK.store(want_mouse, Ordering::Release);
    if want_kb || want_mouse || HOOK_THREAD_ID.get().is_some() {
        let tid = ensure_hook_thread();
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_HOOK_SYNC, 0, 0);
            }
        }
    }
}

const VK_MBUTTON_CODE: u32 = 0x04;
const VK_XBUTTON1_CODE: u32 = 0x05;
const VK_XBUTTON2_CODE: u32 = 0x06;

fn is_mouse_vk(vk: u32) -> bool {
    matches!(vk, VK_MBUTTON_CODE | VK_XBUTTON1_CODE | VK_XBUTTON2_CODE)
}

pub struct HotkeyManager {
    notify_hwnd: HWND,
    bindings: Vec<BoundHotkey>,
    using_win_hotkeys: bool,
}

impl HotkeyManager {
    pub fn new(notify_hwnd: HWND) -> Self {
        Self {
            notify_hwnd,
            bindings: Vec::new(),
            using_win_hotkeys: false,
        }
    }

    /// Rebuild and install either `RegisterHotKey` bindings or the global `WH_KEYBOARD_LL` hook.
    pub fn configure(&mut self, profile: &ProfileConfig) {
        self.clear();

        let mut next_id = 1i32;
        let mut list = Vec::new();
        for g in &profile.cycle_groups {
            for hk in &g.forward_hotkeys {
                if let Some((mods, vk)) = parse_hotkey_string(hk) {
                    list.push(BoundHotkey {
                        id: next_id,
                        mods,
                        vk,
                        action: HotkeyAction::CycleForward(g.id.clone()),
                    });
                    next_id += 1;
                }
            }
            for hk in &g.backward_hotkeys {
                if let Some((mods, vk)) = parse_hotkey_string(hk) {
                    list.push(BoundHotkey {
                        id: next_id,
                        mods,
                        vk,
                        action: HotkeyAction::CycleBackward(g.id.clone()),
                    });
                    next_id += 1;
                }
            }
        }
        if !profile.cycle_login_hotkey.trim().is_empty() {
            if let Some((mods, vk)) = parse_hotkey_string(&profile.cycle_login_hotkey) {
                list.push(BoundHotkey {
                    id: next_id,
                    mods,
                    vk,
                    action: HotkeyAction::CycleLogin,
                });
            }
        }

        self.bindings = list;
        self.using_win_hotkeys = profile.use_windows_hotkeys;

        if self.bindings.is_empty() || self.notify_hwnd == 0 {
            return;
        }

        if self.using_win_hotkeys {
            unsafe {
                for b in &self.bindings {
                    if !is_mouse_vk(b.vk) {
                        let _ = RegisterHotKey(self.notify_hwnd, b.id, b.mods | MOD_NOREPEAT, b.vk);
                    }
                }
            }
        }
        let has_mouse_bindings = self.bindings.iter().any(|b| is_mouse_vk(b.vk));
        let want_kb = !self.using_win_hotkeys;
        if want_kb || has_mouse_bindings {
            if let Ok(mut g) = HOOK_STATE.lock() {
                g.bindings = self.bindings.clone();
                g.on_release = profile.hotkeys_on_release;
                g.notify_hwnd = self.notify_hwnd;
                g.pressed_vks.clear();
            }
            sync_hook_thread(want_kb, has_mouse_bindings);
        }
    }

    pub fn clear(&mut self) {
        if self.using_win_hotkeys && self.notify_hwnd != 0 {
            unsafe {
                for b in &self.bindings {
                    if !is_mouse_vk(b.vk) {
                        let _ = UnregisterHotKey(self.notify_hwnd, b.id);
                    }
                }
            }
        }
        sync_hook_thread(false, false);
        if let Ok(mut g) = HOOK_STATE.lock() {
            g.bindings.clear();
            g.pressed_vks.clear();
        }
        self.bindings.clear();
    }

    pub fn lookup_action(&self, id: i32) -> Option<HotkeyAction> {
        if HOTKEYS_SUSPENDED.load(Ordering::Acquire) {
            return None;
        }
        self.bindings.iter().find(|b| b.id == id).map(|b| b.action.clone())
    }

    pub fn set_suspended(&self, suspended: bool) {
        HOTKEYS_SUSPENDED.store(suspended, Ordering::Release);
        if suspended {
            if let Ok(mut g) = HOOK_STATE.lock() {
                g.pressed_vks.clear();
            }
        }
    }
}

impl Drop for HotkeyManager {
    fn drop(&mut self) {
        self.clear();
    }
}

unsafe fn current_modifier_mask() -> u32 {
    let mut mods = 0u32;
    if (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0 {
        mods |= MOD_CONTROL;
    }
    if (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000) != 0 {
        mods |= MOD_ALT;
    }
    if (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0 {
        mods |= MOD_SHIFT;
    }
    if ((GetAsyncKeyState(VK_LWIN as i32) as u16 & 0x8000) != 0)
        || ((GetAsyncKeyState(VK_RWIN as i32) as u16 & 0x8000) != 0)
    {
        mods |= MOD_WIN;
    }
    mods
}

unsafe extern "system" fn low_level_kb_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && !HOTKEYS_SUSPENDED.load(Ordering::Relaxed) {
        let msg = wparam as u32;
        let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
        if is_down || is_up {
            let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
            if kb.dwExtraInfo == EVEO_SYNTHETIC_EXTRA {
                return CallNextHookEx(0, code, wparam, lparam);
            }
            let vk = kb.vkCode;
            let mods = current_modifier_mask();
            let now_ms = GetTickCount64();

            let mut matched_id: Option<(HWND, i32)> = None;
            if let Ok(mut g) = HOOK_STATE.try_lock() {
                // Prune any stale VKs whose physical async state is no longer held down
                // (recovers cleanly if WM_KEYUP was swallowed by UAC, Win+L lock screen, or an elevated window).
                g.pressed_vks.retain(|&(k, ts, _)| {
                    k == vk
                        || (now_ms.saturating_sub(ts) <= 1500
                            && (GetAsyncKeyState(k as i32) as u16 & 0x8000) != 0)
                });

                let mut latched_down_mods = mods;
                let is_repeat = if is_down {
                    if let Some(entry) = g.pressed_vks.iter_mut().find(|e| e.0 == vk) {
                        // Windows auto-repeat interval is <= 1000ms; if > 1500ms passed without any
                        // repeat event, a WM_KEYUP was missed so treat this as a brand-new keypress.
                        let stale = now_ms.saturating_sub(entry.1) > 1500;
                        entry.1 = now_ms;
                        if stale {
                            entry.2 = mods;
                            false
                        } else {
                            true
                        }
                    } else {
                        if g.pressed_vks.len() >= 32 {
                            g.pressed_vks.remove(0);
                        }
                        g.pressed_vks.push((vk, now_ms, mods));
                        false
                    }
                } else {
                    if let Some(pos) = g.pressed_vks.iter().position(|e| e.0 == vk) {
                        latched_down_mods = g.pressed_vks.remove(pos).2;
                    }
                    false
                };
                let trigger = if g.on_release { is_up } else { is_down && !is_repeat };
                if trigger {
                    for b in &g.bindings {
                        let mods_ok = b.mods == mods || (g.on_release && b.mods == latched_down_mods);
                        if b.vk == vk && mods_ok {
                            matched_id = Some((g.notify_hwnd, b.id));
                            break;
                        }
                    }
                }
            }
            if let Some((hwnd, id)) = matched_id {
                if hwnd != 0 {
                    PostMessageW(hwnd, WM_HOTKEY_ACTION, id as WPARAM, 0);
                }
            }
        }
    }
    CallNextHookEx(0, code, wparam, lparam)
}

unsafe extern "system" fn low_level_mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && !HOTKEYS_SUSPENDED.load(Ordering::Relaxed) {
        let msg = wparam as u32;
        let (vk, is_down, is_up) = match msg {
            WM_MBUTTONDOWN => (VK_MBUTTON_CODE, true, false),
            WM_MBUTTONUP => (VK_MBUTTON_CODE, false, true),
            WM_XBUTTONDOWN | WM_XBUTTONUP => {
                let ms = &*(lparam as *const MSLLHOOKSTRUCT);
                let xbtn = (ms.mouseData >> 16) & 0xFFFF;
                let code = if xbtn == 1 {
                    VK_XBUTTON1_CODE
                } else if xbtn == 2 {
                    VK_XBUTTON2_CODE
                } else {
                    0
                };
                (code, msg == WM_XBUTTONDOWN, msg == WM_XBUTTONUP)
            }
            _ => (0, false, false),
        };
        if vk != 0 {
            let mods = current_modifier_mask();
            let mut matched_id: Option<(HWND, i32)> = None;
            if let Ok(g) = HOOK_STATE.try_lock() {
                let trigger = if g.on_release { is_up } else { is_down };
                if trigger {
                    for b in &g.bindings {
                        if b.vk == vk && b.mods == mods {
                            matched_id = Some((g.notify_hwnd, b.id));
                            break;
                        }
                    }
                }
            }
            if let Some((hwnd, id)) = matched_id {
                if hwnd != 0 {
                    PostMessageW(hwnd, WM_HOTKEY_ACTION, id as WPARAM, 0);
                }
            }
        }
    }
    CallNextHookEx(0, code, wparam, lparam)
}

/// Parse legacy .NET Keys / standard hotkey strings like `"Oemtilde"`, `"Ctrl+Tab"`, `"Alt+F1"`, `"Shift+1"`, `"Ctrl++"`.
pub fn parse_hotkey_string(raw: &str) -> Option<(u32, u32)> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if s == "+" {
        return Some((0, 0xBB));
    }
    let (parse_body, trailing_plus) = if let Some(prefix) = s.strip_suffix("++") {
        (prefix, true)
    } else {
        (s, false)
    };
    let mut mods = 0u32;
    let mut key_part = if trailing_plus { "oemplus" } else { "" };
    for token in parse_body.split('+').map(|t| t.trim()) {
        if token.is_empty() {
            continue;
        }
        match token.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "alt" | "menu" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" | "meta" | "super" => mods |= MOD_WIN,
            _ => key_part = token,
        }
    }
    if key_part.is_empty() {
        return None;
    }
    let vk = key_name_to_vk(key_part)?;
    Some((mods, vk))
}

fn key_name_to_vk(name: &str) -> Option<u32> {
    let lower = name.to_ascii_lowercase();
    if lower.len() == 1 {
        let ch = lower.as_bytes()[0];
        if ch.is_ascii_alphabetic() {
            return Some(ch.to_ascii_uppercase() as u32);
        }
        if ch.is_ascii_digit() {
            return Some(ch as u32);
        }
    }
    if let Some(rest) = lower.strip_prefix('d') {
        if rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit() {
            return Some(rest.as_bytes()[0] as u32);
        }
    }
    if let Some(rest) = lower.strip_prefix('f') {
        if let Ok(n) = rest.parse::<u32>() {
            if (1..=24).contains(&n) {
                return Some(0x70 + (n - 1));
            }
        }
    }
    if let Some(rest) = lower.strip_prefix("numpad") {
        if let Ok(n) = rest.parse::<u32>() {
            if n <= 9 {
                return Some(0x60 + n);
            }
        }
    }
    match lower.as_str() {
        "oemtilde" | "oem3" | "`" | "~" | "backquote" => Some(0xC0),
        "oemminus" | "-" => Some(0xBD),
        "oemplus" | "=" => Some(0xBB),
        "oemopenbrackets" | "oem4" | "[" => Some(0xDB),
        "oemclosebrackets" | "oem6" | "]" => Some(0xDD),
        "oempipe" | "oem5" | "\\" => Some(0xDC),
        "oemsemicolon" | "oem1" | ";" => Some(0xBA),
        "oemquotes" | "oem7" | "'" => Some(0xDE),
        "oemcomma" | "," => Some(0xBC),
        "oemperiod" | "." => Some(0xBE),
        "oemquestion" | "oem2" | "/" => Some(0xBF),
        "tab" => Some(0x09),
        "space" | "spacebar" => Some(0x20),
        "enter" | "return" | "numpadenter" => Some(0x0D),
        "escape" | "esc" => Some(0x1B),
        "back" | "backspace" => Some(0x08),
        "capslock" | "capital" => Some(0x14),
        "insert" | "ins" => Some(0x2D),
        "delete" | "del" => Some(0x2E),
        "home" => Some(0x24),
        "end" => Some(0x23),
        "pageup" | "prior" => Some(0x21),
        "pagedown" | "next" => Some(0x22),
        "left" | "arrowleft" => Some(0x25),
        "up" | "arrowup" => Some(0x26),
        "right" | "arrowright" => Some(0x27),
        "down" | "arrowdown" => Some(0x28),
        "multiply" | "numpadmultiply" | "*" => Some(0x6A),
        "add" | "numpadadd" => Some(0x6B),
        "subtract" | "numpadsubtract" => Some(0x6D),
        "decimal" | "numpaddecimal" => Some(0x6E),
        "divide" | "numpaddivide" => Some(0x6F),
        "pause" | "break" => Some(0x13),
        "numlock" => Some(0x90),
        "scroll" | "scrolllock" => Some(0x91),
        "printscreen" | "snapshot" => Some(0x2C),
        "contextmenu" | "apps" => Some(0x5D),
        "mbutton" | "mouse3" => Some(VK_MBUTTON_CODE),
        "xbutton1" | "mouse4" => Some(VK_XBUTTON1_CODE),
        "xbutton2" | "mouse5" => Some(VK_XBUTTON2_CODE),
        _ => None,
    }
}

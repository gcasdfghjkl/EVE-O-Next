use std::collections::{BTreeMap, HashMap};
use std::ptr;

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClientRect, GetForegroundWindow, GetWindow, GetWindowLongW, GetWindowRect, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, GWL_EXSTYLE, GW_OWNER,
    MONITORINFOF_PRIMARY, WS_EX_TOOLWINDOW,
};

use crate::config::SizeI32;
use crate::win32_util::{base64_decode_url, from_wide, get_process_name_from_pid, OwnedHandle};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorInfo {
    pub id: usize,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub primary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningAppInfo {
    pub process_name: String,
    pub title: String,
    pub count: usize,
}

#[derive(Debug, Clone)]
pub struct DiscoveredClient {
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
    pub character_name: String,
    pub process_name: String,
    pub is_eve: bool,
    pub is_login: bool,
    pub account_id: Option<u64>,
    pub active: bool,
    pub minimized: bool,
    pub window_rect: (i32, i32, i32, i32),
    pub game_size: Option<SizeI32>,
}

impl DiscoveredClient {
    // DWM shows the client area, not the frame. Never use an iconic window's
    // placeholder bounds or carry a measurement over to a reused HWND.
    pub fn refresh_game_size(&mut self, previous: &[Self]) {
        if !self.is_eve || self.is_login { return; }
        let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        self.game_size = if !self.minimized && unsafe { GetClientRect(self.hwnd, &mut rc) } != 0
            && rc.right >= 64 && rc.bottom >= 48 {
            Some(SizeI32 { width: rc.right, height: rc.bottom })
        } else {
            previous.iter().find(|c| c.hwnd == self.hwnd && c.pid == self.pid && c.title == self.title)
                .and_then(|c| c.game_size)
        };
    }
}

#[derive(Debug, Default)]
pub struct DiscoveryCache {
    pid_names: HashMap<u32, String>,
    pid_accounts: HashMap<u32, Option<u64>>,
}

impl DiscoveryCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn scan(
        &mut self,
        preview_apps: &[String],
        own_pid: u32,
    ) -> (Vec<DiscoveredClient>, Vec<RunningAppInfo>, isize) {
        let fg_hwnd = unsafe { GetForegroundWindow() };

        struct RawWin {
            hwnd: HWND,
            pid: u32,
            title: String,
            minimized: bool,
            rect: RECT,
        }

        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            if GetWindow(hwnd, GW_OWNER) != 0 {
                return 1;
            }
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if (ex & WS_EX_TOOLWINDOW) != 0 {
                return 1;
            }
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return 1;
            }
            let mut buf = vec![0u16; (len + 1) as usize];
            let got = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if got <= 0 {
                return 1;
            }
            let title = String::from_utf16_lossy(&buf[..got as usize]);
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 {
                return 1;
            }
            let minimized = IsIconic(hwnd) != 0;
            let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            GetWindowRect(hwnd, &mut rect);
            if !minimized && (rect.right - rect.left <= 0 || rect.bottom - rect.top <= 0) {
                return 1;
            }
            let list = &mut *(lparam as *mut Vec<RawWin>);
            list.push(RawWin { hwnd, pid, title, minimized, rect });
            1
        }

        let mut raw_windows: Vec<RawWin> = Vec::with_capacity(64);
        unsafe {
            EnumWindows(Some(enum_proc), &mut raw_windows as *mut Vec<RawWin> as LPARAM);
        }

        let preview_lower: Vec<String> = preview_apps
            .iter()
            .map(|s| {
                let t = s.trim().to_ascii_lowercase();
                t.strip_suffix(".exe").unwrap_or(&t).to_string()
            })
            .filter(|s| !s.is_empty())
            .collect();

        let mut seen_pids = std::collections::HashSet::new();
        let mut clients = Vec::new();
        let mut app_groups: BTreeMap<String, (String, usize)> = BTreeMap::new();

        for w in raw_windows {
            if w.pid == own_pid {
                continue;
            }
            seen_pids.insert(w.pid);
            let proc_name = self
                .pid_names
                .entry(w.pid)
                .or_insert_with(|| get_process_name_from_pid(w.pid).unwrap_or_default())
                .clone();

            if proc_name.is_empty() {
                continue;
            }
            let proc_lower = proc_name.to_ascii_lowercase();

            // Track running apps (excluding system shells & exefile)
            if !matches!(
                proc_lower.as_str(),
                "exefile" | "applicationframehost" | "textinputhost" | "shellexperiencehost" | "searchhost" | "progman"
            ) {
                let entry = app_groups
                    .entry(proc_name.clone())
                    .or_insert_with(|| (w.title.clone(), 0));
                entry.1 += 1;
            }

            let is_eve_proc = proc_lower == "exefile";
            let is_preview_app = !is_eve_proc && preview_lower.iter().any(|p| p == &proc_lower);

            if is_eve_proc {
                let (is_login, char_name) = if let Some(rest) = w.title.strip_prefix("EVE - ") {
                    (false, rest.trim().to_string())
                } else if w.title.eq_ignore_ascii_case("EVE") {
                    (true, String::new())
                } else {
                    // Some localized/launcher EVE windows
                    continue;
                };

                let account_id = *self
                    .pid_accounts
                    .entry(w.pid)
                    .or_insert_with(|| read_eve_account_id(w.pid));

                clients.push(DiscoveredClient {
                    hwnd: w.hwnd,
                    pid: w.pid,
                    title: w.title,
                    character_name: char_name,
                    process_name: proc_name,
                    is_eve: true,
                    game_size: None,
                    is_login,
                    account_id,
                    active: w.hwnd == fg_hwnd,
                    minimized: w.minimized,
                    window_rect: (
                        w.rect.left,
                        w.rect.top,
                        w.rect.right - w.rect.left,
                        w.rect.bottom - w.rect.top,
                    ),
                });
            } else if is_preview_app {
                clients.push(DiscoveredClient {
                    hwnd: w.hwnd,
                    pid: w.pid,
                    title: w.title.clone(),
                    character_name: w.title,
                    process_name: proc_name,
                    is_eve: false,
                    game_size: None,
                    is_login: false,
                    account_id: None,
                    active: w.hwnd == fg_hwnd,
                    minimized: w.minimized,
                    window_rect: (
                        w.rect.left,
                        w.rect.top,
                        w.rect.right - w.rect.left,
                        w.rect.bottom - w.rect.top,
                    ),
                });
            }
        }

        // Evict stale PIDs from cache
        self.pid_names.retain(|pid, _| seen_pids.contains(pid));
        self.pid_accounts.retain(|pid, _| seen_pids.contains(pid));

        let running_apps = app_groups
            .into_iter()
            .map(|(process_name, (title, count))| RunningAppInfo {
                process_name,
                title,
                count,
            })
            .collect();

        (clients, running_apps, fg_hwnd)
    }
}

/// Enumerate all connected display monitors.
pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    unsafe extern "system" fn mon_proc(
        hmon: HMONITOR,
        _hdc: HDC,
        _lprect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let list = &mut *(lparam as *mut Vec<MonitorInfo>);
        let mut info: MONITORINFOEXW = std::mem::zeroed();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmon, &mut info.monitorInfo) != 0 {
            let r = info.monitorInfo.rcMonitor;
            let id = list.len();
            let name = from_wide(&info.szDevice);
            list.push(MonitorInfo {
                id,
                name,
                x: r.left,
                y: r.top,
                width: r.right - r.left,
                height: r.bottom - r.top,
                primary: (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0,
            });
        }
        1
    }

    let mut monitors = Vec::new();
    unsafe {
        EnumDisplayMonitors(0, ptr::null(), Some(mon_proc), &mut monitors as *mut Vec<MonitorInfo> as LPARAM);
    }
    monitors
}

#[repr(C)]
#[derive(Clone, Copy)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *mut u16,
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQueryInformationProcess(
        process_handle: windows_sys::Win32::Foundation::HANDLE,
        process_information_class: u32,
        process_information: *mut core::ffi::c_void,
        process_information_length: u32,
        return_length: *mut u32,
    ) -> i32;
}

/// Reads an EVE client's account ID via `NtQueryInformationProcess(ProcessCommandLineInformation = 60)`,
/// decodes the JWT payload inside `/ssoToken=...` for `sub: "USER:EVE:<id>"`, and immediately zeroes
/// all temporary buffers holding the command line and JWT bytes.
pub fn read_eve_account_id(pid: u32) -> Option<u64> {
    const PROCESS_COMMAND_LINE_INFORMATION: u32 = 60;
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h == 0 {
            return None;
        }
        let _guard = OwnedHandle(h);
        let mut needed: u32 = 0;
        let _ = NtQueryInformationProcess(
            h,
            PROCESS_COMMAND_LINE_INFORMATION,
            ptr::null_mut(),
            0,
            &mut needed,
        );
        if needed == 0 || needed > 65536 {
            return None;
        }
        let mut buf = vec![0u8; needed as usize];
        let status = NtQueryInformationProcess(
            h,
            PROCESS_COMMAND_LINE_INFORMATION,
            buf.as_mut_ptr() as *mut core::ffi::c_void,
            needed,
            &mut needed,
        );
        let account = if status == 0 && buf.len() >= std::mem::size_of::<UnicodeString>() {
            let us = ptr::read_unaligned(buf.as_ptr() as *const UnicodeString);
            if !us.buffer.is_null() && us.length > 0 {
                let u16_len = (us.length / 2) as usize;
                let slice = std::slice::from_raw_parts(us.buffer, u16_len);
                let mut cmd = String::from_utf16_lossy(slice);
                let id = extract_account_id_from_cmdline(&cmd);
                // Zero out command line string buffer immediately
                zero_bytes(cmd.as_bytes_mut());
                id
            } else {
                None
            }
        } else {
            None
        };
        // Zero out kernel query buffer immediately
        zero_bytes(&mut buf);
        account
    }
}

/// Extract numeric EVE account ID from `/ssoToken=<jwt>` or `--ssoToken <jwt>` (case-insensitive).
pub fn extract_account_id_from_cmdline(cmdline: &str) -> Option<u64> {
    let lower = cmdline.to_ascii_lowercase();
    let (idx, prefix_len) = if let Some(i) = lower.find("/ssotoken") {
        (i, 9)
    } else if let Some(i) = lower.find("--ssotoken") {
        (i, 10)
    } else {
        return None;
    };
    let rest = cmdline.get(idx + prefix_len..)?;
    let first = rest.as_bytes().first().copied()?;
    if first != b'=' && !first.is_ascii_whitespace() {
        return None;
    }
    let after = rest[1..].trim_start().trim_start_matches('"');
    let token_end = after
        .find(|c: char| c.is_whitespace() || c == '"')
        .unwrap_or(after.len());
    let token = &after[..token_end];
    let mut parts = token.split('.');
    let _header = parts.next()?;
    let payload_b64 = parts.next()?;
    let mut payload_bytes = base64_decode_url(payload_b64)?;
    let parsed: Option<u64> = serde_json::from_slice::<serde_json::Value>(&payload_bytes)
        .ok()
        .and_then(|v| {
            let sub = v.get("sub")?.as_str()?;
            // Format: "USER:EVE:12345678"
            sub.rsplit(':').next()?.parse::<u64>().ok()
        });
    zero_bytes(&mut payload_bytes);
    parsed
}

fn zero_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        unsafe {
            ptr::write_volatile(b, 0);
        }
    }
}

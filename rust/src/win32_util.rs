use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HWND, MAX_PATH};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Encode a Rust `&str` as a null-terminated UTF-16 `Vec<u16>`.
pub fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// Decode a null-terminated (or slice) UTF-16 buffer into a `String`.
pub fn from_wide(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// Enumerate on demand using the same GDI family names that CreateFontW accepts.
/// Each script can report the same face; omit vertical, symbol and bitmap variants.
pub fn installed_fonts() -> Vec<String> {
    use windows_sys::Win32::Graphics::Gdi::*;
    unsafe extern "system" fn collect(font: *const LOGFONTW, _: *const TEXTMETRICW,
                                     kind: u32, data: isize) -> i32 {
        let font = &*font;
        // OpenType/CFF (e.g. MiSans) can lack TRUETYPE_FONTTYPE. Reject bitmap
        // faces and legacy Windows plotter fonts rather than requiring TrueType.
        if kind & RASTER_FONTTYPE == 0 && font.lfCharSet != SYMBOL_CHARSET {
            let name = from_wide(&font.lfFaceName);
            let name = name.trim();
            if !name.is_empty() && !name.starts_with('@') && name.encode_utf16().count() < 32
                && !matches!(name, "Modern" | "Roman" | "Script" | "Segoe Fluent Icons"
                    | "Segoe MDL2 Assets" | "Segoe UI Emoji" | "Segoe UI Symbol") {
                (*(data as *mut Vec<String>)).push(name.to_owned());
            }
        }
        1
    }
    let mut names: Vec<String> = Vec::new();
    unsafe {
        let dc = CreateCompatibleDC(0);
        if dc == 0 { return names; }
        let mut query: LOGFONTW = std::mem::zeroed();
        query.lfCharSet = DEFAULT_CHARSET;
        // EnumFontFamiliesExW calls collect synchronously and never retains data.
        EnumFontFamiliesExW(dc, &query, Some(collect), &mut names as *mut _ as isize, 0);
        DeleteDC(dc);
    }
    names.sort_by_cached_key(|name| name.to_lowercase());
    names.dedup_by(|a, b| a.to_lowercase() == b.to_lowercase());
    names
}

#[test]
fn installed_fonts_are_unique_horizontal_gdi_faces() {
    let fonts = installed_fonts();
    assert!(fonts.iter().any(|s| s == "Segoe UI"));
    assert!(fonts.iter().all(|s| !s.starts_with('@') && (1..32).contains(&s.encode_utf16().count())));
    assert!(fonts.windows(2).all(|pair| pair[0].to_lowercase() < pair[1].to_lowercase()));
    assert!(!fonts.iter().any(|s| s == "Segoe MDL2 Assets"));
}

/// Decode a raw PWSTR pointer into a `String` safely.
pub unsafe fn from_pwstr(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while *ptr.add(len) != 0 && len < 65536 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
}

/// Enable dark title bar on Windows 10 1809+ / Windows 11.
#[allow(dead_code)]
pub fn enable_dark_titlebar(hwnd: HWND) {
    unsafe {
        let dark: i32 = 1;
        // DWMWA_USE_IMMERSIVE_DARK_MODE = 20 (Windows 10 2004+ / Win11)
        let hr = DwmSetWindowAttribute(
            hwnd,
            20,
            &dark as *const i32 as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
        if hr != 0 {
            // Fallback for older Windows 10 1809-1909 (attribute 19)
            let _ = DwmSetWindowAttribute(
                hwnd,
                19,
                &dark as *const i32 as *const core::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            );
        }
    }
}

/// Get current process (WorkingSetSize MB, PrivateUsage MB).
pub fn get_process_memory_mb() -> (f64, f64) {
    unsafe {
        let mut pmc: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let ok = K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX as *mut _,
            pmc.cb,
        );
        if ok != 0 {
            let ws = pmc.WorkingSetSize as f64 / (1024.0 * 1024.0);
            let priv_mem = pmc.PrivateUsage as f64 / (1024.0 * 1024.0);
            ((ws * 100.0).round() / 100.0, (priv_mem * 100.0).round() / 100.0)
        } else {
            (0.0, 0.0)
        }
    }
}

/// Get current process total CPU time (kernel + user) in milliseconds.
pub fn get_process_cpu_ms() -> f64 {
    unsafe {
        let mut creation = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let mut exit = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let mut kernel = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let mut user = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        if GetProcessTimes(GetCurrentProcess(), &mut creation, &mut exit, &mut kernel, &mut user) != 0 {
            let k = ((kernel.dwHighDateTime as u64) << 32) | (kernel.dwLowDateTime as u64);
            let u = ((user.dwHighDateTime as u64) << 32) | (user.dwLowDateTime as u64);
            // FILETIME is in 100-nanosecond intervals
            (k + u) as f64 / 10_000.0
        } else {
            0.0
        }
    }
}

/// Open a folder in Windows Explorer.
pub fn shell_open_folder(path: &Path) {
    let _ = std::fs::create_dir_all(path);
    let op = to_wide("open");
    let target = to_wide(&path.to_string_lossy());
    unsafe {
        ShellExecuteW(0, op.as_ptr(), target.as_ptr(), ptr::null(), ptr::null(), SW_SHOWNORMAL);
    }
}

/// Open an HTTPS URL in the user's default web browser.
pub fn shell_open_url(url: &str) {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") {
        return;
    }
    let op = to_wide("open");
    let target = to_wide(trimmed);
    unsafe {
        ShellExecuteW(0, op.as_ptr(), target.as_ptr(), ptr::null(), ptr::null(), SW_SHOWNORMAL);
    }
}

/// Atomically write a UTF-8 file using a temp sibling + `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`.
pub fn atomic_write_string(path: &Path, content: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let pid = std::process::id();
    let tmp_name = format!(
        "{}.{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
        pid
    );
    let tmp_path = path.with_file_name(tmp_name);
    std::fs::write(&tmp_path, content.as_bytes())?;
    let src = to_wide(&tmp_path.to_string_lossy());
    let dst = to_wide(&path.to_string_lossy());
    let ok = unsafe { MoveFileExW(src.as_ptr(), dst.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) };
    if ok == 0 {
        // Fallback to std::fs::rename
        let res = std::fs::rename(&tmp_path, path);
        if res.is_err() {
            let _ = std::fs::remove_file(&tmp_path);
        }
        return res;
    }
    Ok(())
}

/// Parse a color string (`#RRGGBB`, `#AARRGGBB`, `"R, G, B"`, or .NET named color) into `(r, g, b)`.
pub fn parse_rgb(input: &str) -> Option<(u8, u8, u8)> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() == 6 {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            return Some((r, g, b));
        } else if hex.len() == 8 {
            // #AARRGGBB
            let r = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let g = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let b = u8::from_str_radix(&hex[6..8], 16).ok()?;
            return Some((r, g, b));
        } else if hex.len() == 3 {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            return Some((r, g, b));
        }
    }
    if s.contains(',') {
        let parts: Vec<&str> = s.split(',').map(|p| p.trim()).collect();
        if parts.len() == 3 {
            let r = parts[0].parse::<u8>().ok()?;
            let g = parts[1].parse::<u8>().ok()?;
            let b = parts[2].parse::<u8>().ok()?;
            return Some((r, g, b));
        } else if parts.len() == 4 {
            let r = parts[1].parse::<u8>().ok()?;
            let g = parts[2].parse::<u8>().ok()?;
            let b = parts[3].parse::<u8>().ok()?;
            return Some((r, g, b));
        }
    }
    match s.to_ascii_lowercase().as_str() {
        "black" => Some((0, 0, 0)),
        "white" => Some((255, 255, 255)),
        "red" => Some((255, 0, 0)),
        "green" => Some((0, 128, 0)),
        "lime" => Some((0, 255, 0)),
        "blue" => Some((0, 0, 255)),
        "yellow" => Some((255, 255, 0)),
        "cyan" | "aqua" => Some((0, 255, 255)),
        "magenta" | "fuchsia" => Some((255, 0, 255)),
        "orange" => Some((255, 165, 0)),
        "darkorange" => Some((255, 140, 0)),
        "orangered" => Some((255, 69, 0)),
        "greenyellow" => Some((173, 255, 47)),
        "chartreuse" => Some((127, 255, 0)),
        "lawngreen" => Some((124, 252, 0)),
        "limegreen" => Some((50, 205, 50)),
        "springgreen" => Some((0, 255, 127)),
        "gold" => Some((255, 215, 0)),
        "deepskyblue" => Some((0, 191, 255)),
        "dodgerblue" => Some((30, 144, 255)),
        "skyblue" => Some((135, 206, 235)),
        "cornflowerblue" => Some((100, 149, 237)),
        "royalblue" => Some((65, 105, 225)),
        "steelblue" => Some((70, 130, 180)),
        "purple" => Some((128, 0, 128)),
        "violet" => Some((238, 130, 238)),
        "mediumpurple" => Some((147, 112, 219)),
        "blueviolet" => Some((138, 43, 226)),
        "orchid" => Some((218, 112, 214)),
        "pink" => Some((255, 192, 203)),
        "hotpink" => Some((255, 105, 180)),
        "deeppink" => Some((255, 20, 147)),
        "crimson" => Some((220, 20, 60)),
        "coral" => Some((255, 127, 80)),
        "tomato" => Some((255, 99, 71)),
        "salmon" => Some((250, 128, 114)),
        "gray" | "grey" => Some((128, 128, 128)),
        "darkgray" | "darkgrey" => Some((169, 169, 169)),
        "lightgray" | "lightgrey" => Some((211, 211, 211)),
        "silver" => Some((192, 192, 192)),
        "dimgray" | "dimgrey" => Some((105, 105, 105)),
        "teal" => Some((0, 128, 128)),
        "turquoise" => Some((64, 224, 208)),
        "navy" => Some((0, 0, 128)),
        "maroon" => Some((128, 0, 0)),
        "olive" => Some((128, 128, 0)),
        "brown" => Some((165, 42, 42)),
        "chocolate" => Some((210, 105, 30)),
        "indigo" => Some((75, 0, 130)),
        "khaki" => Some((240, 230, 140)),
        "lavender" => Some((230, 230, 250)),
        "plum" => Some((221, 160, 221)),
        "tan" => Some((210, 180, 140)),
        "wheat" => Some((245, 222, 179)),
        _ => None,
    }
}

/// Normalize any color string into `#RRGGBB` uppercase hex.
pub fn normalize_hex_color(input: &str, fallback: &str) -> String {
    if let Some((r, g, b)) = parse_rgb(input) {
        format!("#{:02X}{:02X}{:02X}", r, g, b)
    } else {
        fallback.to_string()
    }
}

/// Convert color string into Win32 GDI `COLORREF` (`0x00BBGGRR`).
pub fn color_to_colorref(input: &str, fallback: u32) -> u32 {
    if let Some((r, g, b)) = parse_rgb(input) {
        (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
    } else {
        fallback
    }
}

/// Convert `(r, g, b)` to Win32 `COLORREF`.
#[inline]
pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

/// Zero-dependency standard Base64 encoder.
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((input.len() + 2) / 3 * 4);
    let mut i = 0;
    while i + 3 <= input.len() {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8) | (input[i + 2] as u32);
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push(TABLE[(n & 63) as usize] as char);
        i += 3;
    }
    let rem = input.len() - i;
    if rem == 1 {
        let n = (input[i] as u32) << 16;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push('=');
        out.push('=');
    } else if rem == 2 {
        let n = ((input[i] as u32) << 16) | ((input[i + 1] as u32) << 8);
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push('=');
    }
    out
}

/// Zero-dependency Base64URL / Base64 decoder (used for JWT payloads).
pub fn base64_decode_url(input: &str) -> Option<Vec<u8>> {
    let mut buf = Vec::with_capacity(input.len() * 3 / 4 + 4);
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\r' | b'\n' | b' ' => continue,
            _ => return None,
        };
        acc = (acc << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            buf.push(((acc >> bits) & 0xFF) as u8);
        }
    }
    Some(buf)
}

/// Safe RAII wrapper for Win32 `HANDLE`.
pub struct OwnedHandle(pub windows_sys::Win32::Foundation::HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if self.0 != 0 && self.0 != -1isize {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

/// Get the current executable's parent directory.
pub fn exe_dir() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")))
}

/// Get Windows `Documents` directory using `USERPROFILE` or `SHGetKnownFolderPath`.
pub fn documents_dir() -> std::path::PathBuf {
    // Check USERPROFILE\Documents first (handles sandboxed or redirected profiles cleanly)
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let p = std::path::PathBuf::from(&profile).join("Documents");
        if p.exists() {
            return p;
        }
    }
    // Fallback to C:\Users\<USERNAME>\Documents
    if let Ok(user) = std::env::var("USERNAME") {
        let p = std::path::PathBuf::from(format!("C:\\Users\\{}\\Documents", user));
        if p.exists() {
            return p;
        }
    }
    exe_dir()
}

/// Detect standard EVE Online logs folder (`Documents\EVE\logs`).
pub fn detect_eve_logs_dir() -> String {
    let mut candidates = Vec::new();
    candidates.push(documents_dir().join("EVE").join("logs"));
    if let Ok(user) = std::env::var("USERNAME") {
        candidates.push(std::path::PathBuf::from(format!("C:\\Users\\{}\\Documents\\EVE\\logs", user)));
    }
    for c in &candidates {
        if c.exists() {
            return c.to_string_lossy().to_string();
        }
    }
    candidates
        .into_iter()
        .next()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Get full normalized executable path for a process ID using `QueryFullProcessImageNameW`.
pub fn get_full_process_path_from_pid(pid: u32) -> Option<String> {
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h == 0 {
            return None;
        }
        let _guard = OwnedHandle(h);
        let mut buf = [0u16; MAX_PATH as usize * 4];
        let mut len = buf.len() as u32;
        if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0 && len > 0 {
            return Some(String::from_utf16_lossy(&buf[..len as usize]));
        }
    }
    None
}

/// Get executable stem name for a process ID using `QueryFullProcessImageNameW`.
pub fn get_process_name_from_pid(pid: u32) -> Option<String> {
    let full = get_full_process_path_from_pid(pid)?;
    let stem = Path::new(&full)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&full)
        .to_string();
    Some(stem)
}

/// Load the embedded PE resource icon (ID 1 from `build.rs` COFF `.rsrc`) at the requested size,
/// falling back to the standard application icon only if resource loading fails.
pub fn load_app_icon(cx: i32, cy: i32) -> windows_sys::Win32::UI::WindowsAndMessaging::HICON {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        LoadIconW, LoadImageW, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, LR_SHARED,
    };
    unsafe {
        let hinst = GetModuleHandleW(ptr::null());
        let icon = LoadImageW(
            hinst,
            1usize as *const u16,
            IMAGE_ICON,
            cx.max(16),
            cy.max(16),
            LR_DEFAULTCOLOR | LR_SHARED,
        );
        if icon != 0 {
            icon
        } else {
            LoadIconW(0, IDI_APPLICATION)
        }
    }
}

/// Configure a modern Windows 11 frameless borderless window:
/// dark mode, rounded corners (`DWMWCP_ROUND`), crisp dark steel border, and subtle DWM drop shadow.
pub fn configure_frameless_window_dwm(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmSetWindowAttribute};
    use windows_sys::Win32::UI::Controls::MARGINS;
    unsafe {
        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            20, // DWMWA_USE_IMMERSIVE_DARK_MODE
            &dark as *const i32 as *const std::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let corner_pref: u32 = 2; // DWMWCP_ROUND
        let _ = DwmSetWindowAttribute(
            hwnd,
            33, // DWMWA_WINDOW_CORNER_PREFERENCE
            &corner_pref as *const u32 as *const std::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
        let border_color: u32 = 0x0046_2E1F; // COLORREF BGR for #1F2E46
        let _ = DwmSetWindowAttribute(
            hwnd,
            34, // DWMWA_BORDER_COLOR
            &border_color as *const u32 as *const std::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
        let margins = MARGINS {
            cxLeftWidth: 1,
            cxRightWidth: 1,
            cyTopHeight: 1,
            cyBottomHeight: 1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
}

#[link(name = "user32")]
extern "system" {
    fn AttachThreadInput(id_attach: u32, id_attach_to: u32, f_attach: i32) -> i32;
}

/// Marker `dwExtraInfo` tagged onto our synthetic `0xFF` foreground-unlock key-up so our own
/// `WH_KEYBOARD_LL` hook skips it immediately without lock acquisition.
pub const EVEO_SYNTHETIC_EXTRA: usize = 0x4556_454F;

/// Reliably and rapidly bring `target_hwnd` to the foreground without redundant synchronous
/// cross-process round-trips (`BringWindowToTop` / blocking `ShowWindow`).
pub fn force_foreground_window(target_hwnd: HWND) {
    force_foreground_window_ex(target_hwnd, false);
}

pub fn force_foreground_window_ex(target_hwnd: HWND, has_hotkey_permission: bool) {
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYEVENTF_KEYUP};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, BringWindowToTop, GetForegroundWindow,
        GetWindowThreadProcessId, IsIconic, IsWindow, SetForegroundWindow, ShowWindowAsync,
        SW_RESTORE,
    };

    if target_hwnd == 0 {
        return;
    }
    unsafe {
        if IsWindow(target_hwnd) == 0 {
            return;
        }
        if IsIconic(target_hwnd) != 0 {
            // Non-blocking restore prevents stalling the hotkey pump on DX11 swapchain resize animations
            let _ = ShowWindowAsync(target_hwnd, SW_RESTORE);
        }
        let fg = GetForegroundWindow();
        if fg == target_hwnd {
            return;
        }
        let _ = AllowSetForegroundWindow(u32::MAX);
        if !has_hotkey_permission {
            // Satisfy Windows ForegroundLockTimeout up-front so SetForegroundWindow succeeds on the 1st call
            keybd_event(0xFF, 0, KEYEVENTF_KEYUP, EVEO_SYNTHETIC_EXTRA);
        }
        if SetForegroundWindow(target_hwnd) != 0 {
            return;
        }

        // Rare fallback if Windows still denied activation: briefly attach input queues and retry once
        let cur_tid = GetCurrentThreadId();
        let fg_tid = if fg != 0 {
            GetWindowThreadProcessId(fg, ptr::null_mut())
        } else {
            0
        };
        let attached = if fg_tid != 0 && fg_tid != cur_tid {
            AttachThreadInput(cur_tid, fg_tid, 1) != 0
        } else {
            false
        };
        if has_hotkey_permission {
            keybd_event(0xFF, 0, KEYEVENTF_KEYUP, EVEO_SYNTHETIC_EXTRA);
        }
        let _ = BringWindowToTop(target_hwnd);
        let _ = SetForegroundWindow(target_hwnd);
        if attached {
            let _ = AttachThreadInput(cur_tid, fg_tid, 0);
        }
    }
}

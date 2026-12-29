use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::ptr;

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const CLSID_MM_DEVICE_ENUMERATOR: Guid = Guid {
    data1: 0xBCDE0395,
    data2: 0xE52F,
    data3: 0x467C,
    data4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
};
const IID_IMM_DEVICE_ENUMERATOR: Guid = Guid {
    data1: 0xA95664D2,
    data2: 0x9614,
    data3: 0x4F35,
    data4: [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
};
const IID_IAUDIO_SESSION_MANAGER2: Guid = Guid {
    data1: 0x77AA99A0,
    data2: 0x1BD6,
    data3: 0x484F,
    data4: [0x8B, 0xC7, 0x2C, 0x65, 0x4C, 0x9A, 0x9B, 0x6F],
};
const IID_IAUDIO_SESSION_CONTROL2: Guid = Guid {
    data1: 0xBFB7FF88,
    data2: 0x7239,
    data3: 0x4FC9,
    data4: [0x8F, 0xA2, 0x07, 0xC9, 0x50, 0xBE, 0x9C, 0x6D],
};
const IID_ISIMPLE_AUDIO_VOLUME: Guid = Guid {
    data1: 0x87CE5498,
    data2: 0x68D6,
    data3: 0x44E5,
    data4: [0x92, 0x15, 0x6D, 0xA4, 0x7E, 0xF8, 0x83, 0xD8],
};

const CLSCTX_ALL: u32 = 0x17;
const E_RENDER: i32 = 0;
const E_MULTIMEDIA: i32 = 1;
const COINIT_APARTMENTTHREADED: u32 = 0x2;

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
    fn CoUninitialize();
    fn CoCreateInstance(
        rclsid: *const Guid,
        p_unk_outer: *mut c_void,
        dw_cls_context: u32,
        riid: *const Guid,
        ppv: *mut *mut c_void,
    ) -> i32;
}

struct ComPtr(*mut c_void);

impl ComPtr {
    unsafe fn vtable_fn(&self, index: usize) -> *const c_void {
        let vt = *(self.0 as *const *const *const c_void);
        *vt.add(index)
    }
}

impl Drop for ComPtr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let release: extern "system" fn(*mut c_void) -> u32 =
                    std::mem::transmute(self.vtable_fn(2));
                release(self.0);
            }
        }
    }
}

/// Zero-injection Windows Core Audio WASAPI background client volume / mute controller.
/// Remembers original (volume, muted) per PID, handles multi-session processes cleanly,
/// guards against stuck Windows Volume Mixer registry mutes from previously closed background
/// EVE clients, and restores all sessions on focus, disable, or drop.
#[derive(Default)]
pub struct WasapiAudioManager {
    saved: HashMap<u32, (f32, bool)>,
}

impl WasapiAudioManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn probe_session_count() -> usize {
        let mut count = 0usize;
        enumerate_sessions(|_, _| count += 1);
        count
    }

    pub fn apply(
        &mut self,
        enabled: bool,
        background_volume_percent: u8,
        active_eve_pid: Option<u32>,
        all_eve_pids: &[u32],
    ) {
        if !enabled {
            if !self.saved.is_empty() {
                self.restore_all();
            }
            return;
        }
        if all_eve_pids.is_empty() {
            if !self.saved.is_empty() {
                self.restore_all();
            }
            return;
        }

        let eve_set: HashSet<u32> = all_eve_pids.iter().copied().collect();
        self.saved.retain(|p, _| eve_set.contains(p));

        let clamped_pct = background_volume_percent.min(100);
        let target_vol = (clamped_pct as f32) / 100.0;
        let target_mute = clamped_pct == 0;
        let mut restored_pids: HashSet<u32> = HashSet::new();

        enumerate_sessions(|pid, simple_vol| {
            if pid == 0 || !eve_set.contains(&pid) {
                return;
            }
            let cur = get_session_volume(simple_vol);
            let is_active = active_eve_pid == Some(pid);
            if is_active {
                if let Some(&(orig_vol, orig_mute)) = self.saved.get(&pid) {
                    if cur
                        .map(|(v, m)| m != orig_mute || (v - orig_vol).abs() >= 0.005)
                        .unwrap_or(true)
                    {
                        set_session_volume(simple_vol, orig_vol, orig_mute);
                    }
                    restored_pids.insert(pid);
                } else if target_mute {
                    // Rescue foreground EVE clients that inherited a persisted Windows Volume Mixer
                    // mute from a previously closed background EVE client.
                    if let Some((cur_vol, true)) = cur {
                        let rescued_vol = if cur_vol < 0.05 { 1.0 } else { cur_vol };
                        set_session_volume(simple_vol, rescued_vol, false);
                    }
                }
                return;
            }

            let (orig_vol, _) = *self.saved.entry(pid).or_insert_with(|| {
                let (mut v, mut m) = cur.unwrap_or((1.0, false));
                // Sanitize persisted muted/attenuated state inherited from an earlier background exit
                if m {
                    m = false;
                    if v < 0.05 {
                        v = 1.0;
                    }
                } else if !target_mute && target_vol < 0.99 && (v - target_vol).abs() < 0.015 {
                    v = 1.0;
                }
                (v, m)
            });

            let vol_to_set = if target_mute { orig_vol } else { target_vol };
            let already_at_target = cur
                .map(|(v, m)| m == target_mute && (v - vol_to_set).abs() < 0.005)
                .unwrap_or(false);
            if !already_at_target {
                set_session_volume(simple_vol, vol_to_set, target_mute);
            }
        });

        for pid in restored_pids {
            self.saved.remove(&pid);
        }
    }

    pub fn restore_all(&mut self) {
        if self.saved.is_empty() {
            return;
        }
        let saved_copy = self.saved.clone();
        enumerate_sessions(|pid, simple_vol| {
            if let Some(&(orig_vol, orig_mute)) = saved_copy.get(&pid) {
                set_session_volume(simple_vol, orig_vol, orig_mute);
            }
        });
        self.saved.clear();
    }
}

impl Drop for WasapiAudioManager {
    fn drop(&mut self) {
        self.restore_all();
    }
}

fn enumerate_sessions<F: FnMut(u32, &ComPtr)>(mut visitor: F) {
    unsafe {
        let co_hr = CoInitializeEx(ptr::null_mut(), COINIT_APARTMENTTHREADED);
        let should_uninit = co_hr == 0 || co_hr == 1;

        let mut enum_raw: *mut c_void = ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_MM_DEVICE_ENUMERATOR,
            ptr::null_mut(),
            CLSCTX_ALL,
            &IID_IMM_DEVICE_ENUMERATOR,
            &mut enum_raw,
        );
        if hr >= 0 && !enum_raw.is_null() {
            let enumerator = ComPtr(enum_raw);
            let get_default: extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> i32 =
                std::mem::transmute(enumerator.vtable_fn(4));
            let mut dev_raw: *mut c_void = ptr::null_mut();
            if get_default(enumerator.0, E_RENDER, E_MULTIMEDIA, &mut dev_raw) >= 0 && !dev_raw.is_null() {
                let device = ComPtr(dev_raw);
                let activate: extern "system" fn(
                    *mut c_void,
                    *const Guid,
                    u32,
                    *mut c_void,
                    *mut *mut c_void,
                ) -> i32 = std::mem::transmute(device.vtable_fn(3));
                let mut mgr_raw: *mut c_void = ptr::null_mut();
                if activate(
                    device.0,
                    &IID_IAUDIO_SESSION_MANAGER2,
                    CLSCTX_ALL,
                    ptr::null_mut(),
                    &mut mgr_raw,
                ) >= 0
                    && !mgr_raw.is_null()
                {
                    let mgr = ComPtr(mgr_raw);
                    let get_sess_enum: extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
                        std::mem::transmute(mgr.vtable_fn(5));
                    let mut se_raw: *mut c_void = ptr::null_mut();
                    if get_sess_enum(mgr.0, &mut se_raw) >= 0 && !se_raw.is_null() {
                        let sess_enum = ComPtr(se_raw);
                        let get_count: extern "system" fn(*mut c_void, *mut i32) -> i32 =
                            std::mem::transmute(sess_enum.vtable_fn(3));
                        let get_session: extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> i32 =
                            std::mem::transmute(sess_enum.vtable_fn(4));
                        let mut count = 0i32;
                        if get_count(sess_enum.0, &mut count) >= 0 && count > 0 {
                            for i in 0..count {
                                let mut ctrl_raw: *mut c_void = ptr::null_mut();
                                if get_session(sess_enum.0, i, &mut ctrl_raw) < 0 || ctrl_raw.is_null() {
                                    continue;
                                }
                                let ctrl = ComPtr(ctrl_raw);
                                let qi: extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
                                    std::mem::transmute(ctrl.vtable_fn(0));

                                let mut ctrl2_raw: *mut c_void = ptr::null_mut();
                                if qi(ctrl.0, &IID_IAUDIO_SESSION_CONTROL2, &mut ctrl2_raw) < 0
                                    || ctrl2_raw.is_null()
                                {
                                    continue;
                                }
                                let ctrl2 = ComPtr(ctrl2_raw);
                                let get_pid: extern "system" fn(*mut c_void, *mut u32) -> i32 =
                                    std::mem::transmute(ctrl2.vtable_fn(14));
                                let mut pid = 0u32;
                                if get_pid(ctrl2.0, &mut pid) < 0 {
                                    continue;
                                }

                                let mut vol_raw: *mut c_void = ptr::null_mut();
                                if qi(ctrl.0, &IID_ISIMPLE_AUDIO_VOLUME, &mut vol_raw) < 0
                                    || vol_raw.is_null()
                                {
                                    continue;
                                }
                                let vol = ComPtr(vol_raw);
                                visitor(pid, &vol);
                            }
                        }
                    }
                }
            }
        }

        if should_uninit {
            CoUninitialize();
        }
    }
}

fn get_session_volume(simple_vol: &ComPtr) -> Option<(f32, bool)> {
    unsafe {
        let get_vol: extern "system" fn(*mut c_void, *mut f32) -> i32 =
            std::mem::transmute(simple_vol.vtable_fn(4));
        let get_mute: extern "system" fn(*mut c_void, *mut i32) -> i32 =
            std::mem::transmute(simple_vol.vtable_fn(6));
        let mut v = 1.0f32;
        let mut m = 0i32;
        if get_vol(simple_vol.0, &mut v) < 0 {
            return None;
        }
        if get_mute(simple_vol.0, &mut m) < 0 {
            return None;
        }
        Some((v.clamp(0.0, 1.0), m != 0))
    }
}

fn set_session_volume(simple_vol: &ComPtr, volume: f32, muted: bool) {
    unsafe {
        let set_vol: extern "system" fn(*mut c_void, f32, *const c_void) -> i32 =
            std::mem::transmute(simple_vol.vtable_fn(3));
        let set_mute: extern "system" fn(*mut c_void, i32, *const c_void) -> i32 =
            std::mem::transmute(simple_vol.vtable_fn(5));
        let _ = set_vol(simple_vol.0, volume.clamp(0.0, 1.0), ptr::null());
        let _ = set_mute(simple_vol.0, if muted { 1 } else { 0 }, ptr::null());
    }
}

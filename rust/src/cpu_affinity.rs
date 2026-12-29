use std::collections::HashMap;
use std::ptr;

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SET_LIMITED_INFORMATION};

use crate::win32_util::{to_wide, OwnedHandle};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AffinityTier {
    Active,
    Warm,
    Background,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuTopologySummary {
    pub total_logical_cores: usize,
    pub is_hybrid: bool,
    pub active_cpu_sets: Vec<u32>,
    pub warm_cpu_sets: Vec<u32>,
    pub background_cpu_sets: Vec<u32>,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CpuSetStruct {
    id: u32,
    group: u16,
    logical_processor_index: u8,
    core_index: u8,
    last_level_cache_index: u8,
    numa_node_index: u8,
    efficiency_class: u8,
    all_flags: u8,
    reserved: u32,
    allocation_tag: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SystemCpuSetInformation {
    size: u32,
    info_type: u32,
    cpu_set: CpuSetStruct,
}

type FnGetSystemCpuSetInformation = unsafe extern "system" fn(
    information: *mut core::ffi::c_void,
    buffer_length: u32,
    returned_length: *mut u32,
    process: HANDLE,
    flags: u32,
) -> i32;

type FnSetProcessDefaultCpuSets = unsafe extern "system" fn(
    process: HANDLE,
    cpu_set_ids: *const u32,
    cpu_set_id_count: u32,
) -> i32;

pub struct CpuAffinityManager {
    pub topology: CpuTopologySummary,
    applied_tiers: HashMap<u32, AffinityTier>,
    set_fn: Option<FnSetProcessDefaultCpuSets>,
}

impl CpuAffinityManager {
    pub fn new() -> Self {
        let topology = query_cpu_topology();
        let set_fn = unsafe {
            let k32 = GetModuleHandleW(to_wide("kernel32.dll").as_ptr());
            GetProcAddress(k32, b"SetProcessDefaultCpuSets\0".as_ptr())
                .map(|p| std::mem::transmute::<_, FnSetProcessDefaultCpuSets>(p))
        };
        Self {
            topology,
            applied_tiers: HashMap::new(),
            set_fn,
        }
    }

    /// Apply Active / Warm / Background CPU sets to EVE processes.
    pub fn apply(&mut self, enabled: bool, active_pid: Option<u32>, warm_pid: Option<u32>, all_eve_pids: &[u32]) {
        let Some(set_fn) = self.set_fn else { return };

        if !enabled {
            self.reset_all();
            return;
        }

        // Remove stale PIDs
        self.applied_tiers.retain(|pid, _| all_eve_pids.contains(pid));

        for &pid in all_eve_pids {
            let tier = if Some(pid) == active_pid {
                AffinityTier::Active
            } else if Some(pid) == warm_pid {
                AffinityTier::Warm
            } else {
                AffinityTier::Background
            };
            if self.applied_tiers.get(&pid) == Some(&tier) {
                continue;
            }
            let ids: &[u32] = match tier {
                AffinityTier::Active => &self.topology.active_cpu_sets,
                AffinityTier::Warm => &self.topology.warm_cpu_sets,
                AffinityTier::Background => &self.topology.background_cpu_sets,
            };
            if ids.is_empty() {
                continue;
            }
            unsafe {
                let h = OpenProcess(PROCESS_SET_LIMITED_INFORMATION, 0, pid);
                if h != 0 {
                    let _g = OwnedHandle(h);
                    if set_fn(h, ids.as_ptr(), ids.len() as u32) != 0 {
                        self.applied_tiers.insert(pid, tier);
                    }
                }
            }
        }
    }

    /// Restore all previously pinned EVE processes back to OS default CPU scheduling.
    pub fn reset_all(&mut self) {
        if self.applied_tiers.is_empty() {
            return;
        }
        if let Some(set_fn) = self.set_fn {
            for pid in self.applied_tiers.keys().copied().collect::<Vec<_>>() {
                unsafe {
                    let h = OpenProcess(PROCESS_SET_LIMITED_INFORMATION, 0, pid);
                    if h != 0 {
                        let _g = OwnedHandle(h);
                        let _ = set_fn(h, ptr::null(), 0);
                    }
                }
            }
        }
        self.applied_tiers.clear();
    }
}

impl Drop for CpuAffinityManager {
    fn drop(&mut self) {
        self.reset_all();
    }
}

/// Query Windows CPU Set topology (`GetSystemCpuSetInformation`) and derive Active / Warm / Background sets.
pub fn query_cpu_topology() -> CpuTopologySummary {
    let mut entries: Vec<(u32, u8)> = Vec::new();
    unsafe {
        let k32 = GetModuleHandleW(to_wide("kernel32.dll").as_ptr());
        if let Some(raw_fn) = GetProcAddress(k32, b"GetSystemCpuSetInformation\0".as_ptr()) {
            let get_fn: FnGetSystemCpuSetInformation = std::mem::transmute(raw_fn);
            let mut needed = 0u32;
            get_fn(ptr::null_mut(), 0, &mut needed, 0, 0);
            if needed > 0 && needed < 1_048_576 {
                let mut buf = vec![0u8; needed as usize];
                if get_fn(buf.as_mut_ptr() as *mut _, needed, &mut needed, 0, 0) != 0 {
                    let mut offset = 0usize;
                    while offset + std::mem::size_of::<SystemCpuSetInformation>() <= needed as usize {
                        let info = ptr::read_unaligned(
                            buf.as_ptr().add(offset) as *const SystemCpuSetInformation,
                        );
                        if info.size == 0 {
                            break;
                        }
                        if info.info_type == 0 {
                            entries.push((info.cpu_set.id, info.cpu_set.efficiency_class));
                        }
                        offset += info.size as usize;
                    }
                }
            }
        }
    }

    let total = entries.len();
    if total == 0 {
        return CpuTopologySummary {
            total_logical_cores: 0,
            is_hybrid: false,
            active_cpu_sets: Vec::new(),
            warm_cpu_sets: Vec::new(),
            background_cpu_sets: Vec::new(),
        };
    }

    let max_eff = entries.iter().map(|(_, e)| *e).max().unwrap_or(0);
    let min_eff = entries.iter().map(|(_, e)| *e).min().unwrap_or(0);
    let is_hybrid = max_eff > min_eff;

    let (active, warm, background) = if is_hybrid {
        let p_cores: Vec<u32> = entries.iter().filter(|(_, e)| *e == max_eff).map(|(id, _)| *id).collect();
        let e_cores: Vec<u32> = entries.iter().filter(|(_, e)| *e < max_eff).map(|(id, _)| *id).collect();
        let warm_set: Vec<u32> = p_cores.iter().take((p_cores.len() / 2).max(2)).copied().collect();
        (p_cores, warm_set, e_cores)
    } else {
        let all: Vec<u32> = entries.iter().map(|(id, _)| *id).collect();
        let bg_count = (total / 4).clamp(1, 4);
        let warm_count = (total / 2).clamp(2, total);
        let bg = all[total.saturating_sub(bg_count)..].to_vec();
        let warm = all[..warm_count].to_vec();
        (all, warm, bg)
    };

    CpuTopologySummary {
        total_logical_cores: total,
        is_hybrid,
        active_cpu_sets: active,
        warm_cpu_sets: warm,
        background_cpu_sets: background,
    }
}

//! Wwise `_audio2.dll` event interception and muting via zero-exception atomic x64
//! prologue trampoline detour (`E9 rel32` via single 64-bit atomic store), lock-free
//! immutable sorted muted ID pool, and 128-entry seqlock diagnostic ring buffer.
//!
//! Replaces the legacy `PAGE_GUARD` + `TRAP_FLAG` + `Dr0` VEH approach so NO kernel
//! exceptions, NO single-step storms on shared 4KB `.text` pages, and NO hardware debug
//! register modifications ever occur inside `exefile.exe`.

use crate::state;
use crate::win32::{
    self, MEMORY_BASIC_INFORMATION, MEM_COMMIT, MEM_FREE, MEM_RESERVE, PAGE_EXECUTE_READ,
    PAGE_EXECUTE_READWRITE, PAGE_READWRITE, SYSTEM_INFO,
};
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::mem::{size_of, zeroed};
use core::ptr::{null_mut, read_unaligned, read_volatile};
use std::sync::atomic::{
    fence, AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering,
};
use std::sync::Mutex;

pub const MAX_MUTED_IDS: usize = 1024;

// Wwise AkSoundEngine.h ABI values: Stop MUST be 0 (1 is Pause).
const AK_ACTION_STOP: i32 = 0;
const AK_CURVE_CONSTANT: i32 = 9;

// Exact mangled x64 MSVC exports in EVE's _audio2.dll.
const POST_EVENT_SYMBOL: &[u8] =
    b"?PostEvent@SoundEngine@AK@@YAII_KIP6AXW4AkCallbackType@@PEAUAkCallbackInfo@@@ZPEAXIPEAUAkExternalSourceInfo@@I@Z\0";
const EXECUTE_ACTION_SYMBOL: &[u8] =
    b"?ExecuteActionOnPlayingID@SoundEngine@AK@@YAXW4AkActionOnEventType@12@IHW4AkCurveInterpolation@@@Z\0";

type PostEventFn = unsafe extern "system" fn(
    event_id: u32,
    game_object_id: u64,
    flags: u32,
    callback: *const c_void,
    cookie: *mut c_void,
    externals: u32,
    external_sources: *mut c_void,
    in_playing_id: u32,
) -> u32;

type ExecuteActionFn = unsafe extern "system" fn(i32, u32, i32, i32);

static POST_EVENT_ADDR: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_POST_EVENT: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static EXECUTE_ACTION: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static ORIG_FIRST_QWORD: AtomicU64 = AtomicU64::new(0);
static PATCHED_FIRST_QWORD: AtomicU64 = AtomicU64::new(0);
static HOOK_ACTIVE: AtomicBool = AtomicBool::new(false);
static MONITOR_READY: AtomicBool = AtomicBool::new(false);
static CAPTURE_DIAGNOSTICS: AtomicBool = AtomicBool::new(false);
static MUTE_LOCK: Mutex<()> = Mutex::new(());

// ---------------------------------------------------------------------------
// Lock-free immutable sorted muted-ID snapshot pool
// ---------------------------------------------------------------------------

const POOL_SLOTS: usize = 8;

struct MutedSlot {
    readers: AtomicU32,
    len: AtomicUsize,
    ids: UnsafeCell<[u32; MAX_MUTED_IDS]>,
}

unsafe impl Sync for MutedSlot {}

impl MutedSlot {
    const fn new() -> Self {
        Self {
            readers: AtomicU32::new(0),
            len: AtomicUsize::new(0),
            ids: UnsafeCell::new([0u32; MAX_MUTED_IDS]),
        }
    }
}

static MUTED_POOL: [MutedSlot; POOL_SLOTS] = [
    MutedSlot::new(),
    MutedSlot::new(),
    MutedSlot::new(),
    MutedSlot::new(),
    MutedSlot::new(),
    MutedSlot::new(),
    MutedSlot::new(),
    MutedSlot::new(),
];
static ACTIVE_SLOT: AtomicUsize = AtomicUsize::new(0);

#[inline]
pub fn is_monitor_ready() -> bool {
    MONITOR_READY.load(Ordering::Acquire)
}

#[inline]
fn is_audio_muting_enabled() -> bool {
    let idx = ACTIVE_SLOT.load(Ordering::Acquire);
    MUTED_POOL[idx].len.load(Ordering::Acquire) > 0
}

#[inline]
fn is_monitoring_enabled() -> bool {
    is_audio_muting_enabled() || CAPTURE_DIAGNOSTICS.load(Ordering::Acquire)
}

#[inline]
pub fn is_muted(event_id: u32) -> bool {
    loop {
        let idx = ACTIVE_SLOT.load(Ordering::SeqCst);
        let slot = &MUTED_POOL[idx];
        slot.readers.fetch_add(1, Ordering::SeqCst);
        if ACTIVE_SLOT.load(Ordering::SeqCst) == idx {
            let len = slot.len.load(Ordering::Acquire);
            let found = if len == 0 {
                false
            } else {
                let slice = unsafe { core::slice::from_raw_parts(slot.ids.get().cast::<u32>(), len) };
                slice.binary_search(&event_id).is_ok()
            };
            slot.readers.fetch_sub(1, Ordering::Release);
            return found;
        }
        slot.readers.fetch_sub(1, Ordering::Release);
    }
}

pub fn get_muted_ids() -> Vec<u32> {
    loop {
        let idx = ACTIVE_SLOT.load(Ordering::SeqCst);
        let slot = &MUTED_POOL[idx];
        slot.readers.fetch_add(1, Ordering::SeqCst);
        if ACTIVE_SLOT.load(Ordering::SeqCst) == idx {
            let len = slot.len.load(Ordering::Acquire);
            let copy =
                unsafe { core::slice::from_raw_parts(slot.ids.get().cast::<u32>(), len).to_vec() };
            slot.readers.fetch_sub(1, Ordering::Release);
            return copy;
        }
        slot.readers.fetch_sub(1, Ordering::Release);
    }
}

fn publish_sorted_muted_ids_locked(sorted_unique: &[u32]) {
    let cur = ACTIVE_SLOT.load(Ordering::SeqCst);
    let mut next = (cur + 1) % POOL_SLOTS;
    loop {
        if next != cur && MUTED_POOL[next].readers.load(Ordering::SeqCst) == 0 {
            break;
        }
        next = (next + 1) % POOL_SLOTS;
        if next == cur {
            core::hint::spin_loop();
            next = (cur + 1) % POOL_SLOTS;
        }
    }
    let slot = &MUTED_POOL[next];
    unsafe {
        let dst = &mut *slot.ids.get();
        dst[..sorted_unique.len()].copy_from_slice(sorted_unique);
    }
    slot.len.store(sorted_unique.len(), Ordering::Release);
    ACTIVE_SLOT.store(next, Ordering::SeqCst);
}

pub fn update_muted_ids(ids: &[u32], replace: bool, remove: bool) -> Result<(), &'static str> {
    let _guard = MUTE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut next_vec: Vec<u32> = if replace && !remove {
        ids.to_vec()
    } else {
        let current = get_muted_ids();
        if remove {
            let mut rem = ids.to_vec();
            rem.sort_unstable();
            rem.dedup();
            current
                .into_iter()
                .filter(|id| rem.binary_search(id).is_err())
                .collect()
        } else {
            let mut combined = current;
            combined.extend_from_slice(ids);
            combined
        }
    };
    next_vec.sort_unstable();
    next_vec.dedup();
    if next_vec.len() > MAX_MUTED_IDS {
        return Err("The audio mute set exceeds capacity.");
    }
    publish_sorted_muted_ids_locked(&next_vec);
    sync_detour_state_locked();
    Ok(())
}

pub fn clear_muted_ids() {
    let _guard = MUTE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    CAPTURE_DIAGNOSTICS.store(false, Ordering::Release);
    publish_sorted_muted_ids_locked(&[]);
    sync_detour_state_locked();
}

pub fn set_diagnostic_capture(enabled: bool) {
    let _guard = MUTE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if enabled {
        audio_log::clear_event_history();
    }
    CAPTURE_DIAGNOSTICS.store(enabled, Ordering::Release);
    sync_detour_state_locked();
}

// ---------------------------------------------------------------------------
// Position-independent x64 prologue instruction length decoder & atomic detour
// ---------------------------------------------------------------------------

/// Decode the length of a single position-independent x64 prologue instruction at `code`.
/// Rejects (`None`) any RIP-relative (`mod == 0 && rm == 5`), branch, call, or unknown opcode.
fn decode_x64_pic_instr(code: &[u8]) -> Option<usize> {
    if code.is_empty() {
        return None;
    }
    let mut i = 0usize;
    // Optional legacy prefixes (operand-size 0x66)
    while i < code.len() && code[i] == 0x66 {
        i += 1;
    }
    // Optional REX prefix (0x40..=0x4F)
    if i < code.len() && (0x40..=0x4F).contains(&code[i]) {
        i += 1;
    }
    let op = *code.get(i)?;
    i += 1;

    match op {
        // push r64 / pop r64 / nop
        0x50..=0x5F | 0x90 => Some(i),
        // mov/add/sub/and/xor/cmp/test/lea with ModR/M (no immediate)
        0x88 | 0x89 | 0x8A | 0x8B | 0x8D | 0x84 | 0x85 | 0x31 | 0x33 | 0x29 | 0x2B | 0x01
        | 0x03 => decode_modrm_tail(code, i, 0),
        // grp1 r/m, imm8 (e.g., sub rsp, imm8 = 48 83 EC xx)
        0x80 | 0x83 | 0xC0 | 0xC1 | 0xC6 => decode_modrm_tail(code, i, 1),
        // grp1 r/m, imm32 (e.g., sub rsp, imm32 = 48 81 EC xx xx xx xx)
        0x81 | 0xC7 => decode_modrm_tail(code, i, 4),
        // mov r8..r15/rax..rdi, imm (0xB8..0xBF: 8 bytes if REX.W else 4; avoid ambiguity -> check REX.W)
        0xB8..=0xBF => {
            let has_rex_w = code[..i - 1].iter().any(|&b| (0x48..=0x4F).contains(&b));
            let imm = if has_rex_w { 8 } else { 4 };
            (i + imm <= code.len()).then_some(i + imm)
        }
        // Two-byte 0x0F opcodes common in prologues: multi-byte NOP (0F 1F), movups/movaps (0F 10/11/28/29)
        0x0F => {
            let op2 = *code.get(i)?;
            i += 1;
            match op2 {
                0x1F | 0x10 | 0x11 | 0x28 | 0x29 => decode_modrm_tail(code, i, 0),
                _ => None,
            }
        }
        _ => None,
    }
}

fn decode_modrm_tail(code: &[u8], idx: usize, imm_bytes: usize) -> Option<usize> {
    let modrm = *code.get(idx)?;
    let md = (modrm >> 6) & 3;
    let rm = modrm & 7;
    let mut pos = idx + 1;

    if md == 0 && rm == 5 {
        // RIP-relative [rip + disp32] — NOT position-independent without relocation!
        return None;
    }
    if md != 3 && rm == 4 {
        // SIB byte follows
        let sib = *code.get(pos)?;
        pos += 1;
        let base = sib & 7;
        if md == 0 && base == 5 {
            pos += 4; // disp32 with no base
        }
    }
    match md {
        1 => pos += 1, // disp8
        2 => pos += 4, // disp32
        _ => {}
    }
    pos += imm_bytes;
    (pos <= code.len()).then_some(pos)
}

/// Compute exact instruction-aligned byte count `>= min_len` of position-independent prologue bytes.
pub fn calc_pic_prologue_len(code: &[u8], min_len: usize) -> Option<usize> {
    let mut total = 0usize;
    while total < min_len {
        let step = decode_x64_pic_instr(code.get(total..)?)?;
        if step == 0 {
            return None;
        }
        total += step;
    }
    Some(total)
}

/// Allocate a 4KB executable page within ±1.8 GB of `origin` so a 5-byte `E9 rel32` jump can reach it.
unsafe fn alloc_near_executable_page(origin: usize) -> *mut u8 {
    let mut sys: SYSTEM_INFO = zeroed();
    win32::GetSystemInfo(&mut sys);
    let gran = (sys.dwAllocationGranularity as usize).max(65536);
    let min_addr = (sys.lpMinimumApplicationAddress as usize).max(gran);
    let max_addr = sys.lpMaximumApplicationAddress as usize;
    let max_delta: usize = 0x7000_0000; // 1.75 GB (< i32::MAX 2.0 GB)

    let low = origin.saturating_sub(max_delta).max(min_addr);
    let high = origin.saturating_add(max_delta).min(max_addr);

    // Search upward from origin first, then downward from origin
    let mut cur = (origin + gran - 1) & !(gran - 1);
    while cur < high {
        let mut mbi: MEMORY_BASIC_INFORMATION = zeroed();
        if win32::VirtualQuery(cur as *const c_void, &mut mbi, size_of::<MEMORY_BASIC_INFORMATION>())
            == 0
        {
            break;
        }
        if mbi.State == MEM_FREE && mbi.RegionSize >= 4096 {
            let candidate = ((mbi.BaseAddress as usize) + gran - 1) & !(gran - 1);
            if candidate < high && candidate.abs_diff(origin) <= max_delta {
                let p = win32::VirtualAlloc(
                    candidate as *mut c_void,
                    4096,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_READWRITE,
                );
                if !p.is_null() {
                    return p as *mut u8;
                }
            }
        }
        let next = (mbi.BaseAddress as usize).saturating_add(mbi.RegionSize.max(gran));
        if next <= cur {
            break;
        }
        cur = (next + gran - 1) & !(gran - 1);
    }

    cur = (origin & !(gran - 1)).saturating_sub(gran);
    while cur >= low {
        let mut mbi: MEMORY_BASIC_INFORMATION = zeroed();
        if win32::VirtualQuery(cur as *const c_void, &mut mbi, size_of::<MEMORY_BASIC_INFORMATION>())
            == 0
        {
            break;
        }
        if mbi.State == MEM_FREE && mbi.RegionSize >= 4096 {
            let candidate = ((mbi.BaseAddress as usize) + gran - 1) & !(gran - 1);
            if candidate >= low && candidate.abs_diff(origin) <= max_delta {
                let p = win32::VirtualAlloc(
                    candidate as *mut c_void,
                    4096,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_READWRITE,
                );
                if !p.is_null() {
                    return p as *mut u8;
                }
            }
        }
        if cur < gran {
            break;
        }
        cur = cur.saturating_sub(gran);
    }

    null_mut()
}

unsafe extern "system" fn hooked_post_event(
    event_id: u32,
    game_object_id: u64,
    flags: u32,
    callback: *const c_void,
    cookie: *mut c_void,
    externals: u32,
    external_sources: *mut c_void,
    in_playing_id: u32,
) -> u32 {
    if CAPTURE_DIAGNOSTICS.load(Ordering::Acquire) {
        audio_log::add(event_id, game_object_id);
    }
    let muted = is_muted(event_id);
    // Fast-path: when no completion callback was requested, drop the muted event before Wwise plays a sample!
    if muted && callback.is_null() {
        return 0;
    }
    let orig_ptr = ORIGINAL_POST_EVENT.load(Ordering::Acquire);
    if orig_ptr.is_null() {
        return 0;
    }
    let orig: PostEventFn = core::mem::transmute(orig_ptr);
    let playing_id = orig(
        event_id,
        game_object_id,
        flags,
        callback,
        cookie,
        externals,
        external_sources,
        in_playing_id,
    );
    if muted && playing_id != 0 {
        let action_ptr = EXECUTE_ACTION.load(Ordering::Acquire);
        if !action_ptr.is_null() {
            let execute_action: ExecuteActionFn = core::mem::transmute(action_ptr);
            execute_action(AK_ACTION_STOP, playing_id, 0, AK_CURVE_CONSTANT);
        }
    }
    playing_id
}

/// Atomically enable or disable the 5-byte `E9 rel32` entry patch using a single 64-bit atomic write.
fn sync_detour_state_locked() {
    if !MONITOR_READY.load(Ordering::Acquire) {
        return;
    }
    let addr = POST_EVENT_ADDR.load(Ordering::Acquire);
    if addr == 0 {
        return;
    }
    let want_active = is_monitoring_enabled();
    let cur_active = HOOK_ACTIVE.load(Ordering::Acquire);
    if want_active == cur_active {
        return;
    }
    let qword = if want_active {
        PATCHED_FIRST_QWORD.load(Ordering::Acquire)
    } else {
        ORIG_FIRST_QWORD.load(Ordering::Acquire)
    };
    unsafe {
        let mut old_prot: u32 = 0;
        if win32::VirtualProtect(addr as *mut c_void, 8, PAGE_EXECUTE_READWRITE, &mut old_prot) != 0
        {
            let target_atomic = &*(addr as *const AtomicU64);
            target_atomic.store(qword, Ordering::SeqCst);
            let mut dummy: u32 = 0;
            win32::VirtualProtect(addr as *mut c_void, 8, old_prot, &mut dummy);
            win32::FlushInstructionCache(win32::GetCurrentProcess(), addr as *const c_void, 8);
            HOOK_ACTIVE.store(want_active, Ordering::Release);
        }
    }
}

/// Prepare the trampoline for `_audio2.dll!AK::SoundEngine::PostEvent` (does NOT patch `.text`
/// until the user actually enables at least one muted Wwise ID or diagnostic capture).
pub fn install_audio_monitor() {
    let _guard = MUTE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if MONITOR_READY.load(Ordering::Acquire) {
        return;
    }
    unsafe {
        let mod_name = win32::to_wide_null("_audio2.dll");
        let module = win32::GetModuleHandleW(mod_name.as_ptr());
        if module == 0 {
            return;
        }
        let post_event = win32::GetProcAddress(module, POST_EVENT_SYMBOL.as_ptr());
        let action = win32::GetProcAddress(module, EXECUTE_ACTION_SYMBOL.as_ptr());
        if post_event.is_null() || action.is_null() {
            return;
        }
        let target_addr = post_event as usize;
        // Require 8-byte alignment (MSVC x64 exports are 16-byte aligned) so AtomicU64 patching is lock-free & atomic.
        if (target_addr & 7) != 0 {
            return;
        }

        let code_slice = core::slice::from_raw_parts(post_event as *const u8, 32);
        let Some(stolen_len) = calc_pic_prologue_len(code_slice, 5) else {
            return;
        };
        if stolen_len > 24 {
            return;
        }

        let tramp_page = alloc_near_executable_page(target_addr);
        if tramp_page.is_null() {
            return;
        }

        // Layout inside `tramp_page`:
        // [0x00 .. 0x0E]: Relay stub -> `FF 25 00 00 00 00 <u64 hooked_post_event>`
        // [0x20 .. 0x20 + stolen_len + 14]: Original prologue trampoline -> `[stolen bytes][FF 25 00 00 00 00 <u64 target_addr + stolen_len>]`
        let relay_ptr = tramp_page;
        let orig_tramp_ptr = tramp_page.add(0x20);

        // Verify `E9 rel32` from `target_addr + 5` to `relay_ptr` fits in signed i32
        let rel = (relay_ptr as isize) - ((target_addr + 5) as isize);
        if rel < (i32::MIN as isize) || rel > (i32::MAX as isize) {
            win32::VirtualFree(tramp_page as *mut c_void, 0, MEM_RELEASE_CONST);
            return;
        }

        // Write relay stub at 0x00
        *relay_ptr.add(0) = 0xFF;
        *relay_ptr.add(1) = 0x25;
        *relay_ptr.add(2) = 0x00;
        *relay_ptr.add(3) = 0x00;
        *relay_ptr.add(4) = 0x00;
        *relay_ptr.add(5) = 0x00;
        let hook_addr = hooked_post_event as *const () as usize as u64;
        core::ptr::copy_nonoverlapping(
            &hook_addr as *const u64 as *const u8,
            relay_ptr.add(6),
            8,
        );

        // Write original prologue + jump-back at 0x20
        core::ptr::copy_nonoverlapping(code_slice.as_ptr(), orig_tramp_ptr, stolen_len);
        let jmp_back = orig_tramp_ptr.add(stolen_len);
        *jmp_back.add(0) = 0xFF;
        *jmp_back.add(1) = 0x25;
        *jmp_back.add(2) = 0x00;
        *jmp_back.add(3) = 0x00;
        *jmp_back.add(4) = 0x00;
        *jmp_back.add(5) = 0x00;
        let resume_addr = (target_addr + stolen_len) as u64;
        core::ptr::copy_nonoverlapping(
            &resume_addr as *const u64 as *const u8,
            jmp_back.add(6),
            8,
        );

        let mut old_tramp_prot: u32 = 0;
        if win32::VirtualProtect(
            tramp_page as *mut c_void,
            4096,
            PAGE_EXECUTE_READ,
            &mut old_tramp_prot,
        ) == 0
        {
            win32::VirtualFree(tramp_page as *mut c_void, 0, MEM_RELEASE_CONST);
            return;
        }
        win32::FlushInstructionCache(
            win32::GetCurrentProcess(),
            tramp_page as *const c_void,
            128,
        );

        let orig_qword = read_unaligned(post_event as *const u64);
        let mut patched_bytes = orig_qword.to_le_bytes();
        let rel_i32 = (rel as i32).to_le_bytes();
        patched_bytes[0] = 0xE9;
        patched_bytes[1] = rel_i32[0];
        patched_bytes[2] = rel_i32[1];
        patched_bytes[3] = rel_i32[2];
        patched_bytes[4] = rel_i32[3];
        let patched_qword = u64::from_le_bytes(patched_bytes);

        ORIG_FIRST_QWORD.store(orig_qword, Ordering::Release);
        PATCHED_FIRST_QWORD.store(patched_qword, Ordering::Release);
        ORIGINAL_POST_EVENT.store(orig_tramp_ptr as *mut c_void, Ordering::Release);
        EXECUTE_ACTION.store(action, Ordering::Release);
        POST_EVENT_ADDR.store(target_addr, Ordering::Release);
        MONITOR_READY.store(true, Ordering::Release);

        sync_detour_state_locked();
    }
}

const MEM_RELEASE_CONST: u32 = win32::MEM_RELEASE;

// ---------------------------------------------------------------------------
// 128-entry lock-free seqlock ring buffer for audio diagnostics (0xA1 0xC5)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
pub struct LoggedAudioEvent {
    pub event_id: u32,
    pub game_object_id: u64,
    pub timestamp: i64,
}

pub mod audio_log {
    use super::*;

    const LOG_SIZE: usize = 128;
    const LOG_MASK: usize = LOG_SIZE - 1;

    struct LogEntryCell {
        version: AtomicU32,
        entry: UnsafeCell<LoggedAudioEvent>,
    }

    unsafe impl Sync for LogEntryCell {}

    impl LogEntryCell {
        const fn new() -> Self {
            Self {
                version: AtomicU32::new(0),
                entry: UnsafeCell::new(LoggedAudioEvent {
                    event_id: 0,
                    game_object_id: 0,
                    timestamp: 0,
                }),
            }
        }
    }

    static RING: [LogEntryCell; LOG_SIZE] = [const { LogEntryCell::new() }; LOG_SIZE];
    static GLOBAL_SEQ: AtomicU32 = AtomicU32::new(0);

    pub fn add(event_id: u32, game_object_id: u64) {
        let index =
            (GLOBAL_SEQ.fetch_add(1, Ordering::Relaxed).wrapping_add(1) as usize) & LOG_MASK;
        let cell = &RING[index];
        let version = cell.version.load(Ordering::Acquire);
        if (version & 1) != 0
            || cell
                .version
                .compare_exchange(
                    version,
                    version.wrapping_add(1),
                    Ordering::AcqRel,
                    Ordering::Relaxed,
                )
                .is_err()
        {
            return;
        }
        unsafe {
            *cell.entry.get() = LoggedAudioEvent {
                event_id,
                game_object_id,
                timestamp: state::qpc_now(),
            };
        }
        cell.version.store(version.wrapping_add(2), Ordering::Release);
    }

    pub fn get_ordered_event_history() -> Vec<LoggedAudioEvent> {
        let mut result = Vec::new();
        for cell in &RING {
            let version = cell.version.load(Ordering::Acquire);
            if (version & 1) != 0 {
                continue;
            }
            let entry = unsafe { read_volatile(cell.entry.get()) };
            fence(Ordering::Acquire);
            if version == cell.version.load(Ordering::Acquire) && entry.event_id != 0 {
                result.push(entry);
            }
        }
        result.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
        result
    }

    pub fn clear_event_history() {
        for cell in &RING {
            let version = cell.version.load(Ordering::Acquire);
            if (version & 1) != 0
                || cell
                    .version
                    .compare_exchange(
                        version,
                        version.wrapping_add(1),
                        Ordering::AcqRel,
                        Ordering::Relaxed,
                    )
                    .is_err()
            {
                continue;
            }
            unsafe {
                *cell.entry.get() = LoggedAudioEvent::default();
            }
            cell.version.store(version.wrapping_add(2), Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn muted_ids_add_remove_replace_clear() {
        clear_muted_ids();
        assert!(get_muted_ids().is_empty());

        update_muted_ids(&[3689163958, 1537508544, 1537508544], false, false).unwrap();
        assert_eq!(get_muted_ids(), vec![1537508544, 3689163958]);
        assert!(is_muted(3689163958));
        assert!(!is_muted(1768044352));

        update_muted_ids(&[1768044352], false, false).unwrap();
        assert_eq!(get_muted_ids(), vec![1537508544, 1768044352, 3689163958]);

        update_muted_ids(&[1537508544], false, true).unwrap();
        assert_eq!(get_muted_ids(), vec![1768044352, 3689163958]);

        update_muted_ids(&[2377891014, 3090840445], true, false).unwrap();
        assert_eq!(get_muted_ids(), vec![2377891014, 3090840445]);
        assert!(!is_muted(3689163958));
        assert!(is_muted(2377891014));

        clear_muted_ids();
        assert!(get_muted_ids().is_empty());
    }

    #[test]
    fn prologue_decoder_handles_real_eve_audio2_and_rejects_rip_relative() {
        // Exact 24-byte prologue from E:\EVE\tq\bin64\_audio2.dll!AK::SoundEngine::PostEvent:
        // 48 8B C4 (3) + 48 89 58 08 (4) = 7 bytes >= 5
        let eve_prologue: [u8; 24] = [
            0x48, 0x8B, 0xC4, 0x48, 0x89, 0x58, 0x08, 0x48, 0x89, 0x68, 0x10, 0x48, 0x89, 0x70,
            0x18, 0x4C, 0x89, 0x70, 0x20, 0x41, 0x57, 0x48, 0x83, 0xEC,
        ];
        assert_eq!(calc_pic_prologue_len(&eve_prologue, 5), Some(7));
        assert_eq!(calc_pic_prologue_len(&eve_prologue, 14), Some(15));

        // Reject RIP-relative mov rax, [rip + 0x12345678] (48 8B 05 78 56 34 12)
        let rip_rel: [u8; 8] = [0x48, 0x8B, 0x05, 0x78, 0x56, 0x34, 0x12, 0x90];
        assert_eq!(calc_pic_prologue_len(&rip_rel, 5), None);

        // Reject early jump (E9 ...)
        let early_jmp: [u8; 8] = [0xE9, 0x10, 0x00, 0x00, 0x00, 0x90, 0x90, 0x90];
        assert_eq!(calc_pic_prologue_len(&early_jmp, 5), None);
    }

    #[test]
    fn audio_log_records_and_orders_descending() {
        audio_log::clear_event_history();
        assert!(audio_log::get_ordered_event_history().is_empty());

        audio_log::add(100, 1);
        std::thread::sleep(std::time::Duration::from_millis(2));
        audio_log::add(200, 2);

        let history = audio_log::get_ordered_event_history();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].event_id, 200);
        assert_eq!(history[0].game_object_id, 2);
        assert_eq!(history[1].event_id, 100);
        assert_eq!(history[1].game_object_id, 1);
        assert!(history[0].timestamp >= history[1].timestamp);

        audio_log::clear_event_history();
        assert!(audio_log::get_ordered_event_history().is_empty());
    }
}

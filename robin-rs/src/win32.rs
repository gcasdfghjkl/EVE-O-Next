//! Minimal zero-dependency Win32 x64 FFI declarations and ABI structs.
//! Notice: d3d11.dll is intentionally NOT linked statically — it is loaded dynamically
//! at runtime via LoadLibraryW so the DLL loads cleanly even before DirectX is initialized.

#![allow(non_snake_case, non_camel_case_types, dead_code)]

use core::ffi::c_void;

pub type BOOL = i32;
pub type HANDLE = isize;
pub type HWND = isize;
pub type HMODULE = isize;
pub type HINSTANCE = isize;
pub type HRESULT = i32;
pub type DWORD = u32;
pub type UINT = u32;
pub type WPARAM = usize;
pub type LPARAM = isize;
pub type LRESULT = isize;
pub type ATOM = u16;
pub type PSID = *mut c_void;
pub type PSECURITY_DESCRIPTOR = *mut c_void;

pub const INVALID_HANDLE_VALUE: HANDLE = -1;
pub const FALSE: BOOL = 0;
pub const TRUE: BOOL = 1;

// Wait / synchronization
pub const WAIT_OBJECT_0: DWORD = 0x0000_0000;
pub const WAIT_TIMEOUT: DWORD = 0x0000_0102;
pub const INFINITE: DWORD = 0xFFFF_FFFF;

// Process / Timer / Token access rights
pub const SYNCHRONIZE: DWORD = 0x0010_0000;
pub const TIMER_MODIFY_STATE: DWORD = 0x0002;
pub const CREATE_WAITABLE_TIMER_HIGH_RESOLUTION: DWORD = 0x0000_0002;
pub const TOKEN_QUERY: DWORD = 0x0008;
pub const TOKEN_USER_INFO_CLASS: DWORD = 1;
pub const SDDL_REVISION_1: DWORD = 1;

// Virtual memory
pub const MEM_COMMIT: DWORD = 0x0000_1000;
pub const MEM_RESERVE: DWORD = 0x0000_2000;
pub const MEM_FREE: DWORD = 0x0001_0000;
pub const MEM_RELEASE: DWORD = 0x0000_8000;
pub const PAGE_READONLY: DWORD = 0x02;
pub const PAGE_READWRITE: DWORD = 0x04;
pub const PAGE_WRITECOPY: DWORD = 0x08;
pub const PAGE_EXECUTE_READ: DWORD = 0x20;
pub const PAGE_EXECUTE_READWRITE: DWORD = 0x40;
pub const PAGE_EXECUTE_WRITECOPY: DWORD = 0x80;
pub const PAGE_GUARD: DWORD = 0x100;

// Module lookup
pub const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: DWORD = 0x0000_0002;
pub const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: DWORD = 0x0000_0004;

// Named pipe constants
pub const PIPE_ACCESS_DUPLEX: DWORD = 0x0000_0003;
pub const FILE_FLAG_FIRST_PIPE_INSTANCE: DWORD = 0x0008_0000;
pub const FILE_FLAG_OVERLAPPED: DWORD = 0x4000_0000;
pub const PIPE_TYPE_BYTE: DWORD = 0x0000_0000;
pub const PIPE_READMODE_BYTE: DWORD = 0x0000_0000;
pub const PIPE_WAIT: DWORD = 0x0000_0000;

// Win32 error codes
pub const ERROR_BROKEN_PIPE: DWORD = 109;
pub const ERROR_PIPE_BUSY: DWORD = 231;
pub const ERROR_NO_DATA: DWORD = 232;
pub const ERROR_PIPE_NOT_CONNECTED: DWORD = 233;
pub const ERROR_PIPE_CONNECTED: DWORD = 535;
pub const ERROR_IO_PENDING: DWORD = 997;

// Window / WinEvent constants
pub const GW_OWNER: UINT = 4;
pub const GWL_EXSTYLE: i32 = -20;
pub const WS_EX_TOOLWINDOW: DWORD = 0x0000_0080;
pub const WS_OVERLAPPEDWINDOW: DWORD = 0x00CF_0000;
pub const EVENT_SYSTEM_FOREGROUND: DWORD = 0x0003;
pub const WINEVENT_OUTOFCONTEXT: DWORD = 0x0000;
pub const OBJID_WINDOW: i32 = 0;

// Exception / VEH constants
pub const STATUS_GUARD_PAGE_VIOLATION: DWORD = 0x8000_0001;
pub const STATUS_SINGLE_STEP: DWORD = 0x8000_0004;
pub const EXCEPTION_CONTINUE_EXECUTION: i32 = -1;
pub const EXCEPTION_CONTINUE_SEARCH: i32 = 0;

// DXGI / D3D11 constants
pub const D3D_DRIVER_TYPE_HARDWARE: u32 = 1;
pub const D3D_DRIVER_TYPE_WARP: u32 = 5;
pub const D3D11_SDK_VERSION: u32 = 7;
pub const DXGI_FORMAT_R8G8B8A8_UNORM: u32 = 28;
pub const DXGI_USAGE_RENDER_TARGET_OUTPUT: u32 = 0x0000_0020;
pub const DXGI_SWAP_EFFECT_DISCARD: u32 = 0;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GUID {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

#[repr(C)]
pub struct SECURITY_ATTRIBUTES {
    pub nLength: DWORD,
    pub lpSecurityDescriptor: PSECURITY_DESCRIPTOR,
    pub bInheritHandle: BOOL,
}

#[repr(C)]
pub struct OVERLAPPED {
    pub Internal: usize,
    pub InternalHigh: usize,
    pub Offset: DWORD,
    pub OffsetHigh: DWORD,
    pub hEvent: HANDLE,
}

#[repr(C)]
pub struct SID_AND_ATTRIBUTES {
    pub Sid: PSID,
    pub Attributes: DWORD,
}

#[repr(C)]
pub struct TOKEN_USER {
    pub User: SID_AND_ATTRIBUTES,
}

#[repr(C)]
pub struct SYSTEM_INFO {
    pub dwOemId: DWORD,
    pub dwPageSize: DWORD,
    pub lpMinimumApplicationAddress: *mut c_void,
    pub lpMaximumApplicationAddress: *mut c_void,
    pub dwActiveProcessorMask: usize,
    pub dwNumberOfProcessors: DWORD,
    pub dwProcessorType: DWORD,
    pub dwAllocationGranularity: DWORD,
    pub wProcessorLevel: u16,
    pub wProcessorRevision: u16,
}

#[repr(C)]
pub struct MEMORY_BASIC_INFORMATION {
    pub BaseAddress: *mut c_void,
    pub AllocationBase: *mut c_void,
    pub AllocationProtect: DWORD,
    pub PartitionId: u16,
    pub _pad0: u16,
    pub RegionSize: usize,
    pub State: DWORD,
    pub Protect: DWORD,
    pub Type: DWORD,
    pub _pad1: DWORD,
}

#[repr(C)]
pub struct EXCEPTION_RECORD {
    pub ExceptionCode: DWORD,
    pub ExceptionFlags: DWORD,
    pub ExceptionRecord: *mut EXCEPTION_RECORD,
    pub ExceptionAddress: *mut c_void,
    pub NumberParameters: DWORD,
    pub _pad: DWORD,
    pub ExceptionInformation: [usize; 15],
}

#[repr(C, align(16))]
pub struct CONTEXT64 {
    pub P1Home: u64,
    pub P2Home: u64,
    pub P3Home: u64,
    pub P4Home: u64,
    pub P5Home: u64,
    pub P6Home: u64,

    pub ContextFlags: u32,
    pub MxCsr: u32,

    pub SegCs: u16,
    pub SegDs: u16,
    pub SegEs: u16,
    pub SegFs: u16,
    pub SegGs: u16,
    pub SegSs: u16,
    pub EFlags: u32,

    pub Dr0: u64,
    pub Dr1: u64,
    pub Dr2: u64,
    pub Dr3: u64,
    pub Dr6: u64,
    pub Dr7: u64,

    pub Rax: u64,
    pub Rcx: u64,
    pub Rdx: u64,
    pub Rbx: u64,
    pub Rsp: u64,
    pub Rbp: u64,
    pub Rsi: u64,
    pub Rdi: u64,

    pub R8: u64,
    pub R9: u64,
    pub R10: u64,
    pub R11: u64,
    pub R12: u64,
    pub R13: u64,
    pub R14: u64,
    pub R15: u64,

    pub Rip: u64,

    pub VectorRegisterArea: [u8; 976],
}

#[repr(C)]
pub struct EXCEPTION_POINTERS {
    pub ExceptionRecord: *mut EXCEPTION_RECORD,
    pub ContextRecord: *mut CONTEXT64,
}

#[repr(C)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
pub struct MSG {
    pub hwnd: HWND,
    pub message: UINT,
    pub wParam: WPARAM,
    pub lParam: LPARAM,
    pub time: DWORD,
    pub pt: POINT,
    pub lPrivate: DWORD,
}

#[repr(C)]
pub struct WNDCLASSEXW {
    pub cbSize: UINT,
    pub style: UINT,
    pub lpfnWndProc: Option<unsafe extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT>,
    pub cbClsExtra: i32,
    pub cbWndExtra: i32,
    pub hInstance: HINSTANCE,
    pub hIcon: HANDLE,
    pub hCursor: HANDLE,
    pub hbrBackground: HANDLE,
    pub lpszMenuName: *const u16,
    pub lpszClassName: *const u16,
    pub hIconSm: HANDLE,
}

#[repr(C)]
pub struct DXGI_RATIONAL {
    pub Numerator: UINT,
    pub Denominator: UINT,
}

#[repr(C)]
pub struct DXGI_MODE_DESC {
    pub Width: UINT,
    pub Height: UINT,
    pub RefreshRate: DXGI_RATIONAL,
    pub Format: UINT,
    pub ScanlineOrdering: UINT,
    pub Scaling: UINT,
}

#[repr(C)]
pub struct DXGI_SAMPLE_DESC {
    pub Count: UINT,
    pub Quality: UINT,
}

#[repr(C)]
pub struct DXGI_SWAP_CHAIN_DESC {
    pub BufferDesc: DXGI_MODE_DESC,
    pub SampleDesc: DXGI_SAMPLE_DESC,
    pub BufferUsage: UINT,
    pub BufferCount: UINT,
    pub OutputWindow: HWND,
    pub Windowed: BOOL,
    pub SwapEffect: UINT,
    pub Flags: UINT,
}

pub type EnumWindowsProc = unsafe extern "system" fn(HWND, LPARAM) -> BOOL;
pub type WinEventProc = unsafe extern "system" fn(HANDLE, DWORD, HWND, i32, i32, DWORD, DWORD);
pub type VectoredExceptionHandler = unsafe extern "system" fn(*mut EXCEPTION_POINTERS) -> i32;

pub type D3D11CreateDeviceAndSwapChainFn = unsafe extern "system" fn(
    pAdapter: *mut c_void,
    DriverType: u32,
    Software: HMODULE,
    Flags: UINT,
    pFeatureLevels: *const u32,
    FeatureLevels: UINT,
    SDKVersion: UINT,
    pSwapChainDesc: *const DXGI_SWAP_CHAIN_DESC,
    ppSwapChain: *mut *mut c_void,
    ppDevice: *mut *mut c_void,
    pFeatureLevel: *mut u32,
    ppImmediateContext: *mut *mut c_void,
) -> HRESULT;

#[link(name = "kernel32")]
extern "system" {
    pub fn GetCurrentProcess() -> HANDLE;
    pub fn GetCurrentProcessId() -> DWORD;
    pub fn GetCurrentThreadId() -> DWORD;
    pub fn GetLastError() -> DWORD;
    pub fn CloseHandle(hObject: HANDLE) -> BOOL;
    pub fn LocalFree(hMem: *mut c_void) -> *mut c_void;
    pub fn Sleep(dwMilliseconds: DWORD);
    pub fn OpenProcess(dwDesiredAccess: DWORD, bInheritHandle: BOOL, dwProcessId: DWORD) -> HANDLE;

    pub fn QueryPerformanceCounter(lpPerformanceCount: *mut i64) -> BOOL;
    pub fn QueryPerformanceFrequency(lpFrequency: *mut i64) -> BOOL;
    pub fn GetSystemInfo(lpSystemInfo: *mut SYSTEM_INFO);

    pub fn LoadLibraryW(lpLibFileName: *const u16) -> HMODULE;
    pub fn GetModuleHandleW(lpModuleName: *const u16) -> HMODULE;
    pub fn GetModuleHandleExW(
        dwFlags: DWORD,
        lpModuleName: *const c_void,
        phModule: *mut HMODULE,
    ) -> BOOL;
    pub fn GetModuleFileNameW(hModule: HMODULE, lpFilename: *mut u16, nSize: DWORD) -> DWORD;
    pub fn GetProcAddress(hModule: HMODULE, lpProcName: *const u8) -> *mut c_void;

    pub fn VirtualAlloc(
        lpAddress: *mut c_void,
        dwSize: usize,
        flAllocationType: DWORD,
        flProtect: DWORD,
    ) -> *mut c_void;
    pub fn VirtualFree(lpAddress: *mut c_void, dwSize: usize, dwFreeType: DWORD) -> BOOL;
    pub fn FlushInstructionCache(
        hProcess: HANDLE,
        lpBaseAddress: *const c_void,
        dwSize: usize,
    ) -> BOOL;
    pub fn VirtualProtect(
        lpAddress: *mut c_void,
        dwSize: usize,
        flNewProtect: DWORD,
        lpflOldProtect: *mut DWORD,
    ) -> BOOL;
    pub fn VirtualQuery(
        lpAddress: *const c_void,
        lpBuffer: *mut MEMORY_BASIC_INFORMATION,
        dwLength: usize,
    ) -> usize;

    pub fn AddVectoredExceptionHandler(
        First: DWORD,
        Handler: Option<VectoredExceptionHandler>,
    ) -> *mut c_void;

    pub fn CreateWaitableTimerExW(
        lpTimerAttributes: *mut SECURITY_ATTRIBUTES,
        lpTimerName: *const u16,
        dwFlags: DWORD,
        dwDesiredAccess: DWORD,
    ) -> HANDLE;
    pub fn SetWaitableTimer(
        hTimer: HANDLE,
        lpDueTime: *const i64,
        lPeriod: i32,
        pfnCompletionRoutine: *mut c_void,
        lpArgToCompletionRoutine: *mut c_void,
        fResume: BOOL,
    ) -> BOOL;
    pub fn WaitForSingleObject(hHandle: HANDLE, dwMilliseconds: DWORD) -> DWORD;

    pub fn CreateEventW(
        lpEventAttributes: *mut SECURITY_ATTRIBUTES,
        bManualReset: BOOL,
        bInitialState: BOOL,
        lpName: *const u16,
    ) -> HANDLE;
    pub fn ResetEvent(hEvent: HANDLE) -> BOOL;

    pub fn CreateNamedPipeW(
        lpName: *const u16,
        dwOpenMode: DWORD,
        dwPipeMode: DWORD,
        nMaxInstances: DWORD,
        nOutBufferSize: DWORD,
        nInBufferSize: DWORD,
        nDefaultTimeOut: DWORD,
        lpSecurityAttributes: *const SECURITY_ATTRIBUTES,
    ) -> HANDLE;
    pub fn ConnectNamedPipe(hNamedPipe: HANDLE, lpOverlapped: *mut OVERLAPPED) -> BOOL;
    pub fn DisconnectNamedPipe(hNamedPipe: HANDLE) -> BOOL;
    pub fn ReadFile(
        hFile: HANDLE,
        lpBuffer: *mut c_void,
        nNumberOfBytesToRead: DWORD,
        lpNumberOfBytesRead: *mut DWORD,
        lpOverlapped: *mut OVERLAPPED,
    ) -> BOOL;
    pub fn WriteFile(
        hFile: HANDLE,
        lpBuffer: *const c_void,
        nNumberOfBytesToWrite: DWORD,
        lpNumberOfBytesWritten: *mut DWORD,
        lpOverlapped: *mut OVERLAPPED,
    ) -> BOOL;
    pub fn GetOverlappedResult(
        hFile: HANDLE,
        lpOverlapped: *mut OVERLAPPED,
        lpNumberOfBytesTransferred: *mut DWORD,
        bWait: BOOL,
    ) -> BOOL;
    pub fn CancelIoEx(hFile: HANDLE, lpOverlapped: *mut OVERLAPPED) -> BOOL;
}

#[link(name = "user32")]
extern "system" {
    pub fn EnumWindows(lpEnumFunc: EnumWindowsProc, lParam: LPARAM) -> BOOL;
    pub fn GetWindow(hWnd: HWND, uCmd: UINT) -> HWND;
    pub fn GetWindowLongW(hWnd: HWND, nIndex: i32) -> i32;
    pub fn GetWindowTextLengthW(hWnd: HWND) -> i32;
    pub fn GetWindowTextW(hWnd: HWND, lpString: *mut u16, nMaxCount: i32) -> i32;
    pub fn IsWindow(hWnd: HWND) -> BOOL;
    pub fn IsWindowVisible(hWnd: HWND) -> BOOL;
    pub fn GetForegroundWindow() -> HWND;
    pub fn GetWindowThreadProcessId(hWnd: HWND, lpdwProcessId: *mut DWORD) -> DWORD;
    pub fn AllowSetForegroundWindow(dwProcessId: DWORD) -> BOOL;

    pub fn SetWinEventHook(
        eventMin: DWORD,
        eventMax: DWORD,
        hmodWinEventProc: HMODULE,
        pfnWinEventProc: WinEventProc,
        idProcess: DWORD,
        idThread: DWORD,
        dwFlags: DWORD,
    ) -> HANDLE;
    pub fn UnhookWinEvent(hWinEventHook: HANDLE) -> BOOL;
    pub fn GetMessageW(
        lpMsg: *mut MSG,
        hWnd: HWND,
        wMsgFilterMin: UINT,
        wMsgFilterMax: UINT,
    ) -> BOOL;
    pub fn TranslateMessage(lpMsg: *const MSG) -> BOOL;
    pub fn DispatchMessageW(lpMsg: *const MSG) -> LRESULT;

    pub fn RegisterClassExW(lpWndClass: *const WNDCLASSEXW) -> ATOM;
    pub fn UnregisterClassW(lpClassName: *const u16, hInstance: HINSTANCE) -> BOOL;
    pub fn CreateWindowExW(
        dwExStyle: DWORD,
        lpClassName: *const u16,
        lpWindowName: *const u16,
        dwStyle: DWORD,
        X: i32,
        Y: i32,
        nWidth: i32,
        nHeight: i32,
        hWndParent: HWND,
        hMenu: HANDLE,
        hInstance: HINSTANCE,
        lpParam: *mut c_void,
    ) -> HWND;
    pub fn DestroyWindow(hWnd: HWND) -> BOOL;
    pub fn DefWindowProcW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
}

#[link(name = "advapi32")]
extern "system" {
    pub fn OpenProcessToken(
        ProcessHandle: HANDLE,
        DesiredAccess: DWORD,
        TokenHandle: *mut HANDLE,
    ) -> BOOL;
    pub fn GetTokenInformation(
        TokenHandle: HANDLE,
        TokenInformationClass: DWORD,
        TokenInformation: *mut c_void,
        TokenInformationLength: DWORD,
        ReturnLength: *mut DWORD,
    ) -> BOOL;
    pub fn ConvertSidToStringSidW(Sid: PSID, StringSid: *mut *mut u16) -> BOOL;
    pub fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        StringSecurityDescriptor: *const u16,
        StringSDRevision: DWORD,
        SecurityDescriptor: *mut PSECURITY_DESCRIPTOR,
        SecurityDescriptorSize: *mut DWORD,
    ) -> BOOL;
}

/// Encode a Rust string as a null-terminated UTF-16 buffer for Win32 `*W` APIs.
pub fn to_wide_null(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{offset_of, size_of};

    #[test]
    fn verify_x64_abi_layouts() {
        assert_eq!(size_of::<CONTEXT64>(), 1232);
        assert_eq!(offset_of!(CONTEXT64, ContextFlags), 0x30);
        assert_eq!(offset_of!(CONTEXT64, SegCs), 0x38);
        assert_eq!(offset_of!(CONTEXT64, EFlags), 0x44);
        assert_eq!(offset_of!(CONTEXT64, Dr0), 0x48);
        assert_eq!(offset_of!(CONTEXT64, Dr6), 0x68);
        assert_eq!(offset_of!(CONTEXT64, Dr7), 0x70);
        assert_eq!(offset_of!(CONTEXT64, Rax), 0x78);
        assert_eq!(offset_of!(CONTEXT64, Rcx), 0x80);
        assert_eq!(offset_of!(CONTEXT64, Rdx), 0x88);
        assert_eq!(offset_of!(CONTEXT64, Rsp), 0x98);
        assert_eq!(offset_of!(CONTEXT64, R8), 0xB8);
        assert_eq!(offset_of!(CONTEXT64, Rip), 0xF8);
        assert_eq!(offset_of!(CONTEXT64, VectorRegisterArea), 0x100);

        assert_eq!(size_of::<MEMORY_BASIC_INFORMATION>(), 48);
        assert_eq!(offset_of!(MEMORY_BASIC_INFORMATION, RegionSize), 0x18);
        assert_eq!(offset_of!(MEMORY_BASIC_INFORMATION, State), 0x20);
        assert_eq!(offset_of!(MEMORY_BASIC_INFORMATION, Protect), 0x24);

        assert_eq!(size_of::<EXCEPTION_RECORD>(), 152);
        assert_eq!(offset_of!(EXCEPTION_RECORD, NumberParameters), 0x18);
        assert_eq!(offset_of!(EXCEPTION_RECORD, ExceptionInformation), 0x20);
    }
}

; NASM 2.16, Microsoft x64 ABI. All procedures use one prologue so they can
; share the same Win64 unwind record. 32-byte home area, 8 extra arguments,
; 40 extra bytes at [rsp+96..135] for scratch or long calls (CreateFontW).
; rsp is aligned to 16 at every call.
bits 64
default rel
%macro proc64 1
    section .pdata rdata align=4
    dd %1 wrt ..imagebase, %1.endproc wrt ..imagebase, unwind wrt ..imagebase
    section .text
    align 16, db 0x90
    %1:
    push rbx
    push rbp
    push rsi
    push rdi
    push r12
    push r13
    push r14
    push r15
    sub rsp,136
%endmacro
%macro done 0
    add rsp,136
    pop r15
    pop r14
    pop r13
    pop r12
    pop rdi
    pop rsi
    pop rbp
    pop rbx
    ret
    .endproc:
%endmacro
section .xdata rdata align=4
unwind: db 1,19,10,0
        db 19,1
        dw 17
        db 12,0xf0,10,0xe0,8,0xd0,6,0xc0,4,0x70,3,0x60,2,0x50,1,0x30

%macro wstr 2
    %1: dw __utf16__(%2),0
%endmacro
%macro invalidate 0
    call repaintAll
%endmacro
%define COUNT 16
%define TITLE 128
%define GAP 10
%define BAR 22
; Right-aligned caption controls (shared by rendering and hit testing).
%define MORE_W 20
%define GRIP_W 44
%define SORT_W 34
%define MORE_MIN 192
%define SORT_MIN 160
%define CFG_BYTES (16+4*COUNT)
%define FLOAT_BYTES (4+12*COUNT)
%define WM_PAINT 0x0f
%define WM_CLOSE 0x10
%define WM_DESTROY 2
%define WM_ERASEBKGND 0x14
%define WM_TIMER 0x113
%define WM_KEYDOWN 0x100
%define WM_LBUTTONDOWN 0x201
%define WM_LBUTTONUP 0x202
%define WM_MOUSEMOVE 0x200
%define WM_RBUTTONDOWN 0x204
%define WM_RBUTTONUP 0x205
%define WM_MOUSEWHEEL 0x20a
%define WM_CAPTURECHANGED 0x215
%define WM_DISPLAYCHANGE 0x7e
%define WM_MOUSEHOVER 0x2a1
%define WM_MOUSELEAVE 0x2a3

; Records own DWM registrations. Sorting moves pointers, never copies a handle.
struc Tile
    .hwnd: resq 1
    .view: resq 1                  ; independent WS_POPUP, never a child
    .dwm: resq 1
    .pid: resd 1
    .seen: resd 1
    .hash: resd 1
    .rank: resd 1
    .x: resd 1
    .y: resd 1
    .free: resd 1                  ; detached from auto-grid
    .index: resd 1
    .sw: resd 1
    .sh: resd 1
    .name: resw TITLE
endstruc

extern ExitProcess,GetModuleHandleW,GetModuleFileNameW,GetCommandLineW
extern lstrcmpiW,lstrcmpW,lstrcpynW,CloseHandle,OpenProcess,QueryFullProcessImageNameW
extern CompareStringEx,SetCursor,GetMenuItemCount,GetMenuState
extern GetPrivateProfileStructW,WritePrivateProfileStructW
extern SetProcessDPIAware,RegisterClassExW,CreateWindowExW,DestroyWindow
extern LoadCursorW,GetMessageW,TranslateMessage,DispatchMessageW,DefWindowProcW
extern PostQuitMessage,SetTimer,KillTimer,SetWindowPos,ShowWindow,ShowWindowAsync
extern BeginPaint,EndPaint,InvalidateRect,GetGuiResources,GetCurrentProcess
extern EnumWindows,GetWindow,GetWindowLongW,GetWindowTextW,GetWindowThreadProcessId
extern IsWindowVisible,IsWindow,IsIconic,GetForegroundWindow,SetForegroundWindow
extern MonitorFromPoint,GetMonitorInfoW,GetWindowRect,GetCursorPos,UpdateWindow,GetStdHandle
extern CreatePopupMenu,AppendMenuW,TrackPopupMenu,DestroyMenu,TrackMouseEvent
extern StretchBlt
extern SetCapture,ReleaseCapture,SendMessageW,SetWindowTextW
extern DrawTextW,FillRect,GetStockObject,SelectObject,DeleteObject,SetBkMode
extern CreateFontW,SetTextColor,SetDCBrushColor,CreateCompatibleDC,DeleteDC
extern CreateDIBSection,BitBlt,StretchDIBits,GdiFlush
extern DwmRegisterThumbnail,DwmUnregisterThumbnail,DwmUpdateThumbnailProperties
extern DwmQueryThumbnailSourceSize,DwmSetWindowAttribute
extern CreateFileW,WriteFile

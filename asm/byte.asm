; EVE-O BYTE | an independent, no-CRT, Windows x64 experiment.
; Assemble with NASM, Intel syntax. See build.ps1. No shared EVE-O Next state.
%include "abi.inc"
global entry
section .rdata
wstr className, 'EveO.Byte.03'
wstr caption, 'EVE-O BYTE  /  x64 ASM'
wstr cmdDemo, '--demo'
wstr cmdTest, '--self-test'
wstr cmdShot, '--snapshot'
wstr cmdProbe, '--probe'
wstr exeName, 'exefile.exe'
wstr login, 'EVE'
wstr iniName, 'eve-o-byte.ini'
wstr iniSection, 'BYTE'
wstr iniKey, 'layout1'
wstr floatKey, 'floating1'
wstr demo0, 'Astra'
wstr demo1, 'Vesper'
wstr demo2, 'Nova'
wstr demo3, 'Echo'
wstr demo4, 'Lumen'
wstr demo5, 'Orion'
align 8
demoNames: dq demo0,demo1,demo2,demo3,demo4,demo5
section .data
align 8
settings:
winX: dd 48
winY: dd 56
zoom: dd 224
columns: dd 3
ranks: times COUNT dd 0
noPeek: dd 0
positions: times COUNT*3 dd 0
pressed: dd -1
hover: dd -1
section .bss align=8
instance: resq 1
panel: resq 1
wc: resb 80
msg: resb 48
ini: resw 1024
records: resb COUNT*Tile_size
deck: resq COUNT
active: resq 1
n: resd 1
sim: resd 1
pinned: resd 1
mode: resd 1                     ; 0: auto, 1: demo, 2: self-test, 3: snapshot, 4: probe
ticks: resd 1
changed: resd 1
moving: resd 1
dragging: resd 1
groupMove: resd 1
button: resd 1
menuOpen: resd 1
dragOrigin: resd 2
width: resd 1
height: resd 1
cellW: resd 1
cellH: resd 1
stepX: resd 1
stepY: resd 1
cols: resd 1
monitorInfo: resb 40
pathBuf: resw 1024
nameBuf: resw TITLE
properties: resb 48
resb (-($-$$)) & 7
peek: resq 1
peekTile: resq 1
peekDwm: resq 1

proc64 entry
    call SetProcessDPIAware
    call GetCommandLineW
    mov rsi,rax
    xor edx,edx
.skipExe:
    lodsw
    test ax,ax
    jz .configured
    cmp ax,34
    jne .space
    xor edx,1
.space:
    cmp ax,32
    ja .skipExe
    test edx,edx
    jnz .skipExe
.skipSpaces:
    cmp word [rsi],0
    je .configured
    cmp word [rsi],32
    ja .argument
    add rsi,2
    jmp .skipSpaces
.argument:
    ; Accept shell quoting and trailing whitespace without modifying the PEB.
    cmp word [rsi],34
    jne .copy
    add rsi,2
.copy:
    lea rdi,[nameBuf]
    mov ecx,TITLE-1
.char:
    lodsw
    cmp ax,32
    jbe .terminate
    cmp ax,34
    je .terminate
    stosw
    loop .char
.terminate:
    mov word [rdi],0
    lea rsi,[nameBuf]
.compare:
    mov rcx,rsi
    lea rdx,[cmdDemo]
    call lstrcmpiW
    test eax,eax
    jnz .tryTest
    mov dword [mode],1
    mov dword [pinned],1
    jmp .configured
.tryTest:
    mov rcx,rsi
    lea rdx,[cmdTest]
    call lstrcmpiW
    test eax,eax
    jnz .tryShot
    mov dword [mode],2
    jmp .configured
.tryShot:
    mov rcx,rsi
    lea rdx,[cmdShot]
    call lstrcmpiW
    test eax,eax
    jnz .tryProbe
    mov dword [mode],3
    mov dword [pinned],1
    jmp .configured
.tryProbe:
    mov rcx,rsi
    lea rdx,[cmdProbe]
    call lstrcmpiW
    test eax,eax
    jnz .configured
    mov dword [mode],4
.configured:
    cmp dword [mode],0
    jne .class
    call readLayout
.class:
    xor ecx,ecx
    call GetModuleHandleW
    mov [instance],rax
    mov [wc+24],rax
    mov dword [wc],80
    lea rax,[windowProc]
    mov [wc+8],rax
    lea rax,[className]
    mov [wc+64],rax
    xor ecx,ecx
    mov edx,32512
    call LoadCursorW
    mov [wc+40],rax
    lea rcx,[wc]
    call RegisterClassExW
    test ax,ax
    jz .failed
    mov ecx,0x80                    ; hidden controller: timer and shutdown only
    lea rdx,[className]
    lea r8,[caption]
    mov r9d,0x80000000               ; WS_POPUP, initially hidden
    mov eax,[winX]
    mov [rsp+32],eax
    mov eax,[winY]
    mov [rsp+40],eax
    mov qword [rsp+48],256
    mov qword [rsp+56],160
    mov qword [rsp+64],0
    mov qword [rsp+72],0
    mov rax,[instance]
    mov [rsp+80],rax
    mov qword [rsp+88],0
    call CreateWindowExW
    test rax,rax
    jz .failed
    mov [panel],rax
    call initGraphics
    cmp dword [mode],2
    je .selfTest
    call refresh
    cmp dword [mode],4
    je .probe
    cmp dword [mode],3
    je .snapshot
    mov rcx,[panel]
    mov edx,1
    mov r8d,250
    xor r9d,r9d
    call SetTimer
.loop:
    lea rcx,[msg]
    xor edx,edx
    xor r8d,r8d
    xor r9d,r9d
    call GetMessageW
    test eax,eax
    jle .quit
    lea rcx,[msg]
    call TranslateMessage
    lea rcx,[msg]
    call DispatchMessageW
    jmp .loop
.selfTest:
    call selfTest
    jmp .checked
.probe:
    call probe
    test eax,eax
    jnz .checked
    call reportCount
    jmp .checked
.snapshot:
    call snapshot
.checked:
    mov ebx,eax
    mov rcx,[panel]
    call DestroyWindow
    mov ecx,ebx
    call ExitProcess
.failed:
    mov ecx,1
    call ExitProcess
.quit:
    xor ecx,ecx
    call ExitProcess
    done

; Read the original grid preferences first, then the optional floating slots.
; Validate sizes before use. Monitor clamping happens in layout().
proc64 readLayout
    xor ecx,ecx
    lea rdx,[ini]
    mov r8d,1000
    call GetModuleFileNameW
    lea rsi,[ini]
    cmp eax,1000
    jae .disabled
.find:
    test eax,eax
    jz .disabled
    cmp word [rsi+rax*2-2],92
    je .found
    dec eax
    jmp .find
.found:
    lea rcx,[rsi+rax*2]
    lea rdx,[iniName]
    mov r8d,24
    call lstrcpynW
    lea rcx,[iniSection]
    lea rdx,[iniKey]
    lea r8,[pathBuf]
    mov r9d,CFG_BYTES
    mov [rsp+32],rsi
    call GetPrivateProfileStructW
    test eax,eax
    jz .out
    mov eax,[pathBuf+8]
    sub eax,160
    cmp eax,160
    ja .out
    test eax,31
    jnz .out
    mov eax,[pathBuf+12]
    dec eax
    cmp eax,5
    ja .out
    lea rdi,[settings]
    lea rsi,[pathBuf]
    mov ecx,CFG_BYTES/4
    rep movsd
    ; v0.1.0 sidecars lack this key. Their order, columns and anchor still load.
    lea rcx,[iniSection]
    lea rdx,[floatKey]
    lea r8,[pathBuf]
    mov r9d,FLOAT_BYTES
    lea rax,[ini]
    mov [rsp+32],rax
    call GetPrivateProfileStructW
    test eax,eax
    jz .out
    lea rdi,[noPeek]
    lea rsi,[pathBuf]
    mov ecx,FLOAT_BYTES/4
    rep movsd
    and dword [noPeek],1
    jmp .out
.disabled:
    mov word [ini],0
.out:
    done

proc64 saveLayout
    cmp dword [mode],0
    jne .out
    cmp word [ini],0
    je .out
    lea rcx,[iniSection]
    lea rdx,[iniKey]
    lea r8,[settings]
    mov r9d,CFG_BYTES
    lea rax,[ini]
    mov [rsp+32],rax
    call WritePrivateProfileStructW
    lea rcx,[iniSection]
    lea rdx,[floatKey]
    lea r8,[noPeek]
    mov r9d,FLOAT_BYTES
    lea rax,[ini]
    mov [rsp+32],rax
    call WritePrivateProfileStructW
.out:
    done

; Drop all compositor references before reusing storage or destroying the HWND.
proc64 clearDeck
    call closePeek
    lea rsi,[records]
    mov ebx,COUNT
.loop:
    mov rcx,rsi
    call releaseView
    add rsi,Tile_size
    dec ebx
    jnz .loop
    lea rdi,[records]
    xor eax,eax
    mov ecx,(COUNT*Tile_size+COUNT*8)/8
    rep stosq
    mov [n],eax
    mov [sim],eax
    mov [active],rax
    mov dword [changed],1
    done

proc64 demoDeck
    call clearDeck
    mov dword [sim],1
    mov dword [n],6
    lea rdi,[records]
    lea rsi,[deck]
    lea rbp,[demoNames]
    xor ebx,ebx
.loop:
    mov [rsi+rbx*8],rdi
    mov [rdi+Tile.rank],ebx
    lea rcx,[rdi+Tile.name]
    mov rdx,[rbp+rbx*8]
    mov r8d,TITLE
    call lstrcpynW
    add rdi,Tile_size
    inc ebx
    cmp ebx,6
    jb .loop
    mov rax,[deck]
    mov [active],rax
    done

; Discovery checks title first, then queries only the candidate's image name.
; Never attach to a game, inspect its memory or send it input.
proc64 visit
    mov rbx,rcx
    cmp dword [mode],2
    jne .real
    lea rsi,[fixtures]
    mov ecx,COUNT
.testOnly:
    cmp rbx,[rsi]
    je .title
    add rsi,8
    loop .testOnly
    jmp .next
.real:
    cmp rbx,[panel]
    je .next
    call IsWindowVisible
    test eax,eax
    jz .next
    mov rcx,rbx
    mov edx,4
    call GetWindow
    test rax,rax
    jnz .next
    mov rcx,rbx
    mov edx,-20
    call GetWindowLongW
    test eax,0x80
    jnz .next
.title:
    mov rcx,rbx
    lea rdx,[nameBuf]
    mov r8d,TITLE
    call GetWindowTextW
    cmp eax,3
    jb .next
    lea r12,[nameBuf]
    cmp eax,3
    jne .character
    mov rcx,r12
    lea rdx,[login]
    call lstrcmpiW
    test eax,eax
    jnz .next
    jmp .candidate
.character:
    cmp eax,6
    jbe .next
    mov rax,0x0020004500560045      ; L"EVE "
    cmp [r12],rax
    jne .next
    cmp dword [r12+8],0x0020002d
    jne .next
    add r12,12
.candidate:
    mov rcx,rbx
    lea rdx,[rsp+96]
    call GetWindowThreadProcessId
    test eax,eax
    jz .next
    mov r13d,[rsp+96]
    lea rdi,[records]
    xor esi,esi
    mov ebp,COUNT
.find:
    cmp [rdi+Tile.hwnd],rbx
    jne .vacant
    cmp [rdi+Tile.pid],r13d
    je .known
.vacant:
    cmp qword [rdi+Tile.hwnd],0
    jne .more
    test rsi,rsi
    cmovz rsi,rdi
.more:
    add rdi,Tile_size
    dec ebp
    jnz .find
    test rsi,rsi
    jz .next
    cmp dword [mode],2
    je .accepted
    mov ecx,0x1000                  ; PROCESS_QUERY_LIMITED_INFORMATION
    xor edx,edx
    mov r8d,r13d
    call OpenProcess
    test rax,rax
    jz .next
    mov r14,rax
    mov rcx,rax
    xor edx,edx
    lea r8,[pathBuf]
    mov dword [rsp+100],1024
    lea r9,[rsp+100]
    call QueryFullProcessImageNameW
    mov ebp,eax
    mov rcx,r14
    call CloseHandle
    test ebp,ebp
    jz .next
    mov eax,[rsp+100]
    lea rcx,[pathBuf]
.basename:
    test eax,eax
    jz .next
    cmp word [rcx+rax*2-2],92
    je .verify
    dec eax
    jmp .basename
.verify:
    lea rcx,[rcx+rax*2]
    lea rdx,[exeName]
    call lstrcmpiW
    test eax,eax
    jnz .next
.accepted:
    cmp dword [sim],0
    je .add
    call clearDeck
.add:
    mov rdi,rsi
    mov [rdi+Tile.hwnd],rbx
    mov [rdi+Tile.pid],r13d
    lea rsi,[deck]
    mov eax,[n]
    mov [rsi+rax*8],rdi
    inc dword [n]
    jmp .rename
.known:
    lea rcx,[rdi+Tile.name]
    mov rdx,r12
    call lstrcmpW
    test eax,eax
    jz .seen
.rename:
    call closePeek
    lea rcx,[rdi+Tile.name]
    mov rdx,r12
    mov r8d,TITLE
    call lstrcpynW
    mov eax,5381
.hash:
    movzx edx,word [r12]
    test edx,edx
    jz .rank
    imul eax,33
    xor eax,edx
    add r12,2
    jmp .hash
.rank:
    ; Zero means an unused slot. Keep the low bit: adjacent numbered pilots
    ; (e.g. Wing 2 / Wing 3) would otherwise share the same fingerprint.
    test eax,eax
    jnz .nonzero
    inc eax
.nonzero:
    mov [rdi+Tile.hash],eax
    mov rcx,rdi
    call restorePosition
    mov eax,[rdi+Tile.hash]
    lea rsi,[ranks]
    xor ecx,ecx
.lookup:
    cmp [rsi+rcx*4],eax
    je .ranked
    inc ecx
    cmp ecx,COUNT
    jb .lookup
.ranked:
    mov [rdi+Tile.rank],ecx
    mov dword [changed],1
.seen:
    mov dword [rdi+Tile.seen],1
.next:
    mov eax,1
    done

proc64 refresh
    mov dword [changed],0
    cmp dword [pinned],0
    jne .demo
    lea rsi,[records]
    mov ecx,COUNT
.reset:
    mov dword [rsi+Tile.seen],0
    add rsi,Tile_size
    loop .reset
    lea rcx,[visit]
    xor edx,edx
    call EnumWindows
    cmp dword [sim],0
    jne .out
    lea rsi,[deck]
    xor ebx,ebx
    xor ebp,ebp
.compact:
    cmp ebx,[n]
    jae .compacted
    mov rdi,[rsi+rbx*8]
    inc ebx
    cmp dword [rdi+Tile.seen],0
    jne .keep
    mov rcx,rdi
    call releaseView
    mov ecx,Tile_size/8
    xor eax,eax
    rep stosq
    mov dword [changed],1
    jmp .compact
.keep:
    mov [rsi+rbp*8],rdi
    inc ebp
    jmp .compact
.compacted:
    mov [n],ebp
    test ebp,ebp
    jnz .live
.demo:
    cmp dword [sim],0
    jne .out
    call demoDeck
    jmp .layout
.live:
    cmp dword [changed],0
    je .props
    ; Stable insertion sort: enumeration / foreground changes cannot reshuffle.
    mov ebx,1
.sort:
    cmp ebx,ebp
    jae .layout
    mov rdi,[rsi+rbx*8]
    mov eax,[rdi+Tile.rank]
    mov ecx,ebx
.shift:
    test ecx,ecx
    jz .insert
    mov rdx,[rsi+rcx*8-8]
    cmp [rdx+Tile.rank],eax
    jbe .insert
    mov [rsi+rcx*8],rdx
    dec ecx
    jmp .shift
.insert:
    mov [rsi+rcx*8],rdi
    inc ebx
    jmp .sort
.layout:
    call layout
    jmp .out
.props:
    call updatePreviews
.out:
    done

%include "floating.inc"
%include "layout.inc"
%include "order.inc"
%include "input.inc"
%include "paint.inc"
%include "check.inc"

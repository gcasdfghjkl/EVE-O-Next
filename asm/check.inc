; Headless diagnostics. --self-test only accepts our synthetic source HWNDs;
; --snapshot only paints the six fictional demo pilots. Neither touches INI.
section .rdata
wstr staticClass, 'STATIC'
wstr testName, 'EVE - BYTE 0'
wstr testTen, 'EVE - BYTE 10'
wstr renameTo, 'EVE - Pilot 新'
wstr newTitle, 'Pilot 新'
wstr screenshot, 'byte-demo.bmp'
section .data
bmpHeader: db 'BM'
           dd 0,0,54
report: db 'BYTE topmost DWM windows: '
digits: db '00',13,10
reportLen equ $-report
section .bss
resb (-($-$$)) & 7
fixtures: resq COUNT
beforeDrag: resq COUNT

; Optional stdout for a redirected --probe. Never log character names.
proc64 reportCount
    mov eax,[n]
    xor edx,edx
    mov ecx,10
    div ecx
    add al,'0'
    add dl,'0'
    mov [digits],al
    mov [digits+1],dl
    mov ecx,-11
    call GetStdHandle
    test rax,rax
    jz .out
    cmp rax,-1
    je .out
    mov rcx,rax
    lea rdx,[report]
    mov r8d,reportLen
    lea r9,[rsp+96]
    mov qword [rsp+32],0
    call WriteFile
.out:
    xor eax,eax
    done

; Read-only live smoke test: no foreground change, screenshot or title output.
proc64 probe
    mov eax,30
    cmp dword [sim],0
    jne .out
    mov rcx,[panel]
    call IsWindowVisible
    test eax,eax
    jnz .fail
    mov eax,31
    lea rsi,[deck]
    xor ebx,ebx
.check:
    mov rdi,[rsi+rbx*8]
    cmp qword [rdi+Tile.dwm],0
    je .fail
    cmp dword [rdi+Tile.sw],0
    jle .fail
    mov rbp,[rdi+Tile.view]
    cmp rbp,[panel]
    je .fail
    mov rcx,rbp
    call IsWindow
    test eax,eax
    jz .fail
    mov rcx,rbp
    mov edx,4
    call GetWindow
    test rax,rax
    jnz .fail
    mov rcx,rbp
    mov edx,-20
    call GetWindowLongW
    and eax,0x88
    cmp eax,0x88
    jne .fail
    mov rcx,rbp
    mov edx,-16
    call GetWindowLongW
    and eax,0xc0c00000
    cmp eax,0x80000000             ; POPUP, no CHILD, no CAPTION
    jne .fail
    xor ecx,ecx
.earlier:
    cmp ecx,ebx
    jae .unique
    mov rdx,[rsi+rcx*8]
    cmp rbp,[rdx+Tile.view]
    je .fail
    inc ecx
    jmp .earlier
.unique:
    inc ebx
    cmp ebx,[n]
    jb .check
    xor eax,eax
    jmp .out
.fail:
    mov eax,31
.out:
    done

proc64 selfTest
    lea rsi,[fixtures]
    xor ebx,ebx
    mov r12d,11
.create:
    lea rcx,[nameBuf]
    lea rdx,[testName]
    test ebx,ebx
    jnz .named
    lea rdx,[testTen]
.named:
    mov r8d,TITLE
    call lstrcpynW
    add [nameBuf+22],bx
    xor ecx,ecx
    lea rdx,[staticClass]
    lea r8,[nameBuf]
    mov r9d,0x80000000
    mov qword [rsp+32],-24000
    mov qword [rsp+40],-24000
    mov qword [rsp+48],640
    mov qword [rsp+56],360
    mov qword [rsp+64],0
    mov qword [rsp+72],0
    mov rax,[instance]
    mov [rsp+80],rax
    mov qword [rsp+88],0
    call CreateWindowExW
    test rax,rax
    jz .cleanup
    mov [rsi+rbx*8],rax
    inc ebx
    cmp ebx,7
    jb .create
    call refresh
    inc r12d                       ; 12: discovery
    cmp dword [n],7
    jne .cleanup
    inc r12d                       ; 13: DWM registration + size + update
    call probe
    test eax,eax
    jnz .cleanup
    call visibleTest
    test eax,eax
    jz .cleanup
    mov rcx,[deck]
    mov rcx,[rcx+Tile.view]
    mov edx,WM_MOUSEHOVER
    xor r8d,r8d
    xor r9d,r9d
    call SendMessageW
    cmp qword [peekDwm],0
    je .cleanup
    mov r13,[peek]
    mov rcx,[deck]
    mov rcx,[rcx+Tile.view]
    mov edx,WM_MOUSELEAVE
    xor r8d,r8d
    xor r9d,r9d
    call SendMessageW
    mov rcx,r13
    call IsWindow
    test eax,eax
    jnz .cleanup
    lea rbp,[deck]
    xor ebx,ebx
.check:
    mov rdi,[rbp+rbx*8]
    cmp qword [rdi+Tile.dwm],0
    je .cleanup
    cmp dword [rdi+Tile.sw],0
    jle .cleanup
    mov eax,[rdi+Tile.hash]
    xor ecx,ecx
.previous:
    cmp ecx,ebx
    jae .unique
    mov rdx,[rbp+rcx*8]
    cmp eax,[rdx+Tile.hash]
    je .cleanup
    inc ecx
    jmp .previous
.unique:
    inc ebx
    cmp ebx,7
    jb .check
    call testOrder
    test eax,eax
    jnz .specific
    call testGrip
    test eax,eax
    jnz .specific
    inc r12d                       ; 14: render, then drag 1 -> 5 via WndProc
    call render
    test eax,eax
    jz .cleanup
    mov r14,[deck]
    mov r15,[deck+8]
    mov rcx,r14
    mov edx,WM_LBUTTONDOWN
    call fixtureMouse
    mov rcx,[deck+32]
    mov edx,WM_MOUSEMOVE
    call fixtureMouse
    cmp dword [hover],4
    jne .cleanup
    mov rcx,[deck+32]
    mov edx,WM_LBUTTONUP
    call fixtureMouse
    cmp [deck+32],r14
    jne .cleanup
    cmp [deck],r15
    jne .cleanup
    call refresh
    cmp [deck+32],r14
    jne .cleanup
    inc r12d                       ; 15: Unicode, same HWND, different pilot
    mov rcx,[r14+Tile.hwnd]
    lea rdx,[renameTo]
    call SetWindowTextW
    call refresh
    lea rcx,[r14+Tile.name]
    lea rdx,[newTitle]
    call lstrcmpW
    test eax,eax
    jne .cleanup
    inc r12d                       ; 16: remove one source and release its DWM handle
    mov rcx,[rsi+48]
    xor ebx,ebx
.locate:
    mov rdi,[rbp+rbx*8]
    cmp [rdi+Tile.hwnd],rcx
    je .remove
    inc ebx
    cmp ebx,[n]
    jb .locate
    jmp .cleanup
.remove:
    mov r13,[rdi+Tile.view]
    ; Park another pilot off grid; its exact desktop slot must survive a
    ; neighbor's removal, a refresh and full record destruction/recreation.
    mov r14,[deck]
    cmp r14,rdi
    cmove r14,[deck+8]
    mov dword [r14+Tile.free],1
    add dword [r14+Tile.x],5
    add dword [r14+Tile.y],6
    mov r15,[r14+Tile.x]
    call rememberPositions
    mov rcx,[rsi+48]
    call DestroyWindow
    mov qword [rsi+48],0
    call refresh
    mov rcx,r13
    call IsWindow
    test eax,eax
    jnz .cleanup
    cmp dword [n],6
    jne .cleanup
    cmp dword [sim],0
    jne .cleanup
    cmp [r14+Tile.x],r15
    jne .cleanup
    mov r14,[r14+Tile.hwnd]
    mov dword [columns],3
    mov dword [zoom],224
    call layout
    inc r12d                       ; 17: cached rank after full rediscovery
    mov r13,[deck]
    mov r13,[r13+Tile.hwnd]
    call clearDeck
    call refresh
    mov rax,[deck]
    cmp [rax+Tile.hwnd],r13
    jne .cleanup
    xor ebx,ebx
.restored:
    mov rdi,[rbp+rbx*8]
    cmp [rdi+Tile.hwnd],r14
    je .checkSlot
    inc ebx
    cmp ebx,[n]
    jb .restored
    jmp .cleanup
.checkSlot:
    cmp [rdi+Tile.x],r15
    jne .cleanup
    inc r12d                       ; 18: demo transition, no DWM handles
    mov dword [pinned],1
    call refresh
    cmp dword [sim],1
    jne .cleanup
    lea rdi,[records]
    mov ecx,COUNT
.noDwm:
    cmp qword [rdi+Tile.dwm],0
    jne .cleanup
    add rdi,Tile_size
    loop .noDwm
    call render
    test eax,eax
    jz .cleanup
    inc r12d                       ; 19: simulated click, right drag, wheel
    mov rcx,[deck+16]
    mov edx,WM_LBUTTONDOWN
    call fixtureMouse
    mov rcx,[deck+16]
    mov edx,WM_LBUTTONUP
    call fixtureMouse
    mov rax,[deck+16]
    cmp [active],rax
    jne .cleanup
    call testMoving
    test eax,eax
    jz .cleanup
    mov rcx,[deck]
    mov rcx,[rcx+Tile.view]
    mov edx,WM_MOUSEWHEEL
    mov r8d,0xff880000
    xor r9d,r9d
    call SendMessageW
    cmp dword [zoom],192
    jne .cleanup
    inc r12d                       ; 20: repeat resize/paint, no GDI growth
    call GdiFlush
    call GetCurrentProcess
    mov rcx,rax
    xor edx,edx
    call GetGuiResources
    mov r13d,eax
    mov ebx,40
.stress:
    xor dword [zoom],32            ; 192 <-> 224
    inc dword [ticks]
    call layout
    call render
    test eax,eax
    jz .cleanup
    dec ebx
    jnz .stress
    call GdiFlush
    call GetCurrentProcess
    mov rcx,rax
    xor edx,edx
    call GetGuiResources
    cmp eax,r13d
    ja .cleanup
    mov dword [pinned],0
    call refresh
    cmp dword [sim],0
    jne .cleanup
    xor r12d,r12d
    jmp .cleanup
.specific:
    mov r12d,eax
.cleanup:
    call clearDeck
    mov ebx,COUNT
.close:
    mov rcx,[rsi]
    test rcx,rcx
    jz .next
    call DestroyWindow
.next:
    add rsi,8
    dec ebx
    jnz .close
    mov eax,r12d
    done

; Test actual HMENU state, every order command, stable slots and a pilot
; rejoining after the remaining six have been rearranged.
proc64 testOrder
    mov r12d,22
    xor ecx,ecx
    call orderMenu
    test rax,rax
    jz .out
    mov rbx,rax
    mov rcx,rax
    call GetMenuItemCount
    cmp eax,16
    jne .free
    mov rcx,rbx
    mov edx,CMD_UP
    xor r8d,r8d
    call GetMenuState
    cmp eax,1
    jne .free
    mov rcx,rbx
    mov edx,CMD_SLOT
    xor r8d,r8d
    call GetMenuState
    cmp eax,8
    jne .free
    inc r12d
.free:
    mov rcx,rbx
    call DestroyMenu
    cmp r12d,22
    je .out
    ; A nominal string comparison would put BYTE 10 ahead of BYTE 2.
    xor ecx,ecx
    mov edx,CMD_ASC
    call applyOrder
    mov rsi,[deck+48]
    mov rax,[fixtures]
    cmp [rsi+Tile.hwnd],rax
    jne .out
    mov rdi,[deck]
    mov rax,[fixtures+8]
    cmp [rdi+Tile.hwnd],rax
    jne .out
    mov dword [rdi+Tile.free],1
    add dword [rdi+Tile.x],4
    mov r14,[rdi+Tile.x]
    mov r15,[rsi+Tile.dwm]
    xor ecx,ecx
    mov edx,CMD_DESC
    call applyOrder
    cmp [deck],rsi
    jne .out
    cmp [rsi+Tile.x],r14
    jne .out
    cmp [rsi+Tile.dwm],r15
    jne .out
    cmp dword [rsi+Tile.free],1
    jne .out
    mov dword [rsi+Tile.free],0
    mov ecx,6
    mov edx,CMD_FIRST
    call applyOrder
    cmp [deck],rdi
    jne .out
    xor ecx,ecx
    mov edx,CMD_DOWN
    call applyOrder
    cmp [deck+8],rdi
    jne .out
    mov ecx,1
    mov edx,CMD_UP
    call applyOrder
    cmp [deck],rdi
    jne .out
    xor ecx,ecx
    mov edx,CMD_LAST
    call applyOrder
    cmp [deck+48],rdi
    jne .out
    mov ecx,6
    mov edx,CMD_SLOT+2
    call applyOrder
    cmp [deck+16],rdi
    jne .out
    inc r12d
    xor esi,esi
    xchg rsi,[fixtures+8]
    call refresh
    cmp dword [n],6
    jne .restore
    xor ecx,ecx
    mov edx,CMD_ASC
    call applyOrder
    inc r12d
.restore:
    mov [fixtures+8],rsi
    call clearDeck
    call refresh
    cmp r12d,24
    je .out
    dec r12d
    cmp dword [n],7
    jne .out
    mov rax,[deck+16]
    cmp [rax+Tile.hwnd],rsi
    jne .out
    mov rax,[deck]
    mov rcx,[fixtures+16]
    cmp [rax+Tile.hwnd],rcx
    jne .out
    call probe
    mov r12d,eax
.out:
    mov eax,r12d
    done

; Start with one detached tile 8px left of the rest. A 12px drag past the
; work area must move *every* HWND by 8px, even on a fast button-up.
proc64 testGrip
    mov r12d,25
    mov r14,[winX]
    mov ecx,[winX]
    mov edx,[winY]
    call workArea
    mov eax,[monitorInfo+20]
    add eax,16
    mov [winX],eax
    call layout
    mov rdi,[deck]
    sub dword [rdi+Tile.x],8
    mov dword [rdi+Tile.free],1
    call layout
    lea rsi,[deck]
    lea rbp,[beforeDrag]
    xor ebx,ebx
.cache:
    mov rax,[rsi+rbx*8]
    mov rax,[rax+Tile.x]
    mov [rbp+rbx*8],rax
    inc ebx
    cmp ebx,[n]
    jb .cache
    mov r13d,[cellH]
    add r13d,12
    shl r13d,16
    mov r13w,12
    mov ecx,r13d
    call captionHit
    cmp eax,1
    jne .out
    mov ax,[cellW]
    cmp ax,MORE_MIN
    jb .compact
    sub ax,MORE_W
.compact:
    sub ax,GRIP_W/2
    mov r13w,ax
    mov r15,[deck+24]
    mov rcx,[r15+Tile.view]
    mov edx,WM_LBUTTONDOWN
    mov r8d,1
    mov r9d,r13d
    call SendMessageW
    cmp dword [groupMove],1
    jne .out
    mov rcx,[r15+Tile.view]
    mov edx,WM_LBUTTONUP
    xor r8d,r8d
    lea r9d,[r13-12]
    call SendMessageW
    cmp dword [pressed],-1
    jne .out
    cmp [deck+24],r15
    jne .out
    xor ebx,ebx
.verify:
    mov rax,[rsi+rbx*8]
    mov rcx,[rax+Tile.view]
    lea rdx,[rsp+96]
    call GetWindowRect
    test eax,eax
    jz .out
    mov eax,[rbp+rbx*8]
    sub eax,8
    cmp [rsp+96],eax
    jne .out
    mov eax,[rbp+rbx*8+4]
    cmp [rsp+100],eax
    jne .out
    inc ebx
    cmp ebx,[n]
    jb .verify
    mov dword [rdi+Tile.free],0
    mov [winX],r14
    call layout
    call rememberPositions
    xor r12d,r12d
.out:
    mov eax,r12d
    done

proc64 fixtureMouse
    mov rax,rcx
    cmp dword [pressed],0
    jl .point
    mov r8d,[pressed]
    lea rax,[deck]
    mov rax,[rax+r8*8]
.point:
    mov r9d,[rcx+Tile.y]
    sub r9d,[rax+Tile.y]
    add r9d,10
    shl r9d,16
    mov r8d,[rcx+Tile.x]
    sub r8d,[rax+Tile.x]
    add r8d,10
    mov r9w,r8w
    mov rcx,[rax+Tile.view]
    mov r8d,1
    call SendMessageW
    done

; Verify OS window coordinates, not just the cached point. Move the first
; window alone then Shift-drag every view; the second must only move once.
proc64 testMoving
    mov rsi,[deck]
    mov rdi,[deck+8]
    mov r12,[rsi+Tile.x]
    mov r13,[rdi+Tile.x]
    mov r14d,[rsi+Tile.y]
    mov r15d,[rdi+Tile.y]
    mov ebx,2
.press:
    mov rcx,[rsi+Tile.view]
    mov edx,WM_RBUTTONDOWN
    mov r8d,ebx
    mov r9d,0x000a000a
    call SendMessageW
    mov rcx,[rsi+Tile.view]
    mov edx,WM_MOUSEMOVE
    mov r8d,ebx
    mov r9d,0x0010000f
    call SendMessageW
    mov rcx,[rsi+Tile.view]
    mov edx,WM_RBUTTONUP
    xor r8d,r8d
    mov r9d,0x000a000a
    call SendMessageW
    cmp dword [moving],0
    jne .fail
    add r12d,5
    add r14d,6
    ; Derive Y independently so signed X cannot carry into the next DWORD.
    mov rcx,[rsi+Tile.view]
    lea rdx,[rsp+96]
    call GetWindowRect
    cmp [rsp+96],r12d
    jne .fail
    cmp [rsp+100],r14d
    jne .fail
    mov rcx,[rdi+Tile.view]
    lea rdx,[rsp+96]
    call GetWindowRect
    cmp [rsp+96],r13d
    jne .fail
    cmp [rsp+100],r15d
    jne .fail
    cmp ebx,6
    je .ok
    mov ebx,6
    add r13d,5
    add r15d,6
    jmp .press
.ok:
    mov eax,1
    jmp .out
.fail:
    xor eax,eax
.out:
    done

; Exercise real SW_SHOWNOACTIVATE/WM_PAINT using only the synthetic views
; outside the desktop. All seven must be visible concurrently, no panel.
proc64 visibleTest
    lea rsi,[deck]
    xor ebx,ebx
.show:
    mov rdi,[rsi+rbx*8]
    mov rdi,[rdi+Tile.view]
    mov rcx,rdi
    xor edx,edx
    mov r8d,-28000
    mov r9d,-28000
    mov qword [rsp+32],0
    mov qword [rsp+40],0
    mov qword [rsp+48],0x15
    call SetWindowPos
    mov rcx,rdi
    mov edx,4
    call ShowWindow
    mov rcx,rdi
    call UpdateWindow
    inc ebx
    cmp ebx,[n]
    jb .show
    mov rcx,[panel]
    call IsWindowVisible
    test eax,eax
    jnz .fail
    xor ebx,ebx
.verify:
    mov rdi,[rsi+rbx*8]
    mov rcx,[rdi+Tile.view]
    call IsWindowVisible
    test eax,eax
    jz .fail
    inc ebx
    cmp ebx,[n]
    jb .verify
    xor ebx,ebx
.hide:
    mov rdi,[rsi+rbx*8]
    mov rcx,[rdi+Tile.view]
    xor edx,edx
    call ShowWindow
    inc ebx
    cmp ebx,[n]
    jb .hide
    call layout
    mov eax,1
    jmp .out
.fail:
    xor eax,eax
.out:
    done

proc64 snapshot
    mov ebx,21
    call render
    test eax,eax
    jz .out
    call GdiFlush
    lea rcx,[screenshot]
    mov edx,0x40000000
    xor r8d,r8d
    xor r9d,r9d
    mov qword [rsp+32],2             ; CREATE_ALWAYS in the working directory
    mov qword [rsp+40],128
    mov qword [rsp+48],0
    call CreateFileW
    cmp rax,-1
    je .out
    mov rdi,rax
    mov esi,[width]
    imul esi,[height]
    shl esi,2
    lea eax,[rsi+54]
    mov [bmpHeader+2],eax
    mov rcx,rdi
    lea rdx,[bmpHeader]
    mov r8d,14
    lea r9,[rsp+96]
    mov qword [rsp+32],0
    call WriteFile
    test eax,eax
    jz .close
    mov rcx,rdi
    lea rdx,[bmi]
    mov r8d,40
    lea r9,[rsp+96]
    mov qword [rsp+32],0
    call WriteFile
    test eax,eax
    jz .close
    mov rcx,rdi
    mov rdx,[bitsPtr]
    mov r8d,esi
    lea r9,[rsp+96]
    mov qword [rsp+32],0
    call WriteFile
    test eax,eax
    jz .close
    xor ebx,ebx
.close:
    mov rcx,rdi
    call CloseHandle
.out:
    mov eax,ebx
    done

; A view is an unowned top-level popup with its own compositor registration.
; The controller HWND is never shown, even when no game is running.
proc64 createView
    ; ecx = extended style
    lea rdx,[className]
    lea r8,[caption]
    mov r9d,0x80000000               ; WS_POPUP
    mov qword [rsp+32],0
    mov qword [rsp+40],0
    mov qword [rsp+48],1
    mov qword [rsp+56],1
    mov qword [rsp+64],0
    mov qword [rsp+72],0
    mov rax,[instance]
    mov [rsp+80],rax
    mov qword [rsp+88],0
    call CreateWindowExW
    mov rbx,rax
    test rax,rax
    jz .out
    mov rcx,rax
    mov edx,33                       ; preserve the two-pixel frame on Windows 11
    mov dword [rsp+96],1             ; DWMWCP_DONOTROUND
    lea r8,[rsp+96]
    mov r9d,4
    call DwmSetWindowAttribute
.out:
    mov rax,rbx
    done

proc64 releaseView
    mov rbx,rcx
    cmp rbx,[peekTile]
    jne .detach
    call closePeek
.detach:
    xor ecx,ecx
    xchg rcx,[rbx+Tile.dwm]
    test rcx,rcx
    jz .window
    call DwmUnregisterThumbnail
.window:
    xor ecx,ecx
    xchg rcx,[rbx+Tile.view]
    test rcx,rcx
    jz .out
    call DestroyWindow
.out:
    done

proc64 repaintAll
    lea rsi,[deck]
    xor ebx,ebx
.loop:
    cmp ebx,[n]
    jae .peek
    mov rdi,[rsi+rbx*8]
    inc ebx
    mov rcx,[rdi+Tile.view]
    test rcx,rcx
    jz .loop
    xor edx,edx
    xor r8d,r8d
    call InvalidateRect
    jmp .loop
.peek:
    mov rcx,[peek]
    test rcx,rcx
    jz .out
    xor edx,edx
    xor r8d,r8d
    call InvalidateRect
.out:
    done

; rcx: tile. Persist detached coordinates by pilot, not enumeration index.
proc64 restorePosition
    mov dword [rcx+Tile.free],0
    mov edx,[rcx+Tile.hash]
    lea rsi,[positions]
    mov eax,COUNT
.loop:
    cmp edx,[rsi]
    je .found
    add rsi,12
    dec eax
    jnz .loop
    jmp .out
.found:
    mov rax,[rsi+4]
    mov [rcx+Tile.x],rax
    mov dword [rcx+Tile.free],1
.out:
    done

proc64 rememberPositions
    cmp dword [sim],0
    jne .out
    ; Remove stale keys for online pilots first. Retain offline positions
    ; after the current set, subject to the fixed 16-entry limit.
    lea rsi,[positions]
    lea rdi,[pathBuf]
    mov ebx,COUNT
.loop:
    mov eax,[rsi]
    test eax,eax
    jz .next
    lea rdx,[deck]
    mov ecx,[n]
.match:
    mov r8,[rdx]
    cmp eax,[r8+Tile.hash]
    je .next
    add rdx,8
    loop .match
    mov [rdi],eax
    mov rax,[rsi+4]
    mov [rdi+4],rax
    add rdi,12
.next:
    add rsi,12
    dec ebx
    jnz .loop
    mov rbp,rdi
    lea rdi,[positions]
    mov ecx,COUNT*3
    xor eax,eax
    rep stosd
    mov rbx,rdi
    lea rdi,[positions]
    lea rsi,[deck]
    mov ecx,[n]
.online:
    lodsq
    cmp dword [rax+Tile.free],0
    je .skip
    mov edx,[rax+Tile.hash]
    mov [rdi],edx
    mov rdx,[rax+Tile.x]
    mov [rdi+4],rdx
    add rdi,12
.skip:
    loop .online
    lea rsi,[pathBuf]
.offline:
    cmp rdi,rbx
    jae .out
    cmp rsi,rbp
    jae .out
    movsd
    movsq
    jmp .offline
.out:
    done

; Select a monitor by a signed desktop POINT, including negative coordinates.
proc64 workArea
    shl rdx,32
    mov ecx,ecx
    or rcx,rdx
    mov edx,2
    call MonitorFromPoint
    mov rcx,rax
    lea rdx,[monitorInfo]
    mov dword [rdx],40
    call GetMonitorInfoW
    done

; ecx/edx = size, r8d/r9d = top-left in/out. Only clamp at drop/layout.
proc64 clampView
    mov ebx,ecx
    mov ebp,edx
    mov esi,r8d
    mov edi,r9d
    shr ecx,1
    shr edx,1
    add ecx,esi
    add edx,edi
    call workArea
    mov r8d,[monitorInfo+28]
    sub r8d,ebx
    cmp r8d,esi
    cmovg r8d,esi
    cmp r8d,[monitorInfo+20]
    cmovl r8d,[monitorInfo+20]
    mov r9d,[monitorInfo+32]
    sub r9d,ebp
    cmp r9d,edi
    cmovg r9d,edi
    cmp r9d,[monitorInfo+24]
    cmovl r9d,[monitorInfo+24]
    done

; Find one translation satisfying the work-area limits of the whole grid
; AND every detached window. Clipping them separately would change spacing
; at a screen edge. If no common delta exists, use normal per-view recovery.
proc64 fitGroup
    mov r12d,0x80000000              ; min dx, min dy
    mov r13d,r12d
    mov r14d,0x7fffffff              ; max dx, max dy
    mov r15d,r14d
    mov dword [rsp+96],0
    ; Do not let an invisible grid constrain an entirely manual layout.
    lea rsi,[deck]
    mov ecx,[n]
.grid:
    lodsq
    cmp dword [rax+Tile.free],0
    je .includeGrid
    loop .grid
    jmp .next
.includeGrid:
    mov ebx,[winX]
    mov ebp,[winY]
    mov esi,[width]
    mov edi,[height]
    mov ecx,ebx
    mov edx,ebp
.limits:
    call workArea
    mov eax,[monitorInfo+20]
    sub eax,ebx
    cmp eax,r12d
    cmovg r12d,eax
    mov eax,[monitorInfo+24]
    sub eax,ebp
    cmp eax,r13d
    cmovg r13d,eax
    mov eax,[monitorInfo+28]
    sub eax,esi
    sub eax,ebx
    cmp eax,r14d
    cmovl r14d,eax
    mov eax,[monitorInfo+32]
    sub eax,edi
    sub eax,ebp
    cmp eax,r15d
    cmovl r15d,eax
.next:
    mov eax,[rsp+96]
    cmp eax,[n]
    jae .apply
    inc dword [rsp+96]
    lea rdx,[deck]
    mov rax,[rdx+rax*8]
    cmp dword [rax+Tile.free],0
    je .next
    mov ebx,[rax+Tile.x]
    mov ebp,[rax+Tile.y]
    mov esi,[cellW]
    add esi,4
    mov edi,[cellH]
    add edi,BAR+4
    mov ecx,esi
    mov edx,edi
    shr ecx,1
    shr edx,1
    add ecx,ebx
    add edx,ebp
    jmp .limits
.apply:
    xor ecx,ecx
    xor edx,edx
    cmp r12d,r14d
    jg .y
    cmp ecx,r12d
    cmovl ecx,r12d
    cmp ecx,r14d
    cmovg ecx,r14d
.y:
    cmp r13d,r15d
    jg .translate
    cmp edx,r13d
    cmovl edx,r13d
    cmp edx,r15d
    cmovg edx,r15d
.translate:
    call moveViews
    done

proc64 closePeek
    mov qword [peekTile],0
    xor ecx,ecx
    xchg rcx,[peekDwm]
    test rcx,rcx
    jz .window
    call DwmUnregisterThumbnail
.window:
    xor ecx,ecx
    xchg rcx,[peek]
    test rcx,rcx
    jz .out
    call DestroyWindow
.out:
    done

; A second DWM destination beside the source. It never moves the tile,
; receives focus or captures the mouse. On narrow screens prefer above/below.
proc64 openPeek
    cmp dword [noPeek],0
    jne .out
    cmp rcx,[peekTile]
    je .out
    mov rdi,rcx
    call closePeek
    mov ecx,[rdi+Tile.x]
    mov edx,[rdi+Tile.y]
    call workArea
    mov ebx,[cellW]
    lea ebx,[rbx*2+8]
    mov ebp,[cellH]
    lea ebp,[rbp*2+BAR*2+8]
    mov r8d,[rdi+Tile.x]
    mov r9d,[rdi+Tile.y]
    mov eax,r8d
    add eax,[stepX]
    lea edx,[rax+rbx]
    cmp edx,[monitorInfo+28]
    jle .side
    mov eax,r8d
    sub eax,ebx
    sub eax,6
    cmp eax,[monitorInfo+20]
    jge .side
    mov eax,r9d
    add eax,[stepY]
    lea edx,[rax+rbp]
    cmp edx,[monitorInfo+32]
    jle .vertical
    mov eax,r9d
    sub eax,ebp
    sub eax,6
    cmp eax,[monitorInfo+24]
    jl .out
.vertical:
    mov r9d,eax
    jmp .clamp
.side:
    mov r8d,eax
.clamp:
    ; Clamp against the original work area, never a neighboring monitor.
    mov eax,[monitorInfo+28]
    sub eax,ebx
    cmp r8d,eax
    cmovg r8d,eax
    mov eax,[monitorInfo+32]
    sub eax,ebp
    cmp r9d,eax
    cmovg r9d,eax
    mov r12d,r8d
    mov r13d,r9d
    mov ecx,0x080000a8               ; NOACTIVATE | TRANSPARENT | TOOLWINDOW | TOPMOST
    call createView
    test rax,rax
    jz .out
    mov [peek],rax
    mov [peekTile],rdi
    mov rcx,rax
    mov rdx,-1
    mov r8d,r12d
    mov r9d,r13d
    mov [rsp+32],ebx
    mov [rsp+40],ebp
    mov qword [rsp+48],0x10
    call SetWindowPos
    cmp dword [sim],0
    jne .show
    mov rcx,[peek]
    mov rdx,[rdi+Tile.hwnd]
    lea r8,[peekDwm]
    call DwmRegisterThumbnail
    test eax,eax
    js .failed
    mov rcx,[peekDwm]
    mov rdx,rdi
    mov r8d,2
    call fitThumbnail
    test eax,eax
    js .failed
.show:
    cmp dword [mode],2
    jae .out
    mov rcx,[peek]
    mov edx,4
    call ShowWindow
    jmp .out
.failed:
    call closePeek
.out:
    done

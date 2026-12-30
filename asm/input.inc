; Hit tests use the same top-left coordinates as DWM and the GDI labels.
proc64 hit
    movsx r8d,cx
    sar ecx,16
    lea rsi,[deck]
    xor eax,eax
.loop:
    cmp eax,[n]
    jae .miss
    mov rdi,[rsi+rax*8]
    mov edx,r8d
    sub edx,[rdi+Tile.x]
    cmp edx,[cellW]
    jae .next
    mov edx,ecx
    sub edx,[rdi+Tile.y]
    mov r9d,[cellH]
    add r9d,BAR
    cmp edx,r9d
    jb .out
.next:
    inc eax
    jmp .loop
.miss:
    mov eax,-1
.out:
    done

proc64 focusTile
    cmp ecx,[n]
    jae .out
    lea rdx,[deck]
    mov rdi,[rdx+rcx*8]
    cmp dword [sim],0
    jne .mark
    mov rbx,[rdi+Tile.hwnd]
    mov rcx,rbx
    call IsWindow
    test eax,eax
    jz .out
    mov rcx,rbx
    lea rdx,[rsp+96]
    call GetWindowThreadProcessId
    mov eax,[rsp+96]
    cmp eax,[rdi+Tile.pid]
    jne .out
    mov rcx,rbx
    call IsIconic
    test eax,eax
    jz .activate
    mov rcx,rbx
    mov edx,9
    call ShowWindowAsync
.activate:
    mov rcx,rbx
    call SetForegroundWindow
    test eax,eax
    jz .out
.mark:
    mov [active],rdi
    invalidate
.out:
    done

; Insert src at dst (not a swap). Keep all other records in relative order.
proc64 reorder
    lea rsi,[deck]
    mov rdi,[rsi+rcx*8]
    mov eax,1
    cmp ecx,edx
    jb .move
    je .out
    neg rax
.move:
    mov r8,rcx
    add rcx,rax
    mov r9,[rsi+rcx*8]
    mov [rsi+r8*8],r9
    cmp ecx,edx
    jne .move
    mov [rsi+rcx*8],rdi
    cmp dword [sim],0
    jne .layout
    lea rdi,[ranks]
    xor eax,eax
    mov ecx,COUNT
    rep stosd
    lea rdi,[ranks]
    xor eax,eax
.save:
    mov rdx,[rsi+rax*8]
    mov [rdx+Tile.rank],eax
    mov ecx,[rdx+Tile.hash]
    mov [rdi+rax*4],ecx
    inc eax
    cmp eax,[n]
    jb .save
    call saveLayout
.layout:
    call layout
.out:
    done

proc64 windowProc
    mov rbx,rcx
    mov edi,edx
    mov rsi,r8
    mov rbp,r9
    cmp edx,WM_PAINT
    je .paint
    cmp edx,WM_ERASEBKGND
    je .one
    cmp edx,WM_TIMER
    je .tick
    cmp edx,WM_RBUTTONDOWN
    je .dragPanel
    cmp edx,WM_RBUTTONUP
    je .rightUp
    cmp edx,WM_LBUTTONDOWN
    je .down
    cmp edx,WM_MOUSEMOVE
    je .move
    cmp edx,WM_LBUTTONUP
    je .up
    cmp edx,WM_CAPTURECHANGED
    je .cancel
    cmp edx,WM_MOUSEWHEEL
    je .wheel
    cmp edx,WM_DISPLAYCHANGE
    je .display
    cmp edx,WM_KEYDOWN
    je .key
    cmp edx,WM_CLOSE
    je .close
    cmp edx,WM_DESTROY
    je .destroy
.default:
    mov rcx,rbx
    mov edx,edi
    mov r8,rsi
    mov r9,rbp
    call DefWindowProcW
    jmp .out
.paint:
    call paint
    jmp .zero
.tick:
    cmp dword [moving],0
    jne .zero
    cmp dword [pressed],0
    jge .zero
    inc dword [ticks]
    test byte [ticks],3
    jnz .checkActive
    call refresh
.checkActive:
    cmp dword [sim],0
    je .foreground
    ; The idle placeholder stays static. Animate only an explicit demo.
    cmp dword [pinned],0
    je .zero
    invalidate
    jmp .zero
.foreground:
    call GetForegroundWindow
    lea rsi,[deck]
    mov ecx,[n]
.check:
    mov rdi,[rsi]
    cmp rax,[rdi+Tile.hwnd]
    je .found
    add rsi,8
    loop .check
    xor edi,edi
.found:
    cmp [active],rdi
    je .zero
    mov [active],rdi
    invalidate
    jmp .zero
.key:
    cmp dword [moving],0
    jne .zero
    cmp dword [pressed],0
    jge .zero
    cmp esi,27
    je .close
    cmp esi,'D'
    je .demo
    cmp esi,'C'
    je .columns
    cmp esi,0xbb
    je .plus
    cmp esi,0xbd
    je .minus
    lea ecx,[rsi-'1']
    cmp ecx,8
    ja .default
    call focusTile
    jmp .zero
.down:
    cmp dword [moving],0
    jne .zero
    mov eax,ebp
    sar eax,16
    cmp eax,TOP
    jge .tile
    movsx ecx,bp
    mov eax,[width]
    sub eax,ecx
    cmp eax,36
    jle .close
    cmp eax,66
    jle .columns
    cmp eax,96
    jle .plus
    cmp eax,126
    jle .minus
    cmp eax,184
    jle .demo
.dragPanel:
    cmp dword [pressed],0
    jge .zero
    cmp dword [moving],0
    jne .zero
    ; Track both buttons explicitly. WM_NCLBUTTONDOWN would start a system
    ; move loop which terminates on left release, not on right release.
    mov [moving],edi
    movsx eax,bp
    mov [dragOrigin],eax
    sar ebp,16
    mov [dragOrigin+4],ebp
    mov rcx,rbx
    call SetCapture
    jmp .zero
.panelMove:
    movsx r8d,bp
    sub r8d,[dragOrigin]
    add r8d,[winX]
    mov [winX],r8d
    sar ebp,16
    sub ebp,[dragOrigin+4]
    add ebp,[winY]
    mov [winY],ebp
    mov r9d,ebp
    mov rcx,rbx
    xor edx,edx
    mov qword [rsp+32],0
    mov qword [rsp+40],0
    mov qword [rsp+48],0x15         ; NOSIZE | NOZORDER | NOACTIVATE
    call SetWindowPos
    cmp edi,WM_MOUSEMOVE
    je .zero
    mov dword [moving],0
    call ReleaseCapture
    jmp .resize
.rightUp:
    cmp dword [moving],WM_RBUTTONDOWN
    je .panelMove
    jmp .zero
.display:
    cmp dword [n],0
    je .zero
    call layout
    jmp .zero
.tile:
    mov ecx,ebp
    call hit
    test eax,eax
    js .dragPanel
    mov [pressed],eax
    mov rcx,rbx
    call SetCapture
    jmp .zero
.move:
    cmp dword [moving],0
    jne .panelMove
    cmp dword [pressed],0
    jl .zero
    mov ecx,ebp
    call hit
    cmp eax,[hover]
    je .zero
    mov [hover],eax
    invalidate
    jmp .zero
.up:
    cmp dword [moving],WM_LBUTTONDOWN
    je .panelMove
    mov r12d,[pressed]
    test r12d,r12d
    js .zero
    ; ReleaseCapture sends WM_CAPTURECHANGED synchronously.
    mov dword [pressed],-1
    mov dword [hover],-1
    call ReleaseCapture
    invalidate
    mov ecx,ebp
    call hit
    test eax,eax
    js .zero
    mov ecx,r12d
    mov edx,eax
    cmp eax,ecx
    je .click
    call reorder
    jmp .zero
.click:
    call focusTile
    jmp .zero
.cancel:
    mov dword [moving],0
    mov dword [pressed],-1
    mov dword [hover],-1
    invalidate
    jmp .zero
.demo:
    cmp dword [pressed],0
    jge .zero
    xor dword [pinned],1
    call refresh
    invalidate
    jmp .zero
.wheel:
    cmp dword [moving],0
    jne .zero
    cmp dword [pressed],0
    jge .zero
    test esi,esi
    js .minus
.plus:
    cmp dword [zoom],320
    jae .zero
    add dword [zoom],32
    jmp .resize
.minus:
    cmp dword [zoom],160
    jbe .zero
    sub dword [zoom],32
    jmp .resize
.columns:
    inc dword [columns]
    mov eax,[columns]
    cmp eax,6
    ja .reset
    cmp eax,[n]
    jbe .resize
.reset:
    mov dword [columns],1
.resize:
    call layout
    call saveLayout
    jmp .zero
.close:
    mov rcx,rbx
    call DestroyWindow
    jmp .zero
.destroy:
    mov rcx,rbx
    mov edx,1
    call KillTimer
    call clearDeck
    call freeGraphics
    xor ecx,ecx
    call PostQuitMessage
    jmp .zero
.one:
    mov eax,1
    jmp .out
.zero:
    xor eax,eax
.out:
    done

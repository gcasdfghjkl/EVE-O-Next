; Headless diagnostics. --self-test only accepts our synthetic source HWNDs;
; --snapshot only paints the six fictional demo pilots. Neither touches INI.
section .rdata
wstr staticClass, 'STATIC'
wstr testName, 'EVE - BYTE 0'
wstr renameTo, 'EVE - Pilot 新'
wstr newTitle, 'Pilot 新'
wstr screenshot, 'byte-demo.bmp'
section .data
bmpHeader: db 'BM'
           dd 0,0,54
section .bss
resb (-($-$$)) & 7
fixtures: resq COUNT

; Read-only live smoke test: no foreground change, screenshot or title output.
proc64 probe
    mov eax,30
    cmp dword [sim],0
    jne .out
    mov eax,31
    lea rsi,[deck]
    mov ecx,[n]
.check:
    mov rdi,[rsi]
    cmp qword [rdi+Tile.dwm],0
    je .out
    cmp dword [rdi+Tile.sw],0
    jle .out
    add rsi,8
    loop .check
    xor eax,eax
.out:
    done

proc64 selfTest
    lea rsi,[fixtures]
    xor ebx,ebx
    mov r12d,11
.create:
    lea rcx,[nameBuf]
    lea rdx,[testName]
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
    call DestroyWindow
    mov qword [rsi+48],0
    call refresh
    cmp dword [n],6
    jne .cleanup
    cmp dword [sim],0
    jne .cleanup
    mov dword [columns],1
    mov dword [zoom],320
    call layout
    inc r12d                       ; 17: cached rank after full rediscovery
    mov r13,[deck]
    mov r13,[r13+Tile.hwnd]
    call clearDeck
    call refresh
    mov rax,[deck]
    cmp [rax+Tile.hwnd],r13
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
    mov r13d,[winX]
    mov r14d,[winY]
    mov rcx,[deck]
    mov edx,WM_RBUTTONDOWN
    call fixtureMouse
    mov rcx,[panel]
    mov edx,WM_MOUSEMOVE
    mov r8d,2
    mov rax,[deck]
    mov r9d,[rax+Tile.y]
    shl r9d,16
    or r9d,[rax+Tile.x]
    add r9d,0x0010000f             ; delta (+5,+6) from fixtureMouse
    call SendMessageW
    add r13d,5
    add r14d,6
    cmp [winX],r13d
    jne .cleanup
    cmp [winY],r14d
    jne .cleanup
    mov rcx,[deck]
    mov edx,WM_RBUTTONUP
    call fixtureMouse
    cmp dword [moving],0
    jne .cleanup
    mov rcx,[panel]
    mov edx,WM_MOUSEWHEEL
    mov r8d,0xff880000
    xor r9d,r9d
    call SendMessageW
    cmp dword [zoom],288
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
    xor dword [zoom],32            ; 256 <-> 288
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

proc64 fixtureMouse
    mov r9d,[rcx+Tile.y]
    shl r9d,16
    or r9d,[rcx+Tile.x]
    add r9d,0x000a000a
    mov rcx,[panel]
    mov r8d,1
    call SendMessageW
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

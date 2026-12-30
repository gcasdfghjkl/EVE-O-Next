; Fit the grid to the current monitor. Preserve the requested zoom/columns
; even when the monitor forces a temporary smaller size or wider layout.
proc64 layout
    call closePeek
    mov ecx,[winX]
    mov edx,[winY]
    call workArea
    mov r12d,[monitorInfo+28]
    sub r12d,[monitorInfo+20]
    mov r13d,[monitorInfo+32]
    sub r13d,[monitorInfo+24]
    mov ebx,[zoom]
.trySize:
    mov eax,[columns]
    cmp eax,[n]
    cmova eax,[n]
    mov ebp,eax
    mov r14d,COUNT
    lea esi,[rbx+GAP]
    imul edi,ebx,9
    shr edi,4
    add edi,BAR+GAP
.tryCols:
    mov eax,ebp
    imul eax,esi
    sub eax,GAP-4
    mov [width],eax
    cmp eax,r12d
    ja .wide
    mov eax,[n]
    lea eax,[rax+rbp-1]
    xor edx,edx
    div ebp
    imul eax,edi
    sub eax,GAP-4
    mov [height],eax
    cmp eax,r13d
    jbe .fits
    cmp ebp,[n]
    jae .shrink
    cmp ebp,r14d
    jae .shrink
    inc ebp
    jmp .tryCols
.wide:
    cmp ebp,[columns]
    ja .shrink
    cmp ebp,1
    jbe .shrink
    dec ebp
    mov r14d,ebp
    ; If this narrower grid is too tall, retry the next zoom step.
    jmp .tryCols
.shrink:
    sub ebx,16
    cmp ebx,96
    jae .trySize
    ; Extreme display: use a 4-column grid rather than loop indefinitely.
    mov ebx,96
    mov ebp,4
    mov esi,96+GAP
    mov edi,54+BAR+GAP
    mov dword [width],4*(96+GAP)-GAP+4
    mov eax,[n]
    add eax,3
    shr eax,2
    imul eax,54+BAR+GAP
    sub eax,GAP-4
    mov [height],eax
.fits:
    mov [stepX],esi
    mov [stepY],edi
    mov [cellW],ebx
    sub edi,GAP+BAR
    mov [cellH],edi
    mov [cols],ebp
    mov eax,[monitorInfo+28]
    sub eax,[width]
    mov r8d,[winX]
    cmp r8d,eax
    cmovg r8d,eax
    cmp r8d,[monitorInfo+20]
    cmovl r8d,[monitorInfo+20]
    mov [winX],r8d
    mov eax,[monitorInfo+32]
    sub eax,[height]
    mov r9d,[winY]
    cmp r9d,eax
    cmovg r9d,eax
    cmp r9d,[monitorInfo+24]
    cmovl r9d,[monitorInfo+24]
    mov [winY],r9d
    lea rsi,[deck]
    xor ebx,ebx
.coords:
    mov rdi,[rsi+rbx*8]
    mov [rdi+Tile.index],ebx
    cmp qword [rdi+Tile.view],0
    jne .position
    mov ecx,0x88                     ; WS_EX_TOOLWINDOW | WS_EX_TOPMOST
    call createView
    test rax,rax
    jz .next
    mov [rdi+Tile.view],rax
.position:
    mov r12d,[cellW]
    add r12d,4
    mov r13d,[cellH]
    add r13d,BAR+4
    cmp dword [rdi+Tile.free],0
    je .grid
    mov r8d,[rdi+Tile.x]
    mov r9d,[rdi+Tile.y]
    mov ecx,r12d
    mov edx,r13d
    call clampView
    jmp .place
.grid:
    mov eax,ebx
    xor edx,edx
    div ebp
    imul edx,[stepX]
    imul eax,[stepY]
    mov r8d,[winX]
    add r8d,edx
    mov r9d,[winY]
    add r9d,eax
.place:
    mov [rdi+Tile.x],r8d
    mov [rdi+Tile.y],r9d
    mov rcx,[rdi+Tile.view]
    xor edx,edx
    mov [rsp+32],r12d
    mov [rsp+40],r13d
    mov qword [rsp+48],0x14          ; preserve z-order; never take focus
    call SetWindowPos
    mov dword [rdi+Tile.sw],0
.next:
    inc ebx
    cmp ebx,[n]
    jb .coords
    call updatePreviews
    cmp dword [mode],2
    jae .redraw
    xor ebx,ebx
.reveal:
    mov rdi,[rsi+rbx*8]
    mov rcx,[rdi+Tile.view]
    test rcx,rcx
    jz .skip
    mov edx,4                       ; SW_SHOWNOACTIVATE
    call ShowWindow
.skip:
    inc ebx
    cmp ebx,[n]
    jb .reveal
.redraw:
    invalidate
    done

; DWM_THUMBNAIL_PROPERTIES is packed to one byte (fVisible at offset 37).
; The compositor owns the live image. No CPU copy or frame loop is involved.
proc64 updatePreviews
    cmp dword [sim],0
    jne .out
    xor ebx,ebx
    lea rbp,[deck]
.loop:
    cmp ebx,[n]
    jae .out
    mov rdi,[rbp+rbx*8]
    cmp qword [rdi+Tile.dwm],0
    jne .measure
    mov rcx,[rdi+Tile.view]
    test rcx,rcx
    jz .next
    mov rdx,[rdi+Tile.hwnd]
    lea r8,[rdi+Tile.dwm]
    call DwmRegisterThumbnail
    test eax,eax
    js .next
    mov dword [rdi+Tile.sw],0
.measure:
    mov rcx,[rdi+Tile.dwm]
    lea rdx,[rsp+96]
    call DwmQueryThumbnailSourceSize
    test eax,eax
    js .reset
    mov eax,[rsp+96]
    mov ecx,[rsp+100]
    test eax,eax
    jle .next
    test ecx,ecx
    jle .next
    cmp eax,[rdi+Tile.sw]
    jne .fit
    cmp ecx,[rdi+Tile.sh]
    je .next
.fit:
    mov [rdi+Tile.sw],eax
    mov [rdi+Tile.sh],ecx
    mov rcx,[rdi+Tile.dwm]
    mov rdx,rdi
    mov r8d,1
    call fitThumbnail
    test eax,eax
    jns .next
.reset:
    mov rcx,[rdi+Tile.dwm]
    call DwmUnregisterThumbnail
    mov qword [rdi+Tile.dwm],0
.next:
    inc ebx
    jmp .loop
.out:
    done

; Destination coordinates are local to ONE window (or its 2x hover view).
proc64 fitThumbnail
    mov rbx,rcx
    mov rdi,rdx
    mov ebp,r8d
    lea rsi,[properties]
    mov eax,[rdi+Tile.sw]
    mov ecx,[rdi+Tile.sh]
    test eax,eax
    jle .failed
    test ecx,ecx
    jle .failed
    mov r8d,[cellW]
    mov r9d,[cellH]
    imul eax,r9d
    imul ecx,r8d
    cmp eax,ecx
    jb .narrow
    mov eax,ecx
    xor edx,edx
    div dword [rdi+Tile.sw]
    mov r9d,eax
    jmp .center
.narrow:
    xor edx,edx
    div dword [rdi+Tile.sh]
    mov r8d,eax
.center:
    mov eax,[cellW]
    sub eax,r8d
    shr eax,1
    add eax,2
    mov edx,[cellH]
    sub edx,r9d
    shr edx,1
    add edx,2
    imul eax,ebp
    imul edx,ebp
    imul r8d,ebp
    imul r9d,ebp
    mov dword [rsi],0x1d
    mov [rsi+4],eax
    mov [rsi+8],edx
    add eax,r8d
    add edx,r9d
    mov [rsi+12],eax
    mov [rsi+16],edx
    mov byte [rsi+36],255
    mov dword [rsi+37],1
    mov dword [rsi+41],1
    mov rcx,rbx
    mov rdx,rsi
    call DwmUpdateThumbnailProperties
    jmp .out
.failed:
    mov eax,-1
.out:
    done

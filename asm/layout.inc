; Fit the grid to the current monitor. Preserve the requested zoom/columns
; even when the monitor forces a temporary smaller size or wider layout.
proc64 layout
    mov rcx,[panel]
    mov edx,2
    call MonitorFromWindow
    mov rcx,rax
    lea rdx,[monitorInfo]
    mov dword [rdx],40
    call GetMonitorInfoW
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
    add eax,GAP
    mov edx,276
    cmp eax,edx
    cmovb eax,edx
    mov [width],eax
    cmp eax,r12d
    ja .wide
    mov eax,[n]
    lea eax,[rax+rbp-1]
    xor edx,edx
    div ebp
    imul eax,edi
    add eax,TOP+BOTTOM-GAP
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
    mov esi,104
    mov edi,88
    mov dword [width],424
    mov eax,[n]
    add eax,3
    shr eax,2
    imul eax,88
    add eax,TOP+BOTTOM-GAP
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
    mov rcx,[panel]
    mov rdx,-1                     ; HWND_TOPMOST
    mov eax,[width]
    mov [rsp+32],eax
    mov eax,[height]
    mov [rsp+40],eax
    mov qword [rsp+48],0x10        ; SWP_NOACTIVATE
    call SetWindowPos
    lea rsi,[deck]
    xor ebx,ebx
.coords:
    mov rdi,[rsi+rbx*8]
    mov eax,ebx
    xor edx,edx
    div ebp
    imul edx,[stepX]
    imul eax,[stepY]
    add eax,TOP
    mov [rdi+Tile.y],eax
    mov eax,[width]
    mov ecx,[stepX]
    imul ecx,ebp
    sub eax,ecx
    add eax,GAP
    sar eax,1
    add eax,edx
    mov [rdi+Tile.x],eax
    mov dword [rdi+Tile.sw],0
    inc ebx
    cmp ebx,[n]
    jb .coords
    call updatePreviews
    invalidate
    done

; DWM_THUMBNAIL_PROPERTIES is packed to one byte (fVisible at offset 37).
; The compositor owns the live image. No CPU copy or frame loop is involved.
proc64 updatePreviews
    cmp dword [sim],0
    jne .out
    xor ebx,ebx
    lea rbp,[deck]
    lea rsi,[properties]
.loop:
    cmp ebx,[n]
    jae .out
    mov rdi,[rbp+rbx*8]
    cmp qword [rdi+Tile.dwm],0
    jne .measure
    mov rcx,[panel]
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
    add eax,[rdi+Tile.x]
    mov edx,[cellH]
    sub edx,r9d
    shr edx,1
    add edx,[rdi+Tile.y]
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
    mov rcx,[rdi+Tile.dwm]
    mov rdx,rsi
    call DwmUpdateThumbnailProperties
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

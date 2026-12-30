; Six little postcard worlds, painted into a shared 112 x 63 BGRX buffer.
; Palette: zenith, sky increment, sun, lower rim, distant / near hills, sun X.
section .rdata
align 4
worlds:
    dd 0x180f43,0x040105,0xffe29a,0xff6d78,0x672668,0x30184c,79,17
    dd 0x06142e,0x010403,0xa2ffe8,0x54d9db,0x134b70,0x142747,33,12
    dd 0x30122d,0x050201,0xfff3bd,0xff9956,0x9c393c,0x541f3d,68,14
    dd 0x180d32,0x030206,0xf3deff,0xba98ff,0x54369f,0x2f1f61,53,18
    dd 0x071e37,0x030402,0xeaffb2,0x6beaca,0x1e605e,0x183451,85,11
    dd 0x051247,0x020304,0xf7f5ff,0x80ceff,0x334a9c,0x182658,26,16
shipColors: dd 0,0x0b0b24,0x929fe6,0xf6fbff,0x36f6ec,0xff6e93
drift: db 0,1,2,2,2,1,0,-1,-2,-2,-2,-1,0,0,0,0
; 24 x 10 silhouette, PORT side
ship:
    db '000001110000000000000000'
    db '000000131100000000000000'
    db '000000012311110000000000'
    db '000011113333221110000000'
    db '005512233314441233111000'
    db '555411112211111222333111'
    db '005511111111111111111100'
    db '000000012211110000000000'
    db '000001121100000000000000'
    db '000011100000000000000000'
artBmi: dd 40,112,-63,0x00200001,0,0,0,0,0,0
section .bss
resb (-($-$$)) & 7
pixels: resd 112*63

; xorshift32 with a per-world seed, so stars and ridges stay put on expose.
%macro random 0
    mov eax,ebp
    shl eax,13
    xor ebp,eax
    mov eax,ebp
    shr eax,17
    xor ebp,eax
    mov eax,ebp
    shl eax,5
    xor ebp,eax
%endmacro
proc64 art
    mov [rsp+104],edx
    mov [rsp+108],r8d
    mov r15,rcx
    mov eax,[rcx+Tile.rank]
    lea rsi,[worlds]
    shl eax,5
    add rsi,rax
    lea ebp,[rax+0x1789dc]
    lea rdi,[pixels]
    mov r12d,[rsi+24]
    mov r13d,[rsi+28]
    imul r13d,r13d
    mov edx,[rsi]
    xor ebx,ebx
.row:
    xor ecx,ecx
.col:
    mov r8d,edx
    mov eax,ecx
    sub eax,r12d
    imul eax,eax
    lea r9d,[rbx-25]
    imul r9d,r9d
    add eax,r9d
    cmp eax,r13d
    ja .stars
    mov r8d,[rsi+8]
    cmp ebx,24
    jb .emit
    mov r8d,[rsi+12]
    test bl,3
    cmovz r8d,edx
    jmp .emit
.stars:
    random
    test ebp,63
    jnz .emit
    cmp ebx,31
    ja .emit
    mov r8d,0x91aedf
    test ebp,192
    jnz .emit
    mov r8d,0xffffed
.emit:
    mov eax,r8d
    stosd
    inc ecx
    cmp ecx,112
    jb .col
    cmp ebx,43
    ja .steady
    add edx,[rsi+4]
.steady:
    inc ebx
    cmp ebx,63
    jb .row
    ; Triangular mountain ranges, with noisy edges and a shadow layer.
    xor r14d,r14d
.layer:
    xor ebx,ebx
    mov r13d,[rsi+16+r14*4]
    mov ecx,r12d
    imul ecx,3
    imul eax,r14d,19
    add ecx,eax
.x:
    mov edx,ecx
    and edx,31
    sub edx,16
    mov eax,edx
    neg eax
    cmovs eax,edx
    shr eax,1
    imul edx,r14d,9
    lea edx,[rax+rdx+37]
    random
    mov eax,ebp
    and eax,3
    add edx,eax
    imul eax,edx,112
    add eax,ebx
    lea rdi,[pixels]
    lea rdi,[rdi+rax*4]
    mov eax,r13d
    add eax,0x17132a
.cliff:
    mov [rdi],eax
    mov eax,r13d
    add rdi,448
    inc edx
    cmp edx,63
    jb .cliff
    inc ecx
    inc ebx
    cmp ebx,112
    jb .x
    inc r14d
    cmp r14d,2
    jb .layer
    ; Foreground and a contrasting starfighter.
    lea rdi,[pixels+59*448]
    mov ecx,448
    mov eax,0x0a0c20
    rep stosd
    mov eax,12
    mov ecx,65
    cmp r12d,52
    cmovb eax,ecx
    mov edx,[r15+Tile.rank]
    imul edx,7
    and edx,15
    add edx,14
    mov ecx,[ticks]
    add ecx,edx
    and ecx,15
    lea r8,[drift]
    movsx ecx,byte [r8+rcx]
    add edx,ecx
    imul edx,112
    add eax,edx
    lea rdi,[pixels]
    lea rdi,[rdi+rax*4]
    lea rsi,[ship]
    lea rbx,[shipColors]
    mov edx,10
.line:
    mov ecx,24
.sprite:
    movzx eax,byte [rsi]
    inc rsi
    sub eax,'0'
    jz .transparent
    mov eax,[rbx+rax*4]
    mov [rdi],eax
.transparent:
    add rdi,4
    loop .sprite
    add rdi,(112-24)*4
    dec edx
    jnz .line
    mov rcx,[dc]
    mov edx,[rsp+104]
    mov r8d,[rsp+108]
    mov r9d,[cellW]
    mov eax,[cellH]
    mov [rsp+32],eax
    mov qword [rsp+40],0
    mov qword [rsp+48],0
    mov qword [rsp+56],112
    mov qword [rsp+64],63
    lea rax,[pixels]
    mov [rsp+72],rax
    lea rax,[artBmi]
    mov [rsp+80],rax
    mov qword [rsp+88],0
    mov qword [rsp+96],0xcc0020
    call StretchDIBits
    done

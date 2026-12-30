; GDI renders chrome only. The off-screen demo is procedural pixel art, no
; embedded screenshots, textures or fonts. All UI colors here are COLORREF.
%define BG      0x1d1311
%define CARD    0x322321
%define LINE    0x4b3630
%define DIM     0xbba39f
%define INK     0xfff7f4
%define MINT    0xb0ff68
%define GOLD    0x63ceff
%define RED     0x9282ff
section .rdata
wstr face, 'Microsoft YaHei UI'
wstr mono, 'Consolas'
wstr simTag, '演示'
wstr idleTag, '待机'
wstr dots, '•••'
wstr absent, 'DWM  /  ...'
section .data
numBuf: dw '0','1',0
insertBuf: dw 0x63d2,0x5165,' ','0','1',0
align 4
bmi: dd 40,0,0,0x00200001,0,0,0,0,0,0
section .bss
resb (-($-$$)) & 7
dc: resq 1
dib: resq 1
oldDib: resq 1
bitsPtr: resq 1
brush: resq 1
uiFont: resq 1
numFont: resq 1
smallFont: resq 1
paintTile: resq 1
canvasW: resd 1
canvasH: resd 1
paintData: resb 80
rect: resd 4

; Macros take immediate, memory or nonvolatile register arguments. DrawText
; uses a separate strip so the compositor never obscures labels or targets.
%macro bounds 4
    mov eax,%1
    mov [rect],eax
    add eax,%3
    mov [rect+8],eax
    mov eax,%2
    mov [rect+4],eax
    add eax,%4
    mov [rect+12],eax
%endmacro
%macro box 5
    bounds %1,%2,%3,%4
    mov edx,%5
    mov rcx,[dc]
    call SetDCBrushColor
    mov rcx,[dc]
    lea rdx,[rect]
    mov r8,[brush]
    call FillRect
%endmacro
%macro label 8
    bounds %2,%3,%4,%5
    mov rcx,[dc]
    mov rdx,[%7]
    call SelectObject
    mov rcx,[dc]
    mov edx,%6
    call SetTextColor
    mov rcx,[dc]
    lea rdx,[%1]
    mov r8d,-1
    lea r9,[rect]
    mov qword [rsp+32],0x8824 | %8   ; single-line, center vertically, literal &, ellipsis
    call DrawTextW
%endmacro
%macro font 4
    mov ecx,-%2
    xor edx,edx
    xor r8d,r8d
    xor r9d,r9d
    mov qword [rsp+32],%3
    mov qword [rsp+40],0
    mov qword [rsp+48],0
    mov qword [rsp+56],0
    mov qword [rsp+64],1
    mov qword [rsp+72],0
    mov qword [rsp+80],0
    mov qword [rsp+88],5
    mov qword [rsp+96],0
    lea rax,[%4]
    mov [rsp+104],rax
    call CreateFontW
    mov [%1],rax
%endmacro

proc64 initGraphics
    mov ecx,18                      ; DC_BRUSH
    call GetStockObject
    mov [brush],rax
    font uiFont,14,600,face
    font numFont,15,700,mono
    font smallFont,12,400,face
    done

proc64 freeSurface
    cmp qword [dc],0
    je .out
    mov rcx,[dc]
    mov rdx,[oldDib]
    call SelectObject
    mov rcx,[dc]
    call DeleteDC
    mov rcx,[dib]
    call DeleteObject
    mov qword [dc],0
    mov qword [dib],0
.out:
    done

proc64 freeGraphics
    call freeSurface
    lea rsi,[uiFont]
    mov ebx,3
.del:
    lodsq
    mov rcx,rax
    call DeleteObject
    dec ebx
    jnz .del
    done

proc64 paint
    mov rsi,rcx
    mov rdi,rdx
    lea rdx,[paintData]
    call BeginPaint
    mov rbx,rax
    mov [paintTile],rdi
    call render
    mov qword [paintTile],0
    test eax,eax
    jz .end
    mov rcx,rbx
    xor edx,edx
    xor r8d,r8d
    mov r9d,[canvasW]
    mov eax,[canvasH]
    mov [rsp+32],eax
    mov rax,[dc]
    mov [rsp+40],rax
    mov qword [rsp+48],0
    mov qword [rsp+56],0
    cmp rsi,[peek]
    je .large
    mov qword [rsp+64],0xcc0020
    call BitBlt
    jmp .end
.large:
    mov [rsp+64],r9d
    mov eax,[canvasH]
    mov [rsp+72],eax
    mov qword [rsp+80],0xcc0020
    shl r9d,1
    shl dword [rsp+32],1
    call StretchBlt
.end:
    mov rcx,rsi
    lea rdx,[paintData]
    call EndPaint
    done

proc64 render
    ; Only the offline contact sheet uses the full grid. On screen the
    ; shared scratch DIB is exactly one thumbnail wide and one tile high.
    mov eax,[cellW]
    add eax,4
    mov edx,[cellH]
    add edx,BAR+4
    cmp qword [paintTile],0
    cmove eax,[width]
    cmove edx,[height]
    mov [canvasW],eax
    mov [canvasH],edx
    cmp eax,[bmi+4]
    jne .resize
    mov eax,[canvasH]
    neg eax
    cmp eax,[bmi+8]
    jne .resize
    cmp qword [dib],0
    jne .ready
.resize:
    call freeSurface
    mov eax,[canvasW]
    mov [bmi+4],eax
    mov eax,[canvasH]
    neg eax
    mov [bmi+8],eax
    xor ecx,ecx
    call CreateCompatibleDC
    test rax,rax
    jz .out
    mov [dc],rax
    mov rcx,rax
    lea rdx,[bmi]
    xor r8d,r8d
    lea r9,[bitsPtr]
    mov qword [rsp+32],0
    mov qword [rsp+40],0
    call CreateDIBSection
    test rax,rax
    jz .out
    mov [dib],rax
    mov rcx,[dc]
    mov rdx,rax
    call SelectObject
    mov [oldDib],rax
    mov rcx,[dc]
    mov edx,1
    call SetBkMode
.ready:
    mov rdi,[paintTile]
    test rdi,rdi
    jz .sheet
    mov ebp,[rdi+Tile.index]
    mov r12d,2
    mov r13d,2
    jmp .tile
.sheet:
    box 0,0,[width],[height],BG
    xor ebp,ebp
.tiles:
    lea rax,[deck]
    mov rdi,[rax+rbp*8]
    mov eax,ebp
    xor edx,edx
    div dword [cols]
    imul eax,[stepY]
    imul edx,[stepX]
    lea r12d,[rdx+2]
    lea r13d,[rax+2]
.tile:
    mov r14d,[cellW]
    mov r15d,[cellH]
    mov esi,LINE
    cmp rdi,[active]
    jne .target
    mov esi,MINT
.target:
    cmp ebp,[hover]
    jne .frame
    cmp ebp,[pressed]
    je .frame
    mov esi,GOLD
.frame:
    sub r12d,2
    sub r13d,2
    add r14d,4
    add r15d,BAR+4
    box r12d,r13d,r14d,r15d,esi
    add r12d,2
    add r13d,2
    sub r14d,4
    sub r15d,BAR+4
    cmp dword [sim],0
    je .blank
    mov rcx,rdi
    mov edx,r12d
    mov r8d,r13d
    call art
    jmp .caption
.blank:
    box r12d,r13d,r14d,r15d,0x120c0a
    cmp qword [rdi+Tile.dwm],0
    jne .caption
    label absent,r12d,r13d,r14d,r15d,DIM,numFont,1
.caption:
    add r13d,r15d
    box r12d,r13d,r14d,BAR,CARD
    lea eax,[rbp+1]
    xor edx,edx
    mov ecx,10
    div ecx
    add al,'0'
    add dl,'0'
    mov [numBuf],al
    mov [numBuf+2],dl
    mov [insertBuf+6],al
    mov [insertBuf+8],dl
    cmp esi,GOLD
    jne .number
    box r12d,r13d,r14d,BAR,GOLD
    label insertBuf,r12d,r13d,r14d,BAR,BG,uiFont,1
    jmp .next
.number:
    cmp esi,MINT
    jne .normal
    box r12d,r13d,32,BAR,MINT
    label numBuf,r12d,r13d,32,BAR,BG,numFont,1
    jmp .name
.normal:
    label numBuf,r12d,r13d,32,BAR,DIM,numFont,1
.name:
    lea ebx,[r12+r14-26]
    label dots,ebx,r13d,26,BAR,DIM,smallFont,1
    add r12d,39
    sub r14d,65
    cmp dword [sim],0
    je .text
    cmp r14d,95
    jb .text
    sub ebx,32
    sub r14d,32
    cmp dword [pinned],0
    je .idle
    label simTag,ebx,r13d,32,BAR,GOLD,smallFont,1
    jmp .text
.idle:
    label idleTag,ebx,r13d,32,BAR,DIM,smallFont,1
.text:
    label rdi+Tile.name,r12d,r13d,r14d,BAR,INK,uiFont,0
.next:
    cmp qword [paintTile],0
    jne .ok
    inc ebp
    cmp ebp,[n]
    jb .tiles
.ok:
    mov eax,1
.out:
    done

%include "art.inc"

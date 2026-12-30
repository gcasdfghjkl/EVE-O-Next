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
wstr brand, 'BYTE'
wstr asmTag, 'EVE-O  /  x64 ASM'
wstr simTag, '演示'
wstr liveTag, '实时'
wstr idleTag, '待机'
wstr more, '+'
wstr less, '−'
wstr closeBtn, '×'
wstr demoHelp, '演示飞行   /   单击选中    拖动排序    右键移动    滚轮缩放'
wstr idleHelp, '等待 EVE   /   自动接入游戏窗口    拖动排序    右键移动'
wstr liveHelp, '单击切窗    拖动排序    右键移动    滚轮缩放'
wstr brief, '拖动排序  /  右键移动'
wstr dragHelp, '松开插入高亮位置'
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
logoFont: resq 1
bigFont: resq 1
smallFont: resq 1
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
    font logoFont,23,700,mono
    font bigFont,20,500,face
    font smallFont,13,400,face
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
    mov ebx,5
.del:
    lodsq
    mov rcx,rax
    call DeleteObject
    dec ebx
    jnz .del
    done

proc64 paint
    mov rcx,[panel]
    lea rdx,[paintData]
    call BeginPaint
    mov rbx,rax
    cmp dword [n],0
    je .end
    call render
    test eax,eax
    jz .end
    mov rcx,rbx
    xor edx,edx
    xor r8d,r8d
    mov r9d,[width]
    mov eax,[height]
    mov [rsp+32],eax
    mov rax,[dc]
    mov [rsp+40],rax
    mov qword [rsp+48],0
    mov qword [rsp+56],0
    mov qword [rsp+64],0xcc0020
    call BitBlt
.end:
    mov rcx,[panel]
    lea rdx,[paintData]
    call EndPaint
    done

proc64 render
    mov eax,[width]
    cmp eax,[bmi+4]
    jne .resize
    mov eax,[height]
    neg eax
    cmp eax,[bmi+8]
    jne .resize
    cmp qword [dib],0
    jne .ready
.resize:
    call freeSurface
    mov eax,[width]
    mov [bmi+4],eax
    mov eax,[height]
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
    box 0,0,[width],[height],BG
    ; A small signal meter, wordmark, and a color-coded status switch.
    box 10,21,4,6,MINT
    box 16,16,4,11,MINT
    box 22,11,4,16,MINT
    label brand,33,0,56,TOP,INK,logoFont,0
    cmp dword [width],440
    jb .controls
    label asmTag,100,1,155,TOP,DIM,numFont,0
.controls:
    mov ebx,[width]
    sub ebx,181
    box ebx,7,52,26,CARD
    cmp dword [pinned],0
    je .auto
    label simTag,ebx,7,52,26,GOLD,uiFont,1
    jmp .buttons
.auto:
    cmp dword [sim],0
    je .live
    label idleTag,ebx,7,52,26,DIM,uiFont,1
    jmp .buttons
.live:
    label liveTag,ebx,7,52,26,MINT,uiFont,1
.buttons:
    add ebx,55
    label less,ebx,2,30,34,INK,bigFont,1
    add ebx,30
    label more,ebx,2,30,34,INK,bigFont,1
    add ebx,38
    box ebx,13,6,6,DIM
    box ebx,21,6,6,DIM
    add ebx,8
    box ebx,13,6,6,DIM
    box ebx,21,6,6,DIM
    add ebx,14
    label closeBtn,ebx,2,30,34,RED,bigFont,1
    xor ebp,ebp
.tiles:
    lea rax,[deck]
    mov rdi,[rax+rbp*8]
    mov r12d,[rdi+Tile.x]
    mov r13d,[rdi+Tile.y]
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
    add r12d,39
    sub r14d,46
    label rdi+Tile.name,r12d,r13d,r14d,BAR,INK,uiFont,0
.next:
    inc ebp
    cmp ebp,[n]
    jb .tiles
    mov ebx,[height]
    sub ebx,BOTTOM-2
    mov esi,[width]
    sub esi,16
    lea rdi,[brief]
    cmp esi,380
    jb .foot
    lea rdi,[liveHelp]
    cmp dword [sim],0
    je .foot
    lea rdi,[idleHelp]
    cmp dword [pinned],0
    je .foot
    lea rdi,[demoHelp]
.foot:
    cmp dword [pressed],0
    jl .hint
    lea rdi,[dragHelp]
.hint:
    label rdi,8,ebx,esi,28,DIM,smallFont,1
    mov eax,1
.out:
    done

%include "art.inc"

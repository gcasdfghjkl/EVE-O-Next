; One ordering engine for the caption menu, the context menu and drag/drop.
; Never swap DWM handles: move the tile pointers through the existing slots.
%define CMD_UP      20
%define CMD_DOWN    21
%define CMD_FIRST   22
%define CMD_LAST    23
%define CMD_ASC     24
%define CMD_DESC    25
%define CMD_SLOT    100
section .rdata
wstr mOrder, '排序'
wstr mUp, '上移一位'
wstr mDown, '下移一位'
wstr mFirst, '移到第一位'
wstr mLast, '移到最后一位'
wstr mAsc, '按角色名升序    A → Z'
wstr mDesc, '按角色名降序    Z → A'
wstr mSlot, '移到指定位置'
section .bss
resb (-($-$$)) & 7
slotLabel: resw 2*TITLE+6
rankPlan: resd COUNT

%macro orderItem 3
    mov rcx,rbx
    mov edx,%1
    mov r8d,%2
    lea r9,[%3]
    call AppendMenuW
%endmacro
; ecx: selected index. Caller owns the result until it is attached to a menu.
proc64 orderMenu
    mov ebp,ecx
    call CreatePopupMenu
    test rax,rax
    jz .out
    mov rbx,rax
    xor r12d,r12d
    xor r13d,r13d
    test ebp,ebp
    setz r12b
    lea eax,[rbp+1]
    cmp eax,[n]
    setae r13b
    orderItem r12d,CMD_UP,mUp
    orderItem r13d,CMD_DOWN,mDown
    orderItem r12d,CMD_FIRST,mFirst
    orderItem r13d,CMD_LAST,mLast
    orderItem 0x800,0,mSlot
    orderItem 0,CMD_ASC,mAsc
    orderItem 0,CMD_DESC,mDesc
    orderItem 0x800,0,mSlot
    orderItem 3,0,mSlot
    xor r12d,r12d
.slot:
    lea rax,[deck]
    mov rsi,[rax+r12*8]
    add rsi,Tile.name
    lea rdi,[slotLabel]
    lea eax,[r12+1]
    xor edx,edx
    mov ecx,10
    div ecx
    add eax,'0'
    stosw
    lea eax,[rdx+'0']
    stosw
    mov eax,0x00200020
    stosd
.name:
    lodsw
    cmp ax,'&'                       ; don't turn a pilot name into a mnemonic
    jne .emit
    stosw
.emit:
    stosw
    test ax,ax
    jnz .name
    xor edx,edx
    cmp r12d,ebp
    sete dl
    shl edx,3                         ; checked = current position
    mov rcx,rbx
    lea r8d,[r12+CMD_SLOT]
    lea r9,[slotLabel]
    call AppendMenuW
    inc r12d
    cmp r12d,[n]
    jb .slot
    mov rax,rbx
.out:
    done

; ecx = source, edx = destination. Rotate once, commit separately so a name
; sort does not update the desktop and the INI after every insertion.
proc64 rotateSlots
    cmp ecx,[n]
    jae .out
    cmp edx,[n]
    jae .out
    lea rsi,[deck]
    mov rdi,[rsi+rcx*8]
    mov r10,[rdi+Tile.x]
    mov r11d,[rdi+Tile.free]
    mov eax,1
    cmp ecx,edx
    jb .move
    je .out
    neg rax
.move:
    mov r8,rcx
    add rcx,rax
    mov r9,[rsi+rcx*8]
    xchg r10,[r9+Tile.x]
    xchg r11d,[r9+Tile.free]
    mov [rsi+r8*8],r9
    cmp ecx,edx
    jne .move
    mov [rsi+rcx*8],rdi
    mov [rdi+Tile.x],r10
    mov [rdi+Tile.free],r11d
.out:
    done

; Preserve offline pilots in their former positions. Only evict the last
; offline entries if new pilots need more slots than the fixed capacity.
proc64 commitOrder
    cmp dword [sim],0
    jne .layout
    lea rsi,[deck]
    lea rdi,[ranks]
    lea rbp,[rankPlan]
    mov r12d,COUNT
    sub r12d,[n]
    xor ebx,ebx
.reserve:
    mov eax,[rdi+rbx*4]
    mov dword [rbp+rbx*4],0
    test eax,eax
    jz .next
    test r12d,r12d
    jz .next
    xor ecx,ecx
.find:
    mov rdx,[rsi+rcx*8]
    cmp [rdx+Tile.hash],eax
    je .next
    inc ecx
    cmp ecx,[n]
    jb .find
    mov [rbp+rbx*4],eax
    dec r12d
.next:
    inc ebx
    cmp ebx,COUNT
    jb .reserve
    xor ebx,ebx
    xor ecx,ecx
.store:
    mov eax,[rbp+rbx*4]
    test eax,eax
    jnz .write
    cmp ecx,[n]
    jae .write
    mov rdx,[rsi+rcx*8]
    mov [rdx+Tile.rank],ebx
    mov eax,[rdx+Tile.hash]
    inc ecx
.write:
    mov [rdi+rbx*4],eax
    inc ebx
    cmp ebx,COUNT
    jb .store
    call rememberPositions
    call saveLayout
.layout:
    call layout
    done

; ecx = current tile index, edx = command. Windows supplies locale-aware,
; case-insensitive comparison with numeric runs (Pilot 2 before Pilot 10).
proc64 applyOrder
    cmp ecx,[n]
    jae .out
    cmp edx,CMD_ASC
    je .names
    cmp edx,CMD_DESC
    je .names
    cmp edx,CMD_UP
    je .up
    cmp edx,CMD_DOWN
    je .down
    cmp edx,CMD_FIRST
    je .first
    cmp edx,CMD_LAST
    je .last
    sub edx,CMD_SLOT
    jmp .one
.up:
    lea edx,[rcx-1]
    jmp .one
.down:
    lea edx,[rcx+1]
    jmp .one
.first:
    xor edx,edx
    jmp .one
.last:
    mov edx,[n]
    dec edx
.one:
    cmp edx,[n]
    jae .out
    cmp ecx,edx
    je .out
    call rotateSlots
    jmp .commit
.names:
    mov r12d,1                       ; CSTR_LESS_THAN
    cmp edx,CMD_ASC
    je .begin
    mov r12d,3                       ; CSTR_GREATER_THAN
.begin:
    lea rsi,[deck]
    mov ebx,1
.outer:
    cmp ebx,[n]
    jae .commit
    mov rdi,[rsi+rbx*8]
    mov ebp,ebx
.scan:
    test ebp,ebp
    jz .insert
    xor ecx,ecx
    mov edx,9                        ; NORM_IGNORECASE | SORT_DIGITSASNUMBERS
    lea r8,[rdi+Tile.name]
    mov r9d,-1
    mov rax,[rsi+rbp*8-8]
    add rax,Tile.name
    mov [rsp+32],rax
    mov qword [rsp+40],-1
    mov qword [rsp+48],0
    mov qword [rsp+56],0
    mov qword [rsp+64],0
    call CompareStringEx
    cmp eax,r12d
    jne .insert
    dec ebp
    jmp .scan
.insert:
    mov ecx,ebx
    mov edx,ebp
    call rotateSlots
    inc ebx
    jmp .outer
.commit:
    call commitOrder
.out:
    done

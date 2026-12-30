; All views use the same WndProc but receive client-local coordinates. During
; capture the originating HWND, not the window under the cursor, gets events.
section .rdata
wstr mFocus, '切换到此客户端'
wstr mArrange, '重新平铺全部小窗'
wstr mCols, '切换平铺列数    C'
wstr mLarge, '放大    +'
wstr mSmall, '缩小    −'
wstr mHover, '悬停放大 2×'
wstr mDemo, '飞船演示    D'
wstr mHelp, '左拖「整组」一起移动  ·  右拖单窗'
wstr mExit, '退出 BYTE    Esc'

%macro item 3
    mov rcx,rbx
    mov edx,%1
    mov r8d,%2
    lea r9,[%3]
    call AppendMenuW
%endmacro
proc64 popup
    mov rdi,rcx
    mov ebp,edx
    mov r12d,r8d
    call closePeek
    cmp r12d,1
    jne .main
    mov ecx,ebp
    call orderMenu
    test rax,rax
    jz .out
    mov rbx,rax
    jmp .show
.main:
    call CreatePopupMenu
    test rax,rax
    jz .out
    mov rbx,rax
    item 0,1,mFocus
    mov ecx,ebp
    call orderMenu
    test rax,rax
    jz .rest
    mov rsi,rax
    mov rcx,rbx
    mov edx,0x10                    ; MF_POPUP takes a pointer-sized menu ID
    mov r8,rax
    lea r9,[mOrder]
    call AppendMenuW
    test eax,eax
    jnz .rest
    mov rcx,rsi
    call DestroyMenu
.rest:
    item 0x800,0,mHelp
    item 0,2,mArrange
    item 0,3,mCols
    item 0,4,mLarge
    item 0,5,mSmall
    mov esi,[noPeek]
    xor esi,1
    shl esi,3
    item esi,6,mHover
    mov esi,[pinned]
    shl esi,3
    item esi,7,mDemo
    item 0x800,0,mHelp
    item 3,0,mHelp
    item 0,8,mExit
.show:
    lea rcx,[rsp+96]
    call GetCursorPos
    mov dword [menuOpen],1
    mov rcx,rbx
    mov edx,0x182                   ; TPM_RETURNCMD | NONOTIFY | RIGHTBUTTON
    mov r8d,[rsp+96]
    mov r9d,[rsp+100]
    mov qword [rsp+32],0
    mov [rsp+40],rdi
    mov qword [rsp+48],0
    call TrackPopupMenu
    mov dword [menuOpen],0
    mov esi,eax
    mov rcx,rbx
    call DestroyMenu
    mov eax,esi
.out:
    done

; ecx/edx: signed desktop point, eax: destination index or -1.
proc64 hit
    lea rsi,[deck]
    xor eax,eax
.loop:
    cmp eax,[n]
    jae .miss
    mov rdi,[rsi+rax*8]
    mov r8d,ecx
    sub r8d,[rdi+Tile.x]
    mov r9d,[cellW]
    add r9d,4
    cmp r8d,r9d
    jae .next
    mov r8d,edx
    sub r8d,[rdi+Tile.y]
    mov r9d,[cellH]
    add r9d,BAR+4
    cmp r8d,r9d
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
    test eax,eax
    jz .out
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

; Input is a packed client POINT. The number badge doubles as a compact
; sort button, even at the very smallest automatic tile size.
proc64 captionHit
    xor eax,eax
    movsx edx,cx
    sar ecx,16
    sub ecx,[cellH]
    sub ecx,2
    cmp ecx,BAR
    jae .out
    mov eax,1
    cmp edx,34
    jl .out
    mov ecx,[cellW]
    add ecx,2
    sub ecx,edx
    mov eax,3
    cmp dword [cellW],MORE_MIN
    jb .grip
    sub ecx,MORE_W
    cmp ecx,0
    jle .out
.grip:
    dec eax
    cmp ecx,GRIP_W
    jle .out
    xor eax,eax
    cmp dword [cellW],SORT_MIN
    jb .out
    cmp ecx,GRIP_W+SORT_W
    setle al
.out:
    done

; Incremental deltas are relative to the clicked point inside a moving view.
; Shift is latched on press, so releasing it mid-drag cannot split the group.
proc64 moveViews
    mov esi,ecx
    mov edi,edx
    mov eax,ecx
    or eax,edx
    jz .done
    lea rbp,[deck]
    xor ebx,ebx
    cmp dword [groupMove],0
    je .loop
    add [winX],esi
    add [winY],edi
.loop:
    mov r12,[rbp+rbx*8]
    cmp dword [groupMove],0
    jne .move
    cmp ebx,[pressed]
    jne .next
    mov dword [r12+Tile.free],1
.move:
    add [r12+Tile.x],esi
    add [r12+Tile.y],edi
    mov rcx,[r12+Tile.view]
    xor edx,edx
    mov r8d,[r12+Tile.x]
    mov r9d,[r12+Tile.y]
    mov qword [rsp+32],0
    mov qword [rsp+40],0
    mov qword [rsp+48],0x15         ; NOSIZE | NOZORDER | NOACTIVATE
    call SetWindowPos
.next:
    inc ebx
    cmp ebx,[n]
    jb .loop
.done:
    done

proc64 windowProc
    mov rbx,rcx
    mov edi,edx
    mov rsi,r8
    mov rbp,r9
    cmp rbx,[panel]
    jne .view
    cmp edi,WM_TIMER
    je .tick
    cmp edi,WM_DISPLAYCHANGE
    je .display
    cmp edi,WM_DESTROY
    je .destroy
    jmp .default
.view:
    cmp rbx,[peek]
    jne .lookup
    cmp edi,0x84                    ; WM_NCHITTEST
    je .transparent
    mov r12,[peekTile]
    cmp edi,WM_PAINT
    je .paint
    jmp .default
.lookup:
    lea rax,[deck]
    xor r13d,r13d
.find:
    cmp r13d,[n]
    jae .default
    mov r12,[rax+r13*8]
    cmp [r12+Tile.view],rbx
    je .dispatch
    inc r13d
    jmp .find
.dispatch:
    cmp edi,WM_PAINT
    je .paint
    cmp edi,WM_ERASEBKGND
    je .one
    cmp edi,WM_MOUSELEAVE
    je .leave
    cmp edi,WM_MOUSEHOVER
    je .peek
    cmp edi,WM_CLOSE
    je .close
    cmp edi,WM_CAPTURECHANGED
    je .cancel
    cmp dword [menuOpen],0
    jne .default
    cmp edi,WM_MOUSEMOVE
    je .move
    cmp edi,WM_LBUTTONUP
    je .up
    cmp edi,WM_RBUTTONUP
    je .up
    cmp dword [pressed],0
    jge .default
    cmp edi,WM_LBUTTONDOWN
    je .down
    cmp edi,WM_RBUTTONDOWN
    je .down
    cmp edi,WM_MOUSEWHEEL
    je .wheel
    cmp edi,WM_KEYDOWN
    je .key
.default:
    mov rcx,rbx
    mov edx,edi
    mov r8,rsi
    mov r9,rbp
    call DefWindowProcW
    jmp .out
.paint:
    mov rcx,rbx
    mov rdx,r12
    call paint
    jmp .zero
.tick:
    cmp dword [menuOpen],0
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
.display:
    cmp dword [n],0
    je .zero
    call layout
    jmp .zero
.key:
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
    call closePeek
    mov [pressed],r13d
    mov [moving],edi
    mov dword [dragging],0
    mov dword [button],0
    cmp edi,WM_RBUTTONDOWN
    je .right
    mov ecx,ebp
    call captionHit
    mov [button],eax
    xor esi,esi
    cmp eax,2
    sete sil
    jmp .latch
.right:
    and esi,4                      ; MK_SHIFT
.latch:
    mov [groupMove],esi
    movsx eax,bp
    mov [dragOrigin],eax
    sar ebp,16
    mov [dragOrigin+4],ebp
    mov rcx,rbx
    call SetCapture
    cmp dword [groupMove],0
    je .zero
    invalidate
    jmp .zero
.move:
    cmp dword [pressed],0
    jl .track
    cmp [pressed],r13d
    jne .zero
    jmp .gesture
.up:
    cmp [pressed],r13d
    jne .zero
    lea eax,[rdi-1]
    cmp eax,[moving]
    jne .zero
.gesture:
    movsx r14d,bp
    mov r15d,ebp
    sar r15d,16
    mov ecx,r14d
    mov edx,r15d
    sub ecx,[dragOrigin]
    sub edx,[dragOrigin+4]
    cmp dword [dragging],0
    jne .drag
    lea eax,[rcx+3]
    cmp eax,6
    ja .drag
    lea eax,[rdx+3]
    cmp eax,6
    jbe .finish
.drag:
    mov dword [dragging],1
    cmp dword [groupMove],0
    jne .translate
    cmp dword [moving],WM_RBUTTONDOWN
    jne .sort
.translate:
    call moveViews
    jmp .finish
.sort:
    mov ecx,[r12+Tile.x]
    add ecx,r14d
    mov edx,[r12+Tile.y]
    add edx,r15d
    call hit
    cmp eax,[hover]
    je .finish
    mov [hover],eax
    invalidate
.finish:
    cmp edi,WM_MOUSEMOVE
    je .zero
    ; Consume before release: WM_CAPTURECHANGED is synchronous.
    mov r14d,[hover]
    mov r15d,[dragging]
    mov dword [pressed],-1
    mov dword [moving],0
    mov dword [hover],-1
    call ReleaseCapture
    invalidate
    test r15d,r15d
    jz .click
    cmp dword [groupMove],0
    jne .commitGroup
    cmp edi,WM_RBUTTONUP
    je .commitMove
    cmp r14d,[n]
    jae .zero
    mov ecx,r13d
    lea edx,[r14+CMD_SLOT]
    call applyOrder
    jmp .zero
.commitGroup:
    call fitGroup
.commitMove:
    call layout
    call rememberPositions
    call saveLayout
    jmp .zero
.click:
    cmp edi,WM_RBUTTONUP
    je .menu
    cmp dword [button],0
    je .focus
.menu:
    mov rcx,rbx
    mov edx,r13d
    mov r8d,[button]
    call popup
    cmp eax,CMD_UP
    jb .mainCommand
    mov edx,eax
    mov ecx,r13d
    call applyOrder
    jmp .zero
.mainCommand:
    cmp eax,1
    je .focus
    cmp eax,2
    je .arrange
    cmp eax,3
    je .columns
    cmp eax,4
    je .plus
    cmp eax,5
    je .minus
    cmp eax,6
    je .togglePeek
    cmp eax,7
    je .demo
    cmp eax,8
    je .close
    jmp .zero
.focus:
    mov ecx,r13d
    call focusTile
    jmp .zero
.cancel:
    cmp [pressed],r13d
    jne .zero
    mov dword [moving],0
    mov dword [pressed],-1
    mov dword [hover],-1
    cmp dword [groupMove],0
    jne .commitGroup
    jmp .commitMove
.track:
    mov ecx,ebp
    call captionHit
    test eax,eax
    jz .picture
    mov edx,32649                   ; IDC_HAND
    cmp eax,2
    jne .cursor
    mov edx,32646                   ; IDC_SIZEALL
.cursor:
    xor ecx,ecx
    call LoadCursorW
    mov rcx,rax
    call SetCursor
    jmp .leave
.picture:
    cmp dword [noPeek],0
    jne .zero
    cmp [peekTile],r12
    je .zero
    mov dword [rsp+96],24
    mov dword [rsp+100],3            ; TME_HOVER | TME_LEAVE
    mov [rsp+104],rbx
    mov dword [rsp+112],350
    lea rcx,[rsp+96]
    call TrackMouseEvent
    jmp .zero
.peek:
    mov ecx,ebp
    call captionHit
    test eax,eax
    jnz .zero
    cmp dword [pressed],0
    jge .zero
    cmp dword [menuOpen],0
    jne .zero
    mov rcx,r12
    call openPeek
    jmp .zero
.leave:
    cmp [peekTile],r12
    jne .zero
    call closePeek
    jmp .zero
.togglePeek:
    xor dword [noPeek],1
    call saveLayout
    jmp .zero
.demo:
    xor dword [pinned],1
    call refresh
    invalidate
    jmp .zero
.wheel:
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
    jbe .arrange
.reset:
    mov dword [columns],1
.arrange:
    lea rsi,[deck]
    mov ecx,[n]
.clear:
    lodsq
    mov dword [rax+Tile.free],0
    loop .clear
    jmp .commitMove
.resize:
    call layout
    call saveLayout
    jmp .zero
.close:
    mov rcx,[panel]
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
.transparent:
    mov eax,-1
    jmp .out
.one:
    mov eax,1
    jmp .out
.zero:
    xor eax,eax
.out:
    done

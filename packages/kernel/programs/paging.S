# Paging: virtual memory with Sv32, and pages handed out on demand.
#
# Machine mode (M) hands page faults and user system calls to supervisor mode
# (S), the kernel's mode, then drops to S. The kernel builds a two-level page
# table, turns translation on by writing satp, maps one page of user code at
# virtual 0x0040_0000, and drops to user mode (U).
#
# The user program writes to three pages at 0x0080_0000 that nobody has
# mapped. Each first touch is a page fault: the kernel takes a free page,
# maps it, and returns to the same instruction, which now succeeds. Then the
# program reads address 0x10, which is never mapped, and the kernel stops it.
#
# Sv32 in one line: a virtual address is VPN[1] (10 bits) | VPN[0] (10 bits) |
# offset (12 bits). satp points at the root table; root[VPN[1]] is either a
# 4 MiB "superpage" or points at a second table, whose entry [VPN[0]] maps a
# 4 KiB page. Each entry (PTE) is the physical page number << 10 | flags:
# V valid, R read, W write, X execute, U user, A accessed, D dirty.

  .equ V, 1 << 0
  .equ R, 1 << 1
  .equ W, 1 << 2
  .equ X, 1 << 3
  .equ U, 1 << 4
  .equ A, 1 << 6
  .equ D, 1 << 7
  .equ POWER, 0x00100000
  .equ USER_CODE, 0x00400000
  .equ USER_DATA, 0x00800000

  .section .text.boot
  .globl _start
_start:
  la sp, k_stack_top
  la t0, m_trap
  csrw mtvec, t0
  # Delegate to S: instruction, load and store page faults (12, 13, 15) and
  # ecall from user mode (8). Everything else still comes to machine mode.
  li t0, (1 << 12) | (1 << 13) | (1 << 15) | (1 << 8)
  csrw medeleg, t0
  la t0, kernel_main
  csrw mepc, t0
  li t0, 3 << 11
  csrc mstatus, t0
  li t0, 1 << 11                    # MPP = 1: supervisor mode
  csrs mstatus, t0
  mret

# Machine mode only sees what is not delegated: here, the kernel's request to
# power off (an ecall from S, cause 9), or something unexpected.
m_trap:
  csrr t0, mcause
  li t1, 9
  bne t0, t1, 1f
  li t0, POWER
  li t1, 0x5555
  sw t1, 0(t0)
1:
  li t0, POWER
  li t1, 0x3333 | (1 << 16)
  sw t1, 0(t0)
  j .

# ------------------------------------------------------------------ the kernel (S mode)

kernel_main:
  la t0, s_trap
  csrw stvec, t0

  # The kernel maps itself 1:1 with a superpage: root[0x80000000 >> 22] = RAM, R W X.
  la s0, root
  li t0, 0x80000000
  srli t1, t0, 22
  slli t1, t1, 2
  add t1, s0, t1
  srli t2, t0, 12
  slli t2, t2, 10
  ori t2, t2, V | R | W | X | A | D
  sw t2, 0(t1)
  # And the UART's 4 MiB, so the kernel can still print: root[0x10000000 >> 22].
  li t0, 0x10000000
  srli t1, t0, 22
  slli t1, t1, 2
  add t1, s0, t1
  srli t2, t0, 12
  slli t2, t2, 10
  ori t2, t2, V | R | W | A | D
  sw t2, 0(t1)
  # User code: root[1] -> the second-level table, whose entry 0 maps user_code.
  la t0, level0
  srli t2, t0, 12
  slli t2, t2, 10
  ori t2, t2, V                     # V without R, W or X: a pointer to the next level
  sw t2, 4(s0)                      # root[USER_CODE >> 22 = 1]
  la t1, user_code
  srli t2, t1, 12
  slli t2, t2, 10
  ori t2, t2, V | R | X | U
  sw t2, 0(t0)                      # level0[(USER_CODE >> 12) & 0x3FF = 0]
  # User data: root[2] -> a second table, empty for now: pages are added on demand.
  la t0, level0_data
  srli t2, t0, 12
  slli t2, t2, 10
  ori t2, t2, V
  sw t2, 8(s0)                      # root[USER_DATA >> 22 = 2]

  # Translation on: satp = mode Sv32 (top bit) | the root's physical page number.
  srli t0, s0, 12
  li t1, 1 << 31
  or t0, t0, t1
  csrw satp, t0
  sfence.vma

  la a0, msg_on
  call puts

  # Into user mode at USER_CODE: sret goes to sepc in the mode in sstatus.SPP.
  li t0, USER_CODE
  csrw sepc, t0
  li t0, 1 << 8
  csrc sstatus, t0                  # SPP = 0: user mode
  li sp, 0                          # the user program sets its own stack
  sret

# The supervisor trap handler. Page faults and user system calls land here.
s_trap:
  csrw sscratch, sp
  la sp, k_stack_top
  addi sp, sp, -32
  sw ra, 0(sp)
  sw a0, 4(sp)
  sw a1, 8(sp)
  sw t0, 12(sp)
  sw t1, 16(sp)
  sw t2, 20(sp)

  csrr t0, scause
  li t1, 8
  beq t0, t1, s_syscall
  li t1, 15                         # store page fault
  beq t0, t1, s_fault
  li t1, 13                         # load page fault
  beq t0, t1, s_fault
  j s_kill

s_fault:
  csrr a0, stval                    # the address that faulted
  li t0, USER_DATA
  bltu a0, t0, s_kill               # only the data area is handed out on demand
  li t0, USER_DATA + 0x400000
  bgeu a0, t0, s_kill

  la a0, msg_fault
  call puts
  csrr a0, stval
  call putx

  # Take the next free page (a bump allocator) and clear it.
  la t0, next_free
  lw t1, 0(t0)
  sw t1, 24(sp)                     # keep it: the print routines use t0-t2
  li t2, 4096
  add t2, t1, t2
  sw t2, 0(t0)
  mv t0, t1
1:
  sw zero, 0(t0)
  addi t0, t0, 4
  bne t0, t2, 1b

  la a0, msg_mapped
  call puts
  lw a0, 24(sp)
  call putx
  li a0, '\n'
  call putc

  # Map it: root[2] already points at level0_data, so the entry is level0_data[VPN[0]].
  csrr t0, stval
  srli t0, t0, 12
  andi t0, t0, 0x3FF
  slli t0, t0, 2
  la t2, level0_data
  add t0, t2, t0
  lw t1, 24(sp)
  srli t1, t1, 12
  slli t1, t1, 10
  ori t1, t1, V | R | W | U
  sw t1, 0(t0)
  sfence.vma                        # forget any old translation of that page
  j s_return                        # sepc still points at the faulting store: try again

s_syscall:
  lw a0, 4(sp)
  li t0, 2
  beq a7, t0, 1f
  # 3: exit. Ask machine mode to power off (an ecall from S: cause 9).
  la a0, msg_exit
  call puts
  ecall
1:
  # 2: print a number.
  call putn
  li a0, '\n'
  call putc
  csrr t0, sepc
  addi t0, t0, 4
  csrw sepc, t0
  j s_return

s_kill:
  la a0, msg_kill
  call puts
  csrr a0, scause
  call putn
  la a0, msg_addr
  call puts
  csrr a0, stval
  call putx
  la a0, msg_kill_end
  call puts
  ecall                             # power off

s_return:
  lw ra, 0(sp)
  lw a0, 4(sp)
  lw a1, 8(sp)
  lw t0, 12(sp)
  lw t1, 16(sp)
  lw t2, 20(sp)
  csrr sp, sscratch
  sret

# ------------------------------------------------------------------ the user program

# Linked here, but runs at virtual USER_CODE: it only jumps relative to itself.
  .balign 4096
user_code:
  li s0, USER_DATA
  li s1, 3                          # three pages
  li s2, 0
1:
  addi s2, s2, 100
  sw s2, 0(s0)                      # the first touch of each page faults
  sw s2, 4(s0)                      # the second does not
  li t0, 4096
  add s0, s0, t0
  addi s1, s1, -1
  bnez s1, 1b

  # Read back the three pages: 100 + 200 + 300.
  li s0, USER_DATA
  li t1, 4096
  lw a0, 0(s0)
  add s0, s0, t1
  lw t0, 0(s0)
  add a0, a0, t0
  add s0, s0, t1
  lw t0, 0(s0)
  add a0, a0, t0
  li a7, 2                          # print a number
  ecall

  li t0, 0x10
  lw t1, 0(t0)                      # never mapped: the kernel stops the program
  li a7, 3
  ecall
  .balign 4096

  .section .rodata
msg_on:       .asciz "Kernel: paging is on. Starting the user program at 0x00400000.\n"
msg_fault: .asciz "Page fault at "
msg_mapped:   .asciz ": mapped the free page at "
msg_exit:     .asciz "Exit.\n"
msg_kill: .asciz "Kernel: user program stopped. scause "
msg_addr:     .asciz ", address "
msg_kill_end: .asciz ". Powering off.\n"

  .data
  .align 2
next_free: .word free_pages

  .bss
  .balign 4096
root:   .space 4096
level0: .space 4096
level0_data: .space 4096
free_pages: .space 4 * 4096
  .space 4096
k_stack_top:

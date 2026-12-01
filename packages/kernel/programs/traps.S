# Traps: machine mode, user mode, and the ways between them.
#
# The machine starts in machine mode (M), the most privileged. This program
# sets a trap handler and a timer, then drops to user mode (U) with `mret`.
# From then on, every way back to M is a trap:
#   - an `ecall` (a system call: write, print a number, exit),
#   - an illegal instruction (user mode may not read machine registers),
#   - a timer interrupt, which can stop the user program anywhere.
# The trap handler saves the user's registers, looks at mcause, does the work
# and returns with `mret` to where mepc points.

  .equ CLINT_MTIMECMP, 0x02004000
  .equ CLINT_MTIME,    0x0200bff8
  .equ POWER,          0x00100000
  .equ TICK,           2000          # timer interval, in machine ticks

  .section .text.boot
  .globl _start
_start:
  la sp, m_stack_top
  la t0, m_trap
  csrw mtvec, t0                    # traps go to m_trap, in machine mode
  csrw mscratch, sp                 # the trap handler's own stack

  la a0, msg_boot
  call puts

  # The timer: interrupt when mtime reaches mtimecmp.
  li t0, CLINT_MTIME
  lw t1, 0(t0)
  addi t1, t1, TICK
  li t0, CLINT_MTIMECMP
  sw t1, 0(t0)
  sw zero, 4(t0)
  li t0, 1 << 7                     # MTIE: machine timer interrupts on
  csrw mie, t0

  # Drop to user mode: mret "returns" to mepc in the mode held in mstatus.MPP.
  la t0, user_main
  csrw mepc, t0
  li t0, 3 << 11
  csrc mstatus, t0                  # MPP = 0: user mode
  la sp, u_stack_top
  mret

# ------------------------------------------------------------------ user mode

user_main:
  la a0, msg_hello
  li a1, msg_hello_end - msg_hello
  li a7, 1                          # system call 1: write(string, length)
  ecall

  # Some work, long enough for the timer to interrupt it a few times.
  li s0, 0                          # sum
  li s1, 1
  li s2, 2000
1:
  add s0, s0, s1
  addi s1, s1, 1
  ble s1, s2, 1b

  la a0, msg_sum
  li a1, msg_sum_end - msg_sum
  li a7, 1
  ecall
  mv a0, s0
  li a7, 2                          # system call 2: print a number
  ecall

  # User mode may not read machine registers: this traps as an illegal instruction.
  csrr t0, mstatus

  la a0, msg_after
  li a1, msg_after_end - msg_after
  li a7, 1
  ecall

  li a0, 0
  li a7, 3                          # system call 3: exit
  ecall
  j .                               # never reached

# ------------------------------------------------------------------ the trap handler

m_trap:
  csrrw sp, mscratch, sp            # swap to the handler's stack
  addi sp, sp, -64
  sw ra, 0(sp)
  sw t0, 4(sp)
  sw t1, 8(sp)
  sw t2, 12(sp)
  sw a0, 16(sp)
  sw a1, 20(sp)
  sw a2, 24(sp)

  csrr t0, mcause
  bltz t0, interrupt                # the top bit marks an interrupt
  li t1, 8
  beq t0, t1, syscall               # 8: ecall from user mode
  li t1, 2
  beq t0, t1, illegal               # 2: illegal instruction
  la a0, msg_unexpected               # anything else: stop
  call puts
  li t0, POWER
  li t1, 0x3333 | (1 << 16)
  sw t1, 0(t0)
  j .

interrupt:
  # Timer: count it and set the next one.
  la t0, ticks
  lw t1, 0(t0)
  addi t1, t1, 1
  sw t1, 0(t0)
  li t0, CLINT_MTIMECMP
  lw t1, 0(t0)
  addi t1, t1, TICK
  sw t1, 0(t0)
  j done                            # mepc still points at the interrupted instruction

illegal:
  la a0, msg_illegal
  call puts
  csrr a0, mtval                    # the instruction itself
  call putx
  la a0, msg_at
  call puts
  csrr a0, mepc
  call putx
  li a0, '\n'
  call putc
  j skip

syscall:
  lw a0, 16(sp)                     # the user's a0 and a1
  lw a1, 20(sp)
  li t1, 1
  beq a7, t1, sys_write
  li t1, 2
  beq a7, t1, sys_putn
  # exit
  la a0, msg_exit
  call puts
  la t0, ticks
  lw a0, 0(t0)
  call putn
  la a0, msg_bye
  call puts
  li t0, POWER
  li t1, 0x5555
  sw t1, 0(t0)
  j .

sys_write:
  # Machine mode reads the user's memory directly: no paging here.
  li t0, 0x10000000
1:
  beqz a1, skip
  lbu t1, 0(a0)
  sb t1, 0(t0)
  addi a0, a0, 1
  addi a1, a1, -1
  j 1b

sys_putn:
  call putn
  li a0, '\n'
  call putc

skip:
  csrr t0, mepc                     # return past the instruction that trapped
  addi t0, t0, 4
  csrw mepc, t0
done:
  lw ra, 0(sp)
  lw t0, 4(sp)
  lw t1, 8(sp)
  lw t2, 12(sp)
  lw a0, 16(sp)
  lw a1, 20(sp)
  lw a2, 24(sp)
  addi sp, sp, 64
  csrrw sp, mscratch, sp            # back to the user's stack
  mret

  .section .rodata
msg_boot:       .asciz "Booting in machine mode. Dropping to user mode.\n"
msg_hello:      .ascii "Hello from user mode!\n"
msg_hello_end:
msg_sum:        .ascii "1 + 2 + ... + 2000 = "
msg_sum_end:
msg_after:      .ascii "Back in user mode after the illegal instruction.\n"
msg_after_end:
msg_illegal:    .asciz "Trap: illegal instruction "
msg_at:         .asciz " at "
msg_exit:       .asciz "Exit. Timer interrupts while user mode ran: "
msg_bye:        .asciz "\nPowering off.\n"
msg_unexpected: .asciz "Unexpected trap. Powering off.\n"

  .bss
  .align 4
ticks:  .word 0
  .align 12
  .space 4096
m_stack_top:
  .space 4096
u_stack_top:

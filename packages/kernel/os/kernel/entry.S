# Glass OS: the first instructions, and everything that runs in machine mode.
#
# The hart starts in machine mode at _start. Machine mode here is a very small
# firmware, in the spirit of RISC-V's SBI: it hands every trap and interrupt it
# can to the supervisor (the kernel), keeps the timer (which only machine mode
# can set), and powers the machine off when asked. Then it drops to supervisor
# mode at kmain and only ever comes back for an ecall or a timer interrupt.
#
# The kernel's requests (ecall from supervisor mode, a7 = what):
#   a7 = 0  set_timer: interrupt the kernel after a0 ticks (0: never)
#   a7 = 8  shutdown: power off, with failure code a0 (0: success)

  .section .text.boot
  .globl _start
_start:
  la sp, mstack_top
  csrw mscratch, sp

  # Every exception goes to the supervisor, except its own ecalls (cause 9).
  li t0, 0xB1FF                 # causes 0-8, 12, 13, 15
  csrw medeleg, t0
  # ...and its interrupts: software, timer and external.
  li t0, (1 << 1) | (1 << 5) | (1 << 9)
  csrw mideleg, t0

  la t0, mtrap
  csrw mtvec, t0
  li t0, 1 << 7                 # MTIE: machine timer interrupts on (they come here first)
  csrw mie, t0
  li t0, 7
  csrw mcounteren, t0           # the supervisor may read cycle, time and instret
  la t0, CLINT_MTIMECMP_HI      # no timer until the kernel asks
  li t1, -1
  sw t1, 0(t0)
  sw t1, -4(t0)

  # mret to kmain in supervisor mode, with paging off and on the kernel's boot stack.
  li t0, 1 << 11                # MPP = supervisor
  csrw mstatus, t0
  la t0, kmain
  csrw mepc, t0
  la sp, kstack0_top
  mret

  .equ CLINT_MTIMECMP_HI, 0x02004004
  .equ CLINT_MTIME, 0x0200BFF8
  .equ POWER, 0x00100000

# A trap in machine mode: the timer, or an ecall from the kernel.
  .align 4
mtrap:
  csrrw sp, mscratch, sp        # sp = the machine-mode stack
  addi sp, sp, -16
  sw t0, 0(sp)
  sw t1, 4(sp)
  sw t2, 8(sp)

  csrr t0, mcause
  bltz t0, mtimer

  # ecall from supervisor mode
  csrr t1, mepc
  addi t1, t1, 4
  csrw mepc, t1
  li t1, 8
  beq a7, t1, mshutdown
  bnez a7, mdone

  # set_timer(a0): mtimecmp = mtime + a0, and the kernel's timer interrupt, if any, is taken back.
  li t0, CLINT_MTIMECMP_HI
  li t1, -1
  sw t1, 0(t0)                  # first the high word: never fire halfway through
  beqz a0, mtimer_never
  li t1, CLINT_MTIME
  lw t2, 0(t1)                  # mtime's low word (the machine runs for less than 2^32 ticks between calls)
  lw t1, 4(t1)
  add t2, t2, a0
  sltu a0, t2, a0               # carry
  add t1, t1, a0
  sw t2, -4(t0)
  sw t1, 0(t0)
  li t1, 1 << 7
  csrs mie, t1
  j mtimer_off
mtimer_never:
  sw t1, -4(t0)                 # and the low word: all ones is "never"
mtimer_off:
  li t1, 1 << 5
  csrc mip, t1                  # STIP off
  li a0, 0
  j mdone

mtimer:
  # The machine timer went off: pass it on as the supervisor's timer
  # interrupt, and stop it ringing here until the kernel sets it again.
  li t1, 1 << 5
  csrs mip, t1                  # STIP
  li t1, 1 << 7
  csrc mie, t1                  # MTIE off
  j mdone

mshutdown:
  li t0, POWER
  li t1, 0x5555
  beqz a0, 1f
  slli t1, a0, 16
  li t2, 0x3333
  or t1, t1, t2
1:
  sw t1, 0(t0)
2:
  j 2b

mdone:
  lw t0, 0(sp)
  lw t1, 4(sp)
  lw t2, 8(sp)
  addi sp, sp, 16
  csrrw sp, mscratch, sp
  mret

  .section .bss
  .align 4
  .space 256
mstack_top:
  .align 12
  .space 4096
  .globl kstack0_top
kstack0_top:

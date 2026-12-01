# Glass OS: the way into the kernel from a trap, and the way back to a user program.
#
# stvec points at trapvec whatever mode the hart is in. sscratch tells the two
# cases apart: while a user program runs it holds the top of that process's
# kernel stack; while the kernel runs it holds 0.

  .section .text
  .globl trapvec
  .align 4
trapvec:
  csrrw sp, sscratch, sp        # swap: sp = kernel stack top (or 0), sscratch = the old sp
  beqz sp, from_kernel

  # From a user program. Save all its registers in a trapframe at the top of the
  # kernel stack: x(n) at 4*n, and the pc in x0's slot.
  addi sp, sp, -128
  sw x1, 4(sp)
  sw x3, 12(sp)
  sw x4, 16(sp)
  sw x5, 20(sp)
  sw x6, 24(sp)
  sw x7, 28(sp)
  sw x8, 32(sp)
  sw x9, 36(sp)
  sw x10, 40(sp)
  sw x11, 44(sp)
  sw x12, 48(sp)
  sw x13, 52(sp)
  sw x14, 56(sp)
  sw x15, 60(sp)
  sw x16, 64(sp)
  sw x17, 68(sp)
  sw x18, 72(sp)
  sw x19, 76(sp)
  sw x20, 80(sp)
  sw x21, 84(sp)
  sw x22, 88(sp)
  sw x23, 92(sp)
  sw x24, 96(sp)
  sw x25, 100(sp)
  sw x26, 104(sp)
  sw x27, 108(sp)
  sw x28, 112(sp)
  sw x29, 116(sp)
  sw x30, 120(sp)
  sw x31, 124(sp)
  csrr t0, sscratch
  sw t0, 8(sp)                  # the user's sp
  csrr t0, sepc
  sw t0, 0(sp)
  csrw sscratch, zero           # now in the kernel
  mv a0, sp                     # usertrap(tf)
  call usertrap                 # never returns: it ends in usertrapret

# userret(tf): back to the user program whose trapframe is at a0.
  .globl userret
userret:
  addi t0, a0, 128
  csrw sscratch, t0             # its kernel stack, for the next trap
  lw t0, 0(a0)
  csrw sepc, t0
  lw x1, 4(a0)
  lw x2, 8(a0)
  lw x3, 12(a0)
  lw x4, 16(a0)
  lw x5, 20(a0)
  lw x6, 24(a0)
  lw x7, 28(a0)
  lw x8, 32(a0)
  lw x9, 36(a0)
  lw x11, 44(a0)
  lw x12, 48(a0)
  lw x13, 52(a0)
  lw x14, 56(a0)
  lw x15, 60(a0)
  lw x16, 64(a0)
  lw x17, 68(a0)
  lw x18, 72(a0)
  lw x19, 76(a0)
  lw x20, 80(a0)
  lw x21, 84(a0)
  lw x22, 88(a0)
  lw x23, 92(a0)
  lw x24, 96(a0)
  lw x25, 100(a0)
  lw x26, 104(a0)
  lw x27, 108(a0)
  lw x28, 112(a0)
  lw x29, 116(a0)
  lw x30, 120(a0)
  lw x31, 124(a0)
  lw x10, 40(a0)
  sret

# A trap while the kernel itself runs: an interrupt while the scheduler waits,
# or a fault, which is a bug. Save what a C call may change and call kerneltrap.
from_kernel:
  csrrw sp, sscratch, sp        # swap back: sp = the kernel's own, sscratch = 0
  addi sp, sp, -64
  sw ra, 0(sp)
  sw t0, 4(sp)
  sw t1, 8(sp)
  sw t2, 12(sp)
  sw a0, 16(sp)
  sw a1, 20(sp)
  sw a2, 24(sp)
  sw a3, 28(sp)
  sw a4, 32(sp)
  sw a5, 36(sp)
  sw a6, 40(sp)
  sw a7, 44(sp)
  sw t3, 48(sp)
  sw t4, 52(sp)
  sw t5, 56(sp)
  sw t6, 60(sp)
  call kerneltrap
  lw ra, 0(sp)
  lw t0, 4(sp)
  lw t1, 8(sp)
  lw t2, 12(sp)
  lw a0, 16(sp)
  lw a1, 20(sp)
  lw a2, 24(sp)
  lw a3, 28(sp)
  lw a4, 32(sp)
  lw a5, 36(sp)
  lw a6, 40(sp)
  lw a7, 44(sp)
  lw t3, 48(sp)
  lw t4, 52(sp)
  lw t5, 56(sp)
  lw t6, 60(sp)
  addi sp, sp, 64
  sret

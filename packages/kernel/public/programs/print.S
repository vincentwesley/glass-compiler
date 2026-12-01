# Printing to the UART (a 16550 at 0x1000_0000): the shared routines of the
# demo programs. Each prints with the UART at its physical address, so they
# work in machine mode, and in supervisor mode once that address is mapped.
# They use only a0-a2 and t0-t2.

  .equ UART, 0x10000000

  .text
  .globl putc, puts, putn, putx

# putc(a0 = character)
putc:
  li t0, UART
  sb a0, 0(t0)
  ret

# puts(a0 = address of a string ending in 0)
puts:
  li t0, UART
1:
  lbu t1, 0(a0)
  beqz t1, 2f
  sb t1, 0(t0)
  addi a0, a0, 1
  j 1b
2:
  ret

# putn(a0 = an unsigned number), in decimal
putn:
  li t0, UART
  addi sp, sp, -16
  mv t1, sp            # digits go on the stack, last digit first
  li t2, 10
1:
  remu a1, a0, t2
  addi a1, a1, '0'
  sb a1, 0(t1)
  addi t1, t1, 1
  divu a0, a0, t2
  bnez a0, 1b
2:
  addi t1, t1, -1
  lbu a1, 0(t1)
  sb a1, 0(t0)
  bne t1, sp, 2b
  addi sp, sp, 16
  ret

# putx(a0 = a number), as 0x and eight hex digits
putx:
  li t0, UART
  li a1, '0'
  sb a1, 0(t0)
  li a1, 'x'
  sb a1, 0(t0)
  li t1, 28
1:
  srl a1, a0, t1
  andi a1, a1, 15
  li t2, 10
  blt a1, t2, 2f
  addi a1, a1, 'a' - '0' - 10
2:
  addi a1, a1, '0'
  sb a1, 0(t0)
  addi t1, t1, -4
  bgez t1, 1b
  ret

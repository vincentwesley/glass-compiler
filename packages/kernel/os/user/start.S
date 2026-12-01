# Glass OS: where every C program starts. exec leaves argc in a0 and argv in
# a1, so main can be called as it is; its return value is the exit status.
  .section .text.start
  .globl _start
_start:
  call main
  li a7, 2      # SYS_exit
  ecall

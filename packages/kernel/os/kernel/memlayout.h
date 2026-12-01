// Glass OS: where things are, physically and in every address space.
//
// Physical memory (the board, see the machine's crate docs):
//   0x0200_0000  CLINT: the timer (machine mode only; the kernel asks for it by ecall)
//   0x1000_0000  UART
//   0x1000_1000  disk controller
//   0x8000_0000  RAM: the kernel's code and data from here, then free pages up to PHYSTOP
//
// Every process's address space (Sv32):
//   0x0000_0000  unmapped, so a null pointer faults
//   0x0000_1000  the program's code and data (from its ELF file), then
//                a guard page (unmapped), USTACKPAGES of stack, then the heap (sbrk)
//   0x1000_0000  the devices (kernel only, one 4 MiB superpage)
//   0x8000_0000  all of RAM (kernel only, 4 MiB superpages), at the same addresses
//
// Because the kernel is mapped at the same place in every address space, a trap
// from a user program arrives in the kernel without changing page tables.
#pragma once

#define UART0 0x10000000u
#define DISK 0x10001000u
#define KERNBASE 0x80000000u
#define RAMSIZE (16u * 1024 * 1024)
#define PHYSTOP (KERNBASE + RAMSIZE)
#define USERTOP 0x10000000u // user addresses are below this

/* Glass OS: the kernel's memory layout. The machine-mode boot code comes first,
   at the start of RAM, where the hart begins. */
OUTPUT_ARCH(riscv)
ENTRY(_start)
SECTIONS {
  . = 0x80000000;
  .text : { *(.text.boot) *(.text .text.*) }
  . = ALIGN(16);
  .rodata : { *(.srodata .srodata.*) *(.rodata .rodata.*) }
  . = ALIGN(16);
  .data : { *(.sdata .sdata.*) *(.data .data.*) }
  .bss : { *(.sbss .sbss.*) *(.bss .bss.*) *(COMMON) }
  . = ALIGN(4096);
  PROVIDE(end = .);
}

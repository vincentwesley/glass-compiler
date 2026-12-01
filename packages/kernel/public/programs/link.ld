/* The Glass Kernel demo programs: everything from the start of RAM. */
OUTPUT_ARCH("riscv")
ENTRY(_start)
SECTIONS
{
  . = 0x80000000;
  .text : { *(.text.boot) *(.text*) }
  . = ALIGN(4096);
  .rodata : { *(.rodata*) *(.srodata*) }
  . = ALIGN(4096);
  .data : { *(.data*) *(.sdata*) }
  .bss : { *(.bss*) *(.sbss*) *(COMMON) }
  . = ALIGN(4096);
  _end = .;
}

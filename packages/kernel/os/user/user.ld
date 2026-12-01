/* Glass OS: a user program's layout. Code from 0x1000 (page 0 stays unmapped,
   so a null pointer faults), then the data on a page of its own, so the code
   can be mapped read-only and the data without execute. */
OUTPUT_ARCH(riscv)
ENTRY(_start)
PHDRS { text PT_LOAD FLAGS(5); data PT_LOAD FLAGS(6); }
SECTIONS {
  . = 0x1000;
  .text : { *(.text.start) *(.text .text.*) } :text
  .rodata : { *(.srodata .srodata.*) *(.rodata .rodata.*) } :text
  . = ALIGN(4096);
  .data : { *(.sdata .sdata.*) *(.data .data.*) } :data
  .bss : { *(.sbss .sbss.*) *(.bss .bss.*) *(COMMON) } :data
  /DISCARD/ : { *(.eh_frame) *(.comment) *(.riscv.attributes) }
}

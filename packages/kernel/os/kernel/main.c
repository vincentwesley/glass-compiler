// Glass OS: the kernel starts here, in supervisor mode, with paging off.
#include "defs.h"
#include "riscv.h"

void kmain(void) {
  consoleinit();
  printf("\nGlass OS is booting on a RISC-V hart\n");
  kinit();      // the free page list
  kvminit();    // the kernel's page table
  kvminithart(); // paging on
  trapinit();   // where traps go
  procinit();
  fsinit();
  printf("%d KiB of RAM free, the disk has %d blocks\n", kfreepages() * 4, disk_blocks());
  userinit();   // the first process, which runs /init
  scheduler();
}

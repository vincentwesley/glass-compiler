// Glass OS: the disk driver. This board's disk controller copies a whole block
// between the disk and RAM the moment it is told to, so the driver is three
// register writes and a check.
#include "defs.h"
#include "fs.h"
#include "memlayout.h"

#define REG(r) ((volatile uint *)(DISK + (r)))
#define BLOCK 0x0
#define ADDR 0x4
#define CMD 0x8
#define STATUS 0xC
#define BLOCKS 0x10

void disk_rw(uint block, void *data, int write) {
  *REG(BLOCK) = block;
  *REG(ADDR) = (uint)data; // kernel addresses are physical addresses
  *REG(CMD) = write ? 2 : 1;
  if (*REG(STATUS) != 0) panic("disk: no such block");
}

uint disk_blocks(void) { return *REG(BLOCKS); }

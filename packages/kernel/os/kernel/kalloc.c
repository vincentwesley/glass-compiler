// Glass OS: physical memory, handed out a 4 KiB page at a time. Free pages
// form a list threaded through the pages themselves.
#include "defs.h"
#include "memlayout.h"
#include "riscv.h"

extern char end[]; // the first address after the kernel (from the linker script)

struct run {
  struct run *next;
};
static struct run *freelist;
static int nfree;

void kinit(void) {
  // RAM starts out zeroed, so building the list is all there is to do.
  for (uint p = PGROUNDUP((uint)end); p + PGSIZE <= PHYSTOP; p += PGSIZE) kfree((void *)p);
}

void kfree(void *pa) {
  if ((uint)pa % PGSIZE || (uint)pa < (uint)end || (uint)pa >= PHYSTOP) panic("kfree");
  struct run *r = pa;
  r->next = freelist;
  freelist = r;
  nfree++;
}

// A zeroed page, or 0 if memory has run out.
void *kalloc(void) {
  struct run *r = freelist;
  if (r) {
    freelist = r->next;
    nfree--;
    memset(r, 0, PGSIZE); // so one process never sees what another left behind
  }
  return r;
}

int kfreepages(void) { return nfree; }

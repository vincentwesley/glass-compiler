// Glass OS: address spaces, as Sv32 page tables.
//
// A page table is one 4 KiB page of 1024 entries (the root), each pointing
// either to a second-level page of 1024 entries, or straight at a 4 MiB
// "superpage". Every address space shares the kernel's superpages, so the
// kernel can run in any of them.
#include "defs.h"
#include "memlayout.h"
#include "riscv.h"

pagetable_t kernel_pagetable;

// Maps the kernel's part of an address space: all RAM and the devices, each
// as 4 MiB superpages at their physical addresses, for the kernel only (no U bit).
static void kvmmap_into(pagetable_t pt) {
  for (uint pa = KERNBASE; pa < PHYSTOP; pa += 0x400000)
    pt[VPN(1, pa)] = PA2PTE(pa) | PTE_R | PTE_W | PTE_X | PTE_A | PTE_D | PTE_V;
  pt[VPN(1, UART0)] = PA2PTE(UART0) | PTE_R | PTE_W | PTE_A | PTE_D | PTE_V;
}

void kvminit(void) {
  kernel_pagetable = kalloc();
  kvmmap_into(kernel_pagetable);
}

// Paging on, with the kernel's page table.
void kvminithart(void) {
  csr_write(satp, MAKE_SATP(kernel_pagetable));
  sfence_vma();
}

// The level-0 entry for va, making the second-level table if alloc is set.
pte_t *walk(pagetable_t pt, uint va, int alloc) {
  if (va >= USERTOP) panic("walk");
  pte_t *pte = &pt[VPN(1, va)];
  pagetable_t next;
  if (*pte & PTE_V) {
    next = (pagetable_t)PTE2PA(*pte);
  } else {
    if (!alloc || (next = kalloc()) == 0) return 0;
    *pte = PA2PTE(next) | PTE_V; // V alone: a pointer to the next level
  }
  return &next[VPN(0, va)];
}

// The physical address a user page is at, or 0 if it is not mapped for the user.
uint walkaddr(pagetable_t pt, uint va) {
  if (va >= USERTOP) return 0;
  pte_t *pte = walk(pt, va, 0);
  if (pte == 0 || (*pte & PTE_V) == 0 || (*pte & PTE_U) == 0) return 0;
  return PTE2PA(*pte);
}

int mappages(pagetable_t pt, uint va, uint size, uint pa, int perm) {
  for (uint a = PGROUNDDOWN(va); a < va + size; a += PGSIZE, pa += PGSIZE) {
    pte_t *pte = walk(pt, a, 1);
    if (pte == 0) return -1;
    if (*pte & PTE_V) panic("mappages: remap");
    *pte = PA2PTE(pa) | perm | PTE_V;
  }
  return 0;
}

// A new address space with only the kernel in it.
pagetable_t uvmcreate(void) {
  pagetable_t pt = kalloc();
  if (pt) kvmmap_into(pt);
  return pt;
}

// Grows a process from oldsz to newsz bytes with fresh zeroed pages; returns
// newsz, or 0 if memory ran out.
uint uvmalloc(pagetable_t pt, uint oldsz, uint newsz, int perm) {
  if (newsz > USERTOP) return 0;
  for (uint a = PGROUNDUP(oldsz); a < newsz; a += PGSIZE) {
    void *mem = kalloc();
    if (mem == 0 || mappages(pt, a, PGSIZE, (uint)mem, perm | PTE_U | PTE_R) < 0) {
      if (mem) kfree(mem);
      uvmdealloc(pt, a, oldsz);
      return 0;
    }
  }
  return newsz;
}

// Shrinks a process from oldsz to newsz bytes, freeing the pages.
uint uvmdealloc(pagetable_t pt, uint oldsz, uint newsz) {
  for (uint a = PGROUNDUP(newsz); a < PGROUNDUP(oldsz); a += PGSIZE) {
    pte_t *pte = walk(pt, a, 0);
    if (pte && (*pte & PTE_V)) {
      kfree((void *)PTE2PA(*pte));
      *pte = 0;
    }
  }
  return newsz;
}

// Frees a whole address space: its user pages, its second-level tables and the root.
void uvmfree(pagetable_t pt, uint sz) {
  uvmdealloc(pt, sz, 0);
  for (uint i = 0; i < VPN(1, USERTOP); i++) {
    if (pt[i] & PTE_V) {
      kfree((void *)PTE2PA(pt[i]));
      pt[i] = 0;
    }
  }
  kfree(pt);
}

// Copies a parent's memory into a child's (fork). Unmapped pages, like the
// guard page under the stack, stay unmapped.
int uvmcopy(pagetable_t old, pagetable_t new, uint sz) {
  for (uint a = 0; a < sz; a += PGSIZE) {
    pte_t *pte = walk(old, a, 0);
    if (pte == 0 || (*pte & PTE_V) == 0) continue;
    void *mem = kalloc();
    if (mem == 0) return -1;
    memmove(mem, (void *)PTE2PA(*pte), PGSIZE);
    if (mappages(new, a, PGSIZE, (uint)mem, *pte & 0x3FF & ~(PTE_V | PTE_A | PTE_D)) < 0) {
      kfree(mem);
      return -1;
    }
  }
  return 0;
}

// Makes a page inaccessible to the user (the stack's guard page).
void uvmclear(pagetable_t pt, uint va) {
  pte_t *pte = walk(pt, va, 0);
  if (pte == 0) panic("uvmclear");
  kfree((void *)PTE2PA(*pte));
  *pte = 0;
}

// The kernel reads and writes user memory through these, which look every
// address up in the process's page table first: a bad pointer from a program
// is an error returned to it, never a fault in the kernel.
int copyout(pagetable_t pt, uint dstva, const void *src, uint len) {
  while (len > 0) {
    uint va0 = PGROUNDDOWN(dstva);
    pte_t *pte = va0 < USERTOP ? walk(pt, va0, 0) : 0;
    if (pte == 0 || (*pte & (PTE_V | PTE_U | PTE_W)) != (PTE_V | PTE_U | PTE_W)) return -1;
    uint n = PGSIZE - (dstva - va0);
    if (n > len) n = len;
    memmove((void *)(PTE2PA(*pte) + (dstva - va0)), src, n);
    len -= n;
    src = (const char *)src + n;
    dstva = va0 + PGSIZE;
  }
  return 0;
}

int copyin(pagetable_t pt, void *dst, uint srcva, uint len) {
  while (len > 0) {
    uint va0 = PGROUNDDOWN(srcva);
    uint pa0 = walkaddr(pt, va0);
    if (pa0 == 0) return -1;
    uint n = PGSIZE - (srcva - va0);
    if (n > len) n = len;
    memmove(dst, (void *)(pa0 + (srcva - va0)), n);
    len -= n;
    dst = (char *)dst + n;
    srcva = va0 + PGSIZE;
  }
  return 0;
}

// Copies a 0-terminated string of at most max bytes (with the 0).
int copyinstr(pagetable_t pt, char *dst, uint srcva, uint max) {
  while (max > 0) {
    uint va0 = PGROUNDDOWN(srcva);
    uint pa0 = walkaddr(pt, va0);
    if (pa0 == 0) return -1;
    char *p = (char *)(pa0 + (srcva - va0));
    for (uint n = PGSIZE - (srcva - va0); n > 0 && max > 0; n--, max--) {
      if ((*dst++ = *p++) == 0) return 0;
    }
    srcva = va0 + PGSIZE;
  }
  return -1;
}

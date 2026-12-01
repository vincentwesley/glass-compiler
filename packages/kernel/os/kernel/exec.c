// Glass OS: exec replaces a process's program with one read from a file.
//
// It builds the new address space beside the old one and only switches when
// everything has worked, so a failed exec returns -1 to a program that is
// still there. The new address space (see memlayout.h):
//   the ELF file's segments, from 0x1000, with the permissions they ask for;
//   an unmapped guard page, so running off the stack faults;
//   USTACKPAGES of stack, with the arguments at the top;
//   then the heap, which sbrk grows.
#include "defs.h"
#include "elf.h"
#include "file.h"
#include "param.h"
#include "proc.h"
#include "riscv.h"
#include "syscall.h"

static int flags2perm(uint flags) {
  int perm = 0;
  if (flags & ELF_PROG_FLAG_EXEC) perm |= PTE_X;
  if (flags & ELF_PROG_FLAG_WRITE) perm |= PTE_W;
  return perm;
}

// Copies a segment's bytes from the file into pages already mapped at va.
static int loadseg(pagetable_t pt, uint va, struct inode *ip, uint off, uint sz) {
  for (uint i = 0; i < sz; i += PGSIZE) {
    uint pa = walkaddr(pt, va + i);
    if (pa == 0) panic("loadseg");
    uint n = sz - i < PGSIZE ? sz - i : PGSIZE;
    if (readi(ip, 0, pa, off + i, n) != (int)n) return -1;
  }
  return 0;
}

int exec(char *path, char **argv) {
  struct proc *p = myproc();
  struct elfhdr elf;
  struct proghdr ph;
  pagetable_t pt = 0;
  uint sz = 0x1000;
  struct inode *ip = namei(path);
  if (ip == 0) return -1;
  if (ip->type != T_FILE) goto bad;
  if (readi(ip, 0, (uint)&elf, 0, sizeof(elf)) != sizeof(elf) || elf.magic != ELF_MAGIC) goto bad;
  if ((pt = uvmcreate()) == 0) goto bad;

  for (int i = 0; i < elf.phnum; i++) {
    uint off = elf.phoff + i * sizeof(ph);
    if (readi(ip, 0, (uint)&ph, off, sizeof(ph)) != sizeof(ph)) goto bad;
    if (ph.type != ELF_PROG_LOAD || ph.memsz == 0) continue;
    if (ph.memsz < ph.filesz || ph.vaddr + ph.memsz < ph.vaddr) goto bad;
    if (ph.vaddr % PGSIZE != 0 || ph.vaddr < sz) goto bad; // segments must start on fresh pages
    sz = ph.vaddr; // a gap between segments stays unmapped
    uint sz1 = uvmalloc(pt, sz, ph.vaddr + ph.memsz, flags2perm(ph.flags));
    if (sz1 == 0) goto bad;
    sz = PGROUNDUP(sz1);
    if (loadseg(pt, ph.vaddr, ip, ph.off, ph.filesz) < 0) goto bad;
  }
  iput(ip);
  ip = 0;

  // The guard page, then the stack.
  sz += PGSIZE;
  uint stackbase = sz;
  if ((sz = uvmalloc(pt, sz, sz + USTACKPAGES * PGSIZE, PTE_W)) == 0) goto bad;
  uint sp = sz;

  // The argument strings, then argv[] (0-terminated), at the top of the stack.
  uint ustack[MAXARG + 1];
  int argc;
  for (argc = 0; argv[argc]; argc++) {
    if (argc >= MAXARG) goto bad;
    sp -= strlen(argv[argc]) + 1;
    sp -= sp % 4;
    if (sp < stackbase || copyout(pt, sp, argv[argc], strlen(argv[argc]) + 1) < 0) goto bad;
    ustack[argc] = sp;
  }
  ustack[argc] = 0;
  sp -= (argc + 1) * sizeof(uint);
  sp -= sp % 16;
  if (sp < stackbase || copyout(pt, sp, ustack, (argc + 1) * sizeof(uint)) < 0) goto bad;

  // Commit: the old address space goes, the new one is the process's.
  safestrcpy(p->name, basename(path), sizeof(p->name));
  pagetable_t old = p->pagetable;
  uint oldsz = p->sz;
  p->pagetable = pt;
  p->sz = p->heap = sz;
  p->tf->epc = elf.entry;
  p->tf->TF_SP = sp;
  p->tf->TF_A1 = sp;
  csr_write(satp, MAKE_SATP(pt));
  sfence_vma();
  uvmfree(old, oldsz);
  return argc; // in a0: main's argc
bad:
  if (pt) uvmfree(pt, sz);
  if (ip) iput(ip);
  return -1;
}

// Glass OS: pipes. A pipe is a 512-byte ring in a page of its own, with a
// reading end and a writing end. A reader waits while it is empty and the
// writing end is open; a writer waits while it is full.
#include "defs.h"
#include "file.h"
#include "proc.h"

#define PIPESIZE 512

struct pipe {
  char data[PIPESIZE];
  uint nread, nwrite; // bytes read and written, ever
  int readopen, writeopen;
};

int pipealloc(struct file **f0, struct file **f1) {
  struct pipe *pi = 0;
  *f0 = *f1 = 0;
  if ((*f0 = filealloc()) == 0 || (*f1 = filealloc()) == 0 || (pi = kalloc()) == 0) {
    if (*f0) fileclose(*f0);
    if (*f1) fileclose(*f1);
    return -1;
  }
  pi->readopen = pi->writeopen = 1;
  (*f0)->type = FD_PIPE;
  (*f0)->readable = 1;
  (*f0)->pipe = pi;
  (*f1)->type = FD_PIPE;
  (*f1)->writable = 1;
  (*f1)->pipe = pi;
  return 0;
}

void pipeclose(struct pipe *pi, int writable) {
  if (writable) {
    pi->writeopen = 0;
    wakeup(&pi->nread);
  } else {
    pi->readopen = 0;
    wakeup(&pi->nwrite);
  }
  if (!pi->readopen && !pi->writeopen) kfree(pi);
}

int pipewrite(struct pipe *pi, uint addr, int n) {
  int i = 0;
  while (i < n) {
    if (!pi->readopen || myproc()->killed) return -1;
    if (pi->nwrite == pi->nread + PIPESIZE) {
      wakeup(&pi->nread);
      sleep(&pi->nwrite);
      continue;
    }
    char ch;
    if (copyin(myproc()->pagetable, &ch, addr + i, 1) < 0) break;
    pi->data[pi->nwrite++ % PIPESIZE] = ch;
    i++;
  }
  wakeup(&pi->nread);
  return i;
}

int piperead(struct pipe *pi, uint addr, int n) {
  while (pi->nread == pi->nwrite && pi->writeopen) {
    if (myproc()->killed) return -1;
    sleep(&pi->nread);
  }
  int i;
  for (i = 0; i < n && pi->nread != pi->nwrite; i++) {
    char ch = pi->data[pi->nread % PIPESIZE];
    if (copyout(myproc()->pagetable, addr + i, &ch, 1) < 0) break;
    pi->nread++;
  }
  wakeup(&pi->nwrite);
  return i;
}

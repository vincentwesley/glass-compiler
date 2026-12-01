// Glass OS: open files. A file descriptor is an index into the process's
// ofile table, which points into the system-wide table here; fork and dup
// share an entry, with its offset.
#include "defs.h"
#include "file.h"
#include "param.h"
#include "proc.h"
#include "syscall.h"

static struct file ftable[NFILE];

struct file *filealloc(void) {
  for (struct file *f = ftable; f < &ftable[NFILE]; f++) {
    if (f->ref == 0) {
      memset(f, 0, sizeof(*f));
      f->ref = 1;
      return f;
    }
  }
  return 0;
}

struct file *filedup(struct file *f) {
  if (f->ref < 1) panic("filedup");
  f->ref++;
  return f;
}

void fileclose(struct file *f) {
  if (f->ref < 1) panic("fileclose");
  if (--f->ref > 0) return;
  if (f->type == FD_PIPE) pipeclose(f->pipe, f->writable);
  else if (f->type == FD_INODE || f->type == FD_DEVICE) iput(f->ip);
  f->type = FD_NONE;
}

int filestat(struct file *f, uint addr) {
  struct stat st;
  if (f->type != FD_INODE && f->type != FD_DEVICE) return -1;
  stati(f->ip, &st);
  return copyout(myproc()->pagetable, addr, &st, sizeof(st));
}

int fileread(struct file *f, uint addr, int n) {
  if (!f->readable) return -1;
  if (f->type == FD_PIPE) return piperead(f->pipe, addr, n);
  if (f->type == FD_DEVICE) return consoleread(1, addr, n);
  if (f->type == FD_INODE) {
    int r = readi(f->ip, 1, addr, f->off, n);
    if (r > 0) f->off += r;
    return r;
  }
  return -1;
}

int filewrite(struct file *f, uint addr, int n) {
  if (!f->writable) return -1;
  if (f->type == FD_PIPE) return pipewrite(f->pipe, addr, n);
  if (f->type == FD_DEVICE) return consolewrite(1, addr, n);
  if (f->type == FD_INODE) {
    int r = writei(f->ip, 1, addr, f->off, n);
    if (r > 0) f->off += r;
    return r == n ? n : -1;
  }
  return -1;
}

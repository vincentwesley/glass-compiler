// Glass OS: system calls. A program puts the call's number in a7 and its
// arguments in a0 to a5, and runs ecall; the result comes back in a0
// (-1 for an error). Every pointer a program passes is checked by copyin and
// copyout against its own page table.
#include "defs.h"
#include "file.h"
#include "param.h"
#include "proc.h"
#include "riscv.h"
#include "syscall.h"

int argint(int n) { return myproc()->tf->regs[9 + n]; } // a0 is x10, regs[9]
uint argaddr(int n) { return (uint)argint(n); }

int fetchaddr(uint addr, uint *ip) { return copyin(myproc()->pagetable, ip, addr, sizeof(*ip)); }

int fetchstr(uint addr, char *buf, int max) {
  if (copyinstr(myproc()->pagetable, buf, addr, max) < 0) return -1;
  return strlen(buf);
}

int argstr(int n, char *buf, int max) { return fetchstr(argaddr(n), buf, max); }

// The open file behind descriptor n, or 0.
static struct file *argfd(int n, int *pfd) {
  int fd = argint(n);
  if (fd < 0 || fd >= NOFILE) return 0;
  struct file *f = myproc()->ofile[fd];
  if (f && pfd) *pfd = fd;
  return f;
}

// The lowest free descriptor, now pointing at f.
static int fdalloc(struct file *f) {
  struct proc *p = myproc();
  for (int fd = 0; fd < NOFILE; fd++) {
    if (p->ofile[fd] == 0) {
      p->ofile[fd] = f;
      return fd;
    }
  }
  return -1;
}

// ---- processes ----

static int sys_fork(void) { return fork(); }
static int sys_exit(void) { exit(argint(0)); }
static int sys_wait(void) { return wait(argaddr(0)); }
static int sys_getpid(void) { return myproc()->pid; }
static int sys_kill(void) { return kill(argint(0)); }
static int sys_uptime(void) { return ticks; }
static int sys_ps(void) { return procinfo(argaddr(0), argint(1)); }
static int sys_halt(void) {
  printf("Glass OS: powering off\n");
  sbi_shutdown(argint(0));
}
static int sys_trace(void) {
  myproc()->trace = argint(0);
  return 0;
}

// sbrk(n): grows (or shrinks) the heap by n bytes; returns where it used to end.
static int sys_sbrk(void) {
  uint addr = myproc()->sz;
  if (growproc(argint(0)) < 0) return -1;
  return addr;
}

// sleep(n): waits n timer ticks.
static int sys_sleep(void) {
  int n = argint(0);
  uint t0 = ticks;
  timer_arm();
  while (ticks - t0 < (uint)n) {
    if (myproc()->killed) return -1;
    sleep(&ticks);
  }
  return 0;
}

static int sys_exec(void) {
  char path[MAXPATH + 1], *argv[MAXARG + 1];
  // The argument strings live in one kernel page while exec builds the new stack.
  char *page = kalloc();
  if (page == 0) return -1;
  int r = -1;
  uint uargv = argaddr(1), used = 0;
  if (argstr(0, path, sizeof(path)) < 0) goto out;
  for (int i = 0;; i++) {
    uint uarg;
    if (i > MAXARG || fetchaddr(uargv + 4 * i, &uarg) < 0) goto out;
    if (uarg == 0) {
      argv[i] = 0;
      break;
    }
    argv[i] = page + used;
    int n = fetchstr(uarg, argv[i], PGSIZE - used);
    if (n < 0) goto out;
    used += n + 1;
  }
  r = exec(path, argv);
out:
  kfree(page);
  return r;
}

// ---- files ----

static int sys_read(void) {
  struct file *f = argfd(0, 0);
  int n = argint(2);
  return f && n >= 0 ? fileread(f, argaddr(1), n) : -1;
}

static int sys_write(void) {
  struct file *f = argfd(0, 0);
  int n = argint(2);
  return f && n >= 0 ? filewrite(f, argaddr(1), n) : -1;
}

static int sys_close(void) {
  int fd;
  struct file *f = argfd(0, &fd);
  if (f == 0) return -1;
  myproc()->ofile[fd] = 0;
  fileclose(f);
  return 0;
}

static int sys_dup(void) {
  struct file *f = argfd(0, 0);
  if (f == 0) return -1;
  int fd = fdalloc(f);
  if (fd >= 0) filedup(f);
  return fd;
}

static int sys_fstat(void) {
  struct file *f = argfd(0, 0);
  return f ? filestat(f, argaddr(1)) : -1;
}

static int sys_pipe(void) {
  uint fdarray = argaddr(0);
  struct file *rf, *wf;
  if (pipealloc(&rf, &wf) < 0) return -1;
  int fd[2] = {fdalloc(rf), -1};
  if (fd[0] >= 0) fd[1] = fdalloc(wf);
  if (fd[1] < 0 || copyout(myproc()->pagetable, fdarray, fd, sizeof(fd)) < 0) {
    if (fd[0] >= 0) myproc()->ofile[fd[0]] = 0;
    if (fd[1] >= 0) myproc()->ofile[fd[1]] = 0;
    fileclose(rf);
    fileclose(wf);
    return -1;
  }
  return 0;
}

static int sys_open(void) {
  char path[MAXPATH + 1];
  int omode = argint(1);
  if (argstr(0, path, sizeof(path)) < 0) return -1;
  struct inode *ip = namei(path);
  if (ip == 0) {
    if (!(omode & O_CREATE)) return -1;
    const char *name = basename(path);
    if (name[0] == 0 || (ip = ialloc(T_FILE)) == 0) return -1;
    ip->nlink = 1;
    iupdate(ip);
    if (dirlink(name, ip->inum) < 0) {
      ip->nlink = 0;
      iput(ip);
      return -1;
    }
  }
  int writable = (omode & O_WRONLY) || (omode & O_RDWR);
  if (ip->type == T_DIR && writable) {
    iput(ip);
    return -1;
  }
  struct file *f = filealloc();
  int fd = f ? fdalloc(f) : -1;
  if (fd < 0) {
    if (f) fileclose(f);
    iput(ip);
    return -1;
  }
  f->type = ip->type == T_DEV ? FD_DEVICE : FD_INODE;
  f->ip = ip;
  f->off = 0;
  f->readable = !(omode & O_WRONLY);
  f->writable = writable;
  if ((omode & O_TRUNC) && ip->type == T_FILE) itrunc(ip);
  return fd;
}

static int sys_unlink(void) {
  char path[MAXPATH + 1];
  if (argstr(0, path, sizeof(path)) < 0) return -1;
  return dirunlink(basename(path));
}

static int (*const syscalls[])(void) = {
    [SYS_fork] = sys_fork,     [SYS_exit] = sys_exit,     [SYS_wait] = sys_wait,
    [SYS_pipe] = sys_pipe,     [SYS_read] = sys_read,     [SYS_kill] = sys_kill,
    [SYS_exec] = sys_exec,     [SYS_fstat] = sys_fstat,   [SYS_dup] = sys_dup,
    [SYS_getpid] = sys_getpid, [SYS_sbrk] = sys_sbrk,     [SYS_sleep] = sys_sleep,
    [SYS_uptime] = sys_uptime, [SYS_open] = sys_open,     [SYS_write] = sys_write,
    [SYS_unlink] = sys_unlink, [SYS_close] = sys_close,   [SYS_ps] = sys_ps,
    [SYS_halt] = sys_halt,     [SYS_trace] = sys_trace,
};

static const char *const names[] = {
    [SYS_fork] = "fork",     [SYS_exit] = "exit",     [SYS_wait] = "wait",   [SYS_pipe] = "pipe",
    [SYS_read] = "read",     [SYS_kill] = "kill",     [SYS_exec] = "exec",   [SYS_fstat] = "fstat",
    [SYS_dup] = "dup",       [SYS_getpid] = "getpid", [SYS_sbrk] = "sbrk",   [SYS_sleep] = "sleep",
    [SYS_uptime] = "uptime", [SYS_open] = "open",     [SYS_write] = "write", [SYS_unlink] = "unlink",
    [SYS_close] = "close",   [SYS_ps] = "ps",         [SYS_halt] = "halt",   [SYS_trace] = "trace",
};

void syscall(void) {
  struct proc *p = myproc();
  uint num = p->tf->TF_A7;
  p->syscalls++;
  if (num < NELEM(syscalls) && syscalls[num]) {
    uint a0 = p->tf->TF_A0;
    int r = syscalls[num]();
    if (p->trace) printf("[%d %s(%d) = %d]\n", p->pid, names[num], a0, r);
    p->tf->TF_A0 = r;
  } else {
    printf("%s (pid %d): unknown system call %d\n", p->name, p->pid, num);
    p->tf->TF_A0 = -1;
  }
}

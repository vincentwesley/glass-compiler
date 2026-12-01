// Glass OS: processes, and the scheduler that takes turns between them.
//
// The kernel runs with interrupts off, so it is never interrupted halfway
// through changing its tables, and needs no locks: a process leaves the CPU
// only when it chooses to (sleep, exit, or yield after a timer interrupt
// arrived while it was in user mode).
#include "defs.h"
#include "file.h"
#include "memlayout.h"
#include "proc.h"
#include "riscv.h"
#include "syscall.h"

struct proc proc[NPROC];
static struct proc *current;
static struct context scheduler_context;
static struct proc *initproc;
static int nextpid = 1;
uint ticks;
static int timer_on;

extern char trapvec[];
void userret(struct trapframe *tf) __attribute__((noreturn));

struct proc *myproc(void) { return current; }

void procinit(void) {
  for (struct proc *p = proc; p < &proc[NPROC]; p++) p->state = UNUSED;
}

// The timer is on while any process can run or waits for time to pass. When
// every process waits for input, the kernel switches it off, and the hart
// sleeps until a key arrives.
void timer_arm(void) {
  if (!timer_on) {
    timer_on = 1;
    sbi_set_timer(TICK);
  }
}

static void forkret(void);

// A free slot, with a kernel stack and an empty address space.
static struct proc *allocproc(void) {
  struct proc *p;
  for (p = proc; p < &proc[NPROC]; p++)
    if (p->state == UNUSED) goto found;
  return 0;
found:
  p->pid = nextpid++;
  p->kstack = (uint)kalloc();
  p->pagetable = p->kstack ? uvmcreate() : 0;
  if (p->pagetable == 0) {
    if (p->kstack) kfree((void *)p->kstack);
    return 0;
  }
  p->tf = (struct trapframe *)(p->kstack + PGSIZE - sizeof(struct trapframe));
  p->sz = p->heap = 0;
  p->killed = p->xstate = 0;
  p->syscalls = 0;
  p->trace = 0;
  p->parent = 0;
  p->chan = 0;
  // Its first run starts in forkret, on its kernel stack, just under the trapframe.
  memset(&p->context, 0, sizeof(p->context));
  p->context.ra = (uint)forkret;
  p->context.sp = (uint)p->tf;
  p->state = SLEEPING; // not runnable until it is complete
  p->chan = p;
  return p;
}

static void freeproc(struct proc *p) {
  if (p->pagetable) uvmfree(p->pagetable, p->sz);
  if (p->kstack) kfree((void *)p->kstack);
  p->pagetable = 0;
  p->kstack = 0;
  p->sz = 0;
  p->pid = 0;
  p->parent = 0;
  p->name[0] = 0;
  p->state = UNUSED;
}

// The first process: it runs exec("init") from a few instructions of code
// copied into its first page.
void userinit(void) {
  struct proc *p = allocproc();
  initproc = p;
  uint page = (uint)kalloc();
  uint *code = (uint *)page;
  code[0] = 0x00001537;                    // lui a0, 0x1
  code[1] = 0x01C50513;                    // addi a0, a0, 28   (a0 = "init")
  code[2] = 0x000015B7;                    // lui a1, 0x1
  code[3] = 0x02458593;                    // addi a1, a1, 36   (a1 = argv)
  code[4] = 0x00700893;                    // li a7, SYS_exec
  code[5] = 0x00000073;                    // ecall
  code[6] = 0x0000006F;                    // j .   (exec does not come back)
  memmove(code + 7, "init\0\0\0", 8);      // bytes 28-35
  code[9] = 0x1000 + 28;                   // argv[0]
  code[10] = 0;                            // argv[1]
  mappages(p->pagetable, 0x1000, PGSIZE, page, PTE_R | PTE_X | PTE_U);
  p->sz = p->heap = 0x2000;
  p->tf->epc = 0x1000;
  safestrcpy(p->name, "initcode", sizeof(p->name));
  p->chan = 0;
  p->state = RUNNABLE;
}

int growproc(int n) {
  struct proc *p = myproc();
  uint sz = p->sz;
  if (n > 0) {
    if ((sz = uvmalloc(p->pagetable, sz, sz + n, PTE_W)) == 0) return -1;
  } else if (n < 0) {
    if (sz + n < p->heap) return -1;
    sz = uvmdealloc(p->pagetable, sz, sz + n);
  }
  p->sz = sz;
  return 0;
}

// A copy of the calling process. The child returns 0 from fork; the parent, its pid.
int fork(void) {
  struct proc *p = myproc(), *np = allocproc();
  if (np == 0) return -1;
  if (uvmcopy(p->pagetable, np->pagetable, p->sz) < 0) {
    np->sz = p->sz;
    freeproc(np);
    return -1;
  }
  np->sz = p->sz;
  np->heap = p->heap;
  *np->tf = *p->tf;
  np->tf->TF_A0 = 0;
  for (int i = 0; i < NOFILE; i++)
    if (p->ofile[i]) np->ofile[i] = filedup(p->ofile[i]);
  safestrcpy(np->name, p->name, sizeof(np->name));
  np->parent = p;
  np->trace = p->trace;
  np->chan = 0;
  np->state = RUNNABLE;
  return np->pid;
}

// Gives a dead process's children to init, which waits for them.
static void reparent(struct proc *p) {
  for (struct proc *pp = proc; pp < &proc[NPROC]; pp++) {
    if (pp->state != UNUSED && pp->parent == p) {
      pp->parent = initproc;
      wakeup(initproc);
    }
  }
}

void exit(int status) {
  struct proc *p = myproc();
  if (p == initproc) panic("init exited");
  for (int fd = 0; fd < NOFILE; fd++) {
    if (p->ofile[fd]) {
      fileclose(p->ofile[fd]);
      p->ofile[fd] = 0;
    }
  }
  reparent(p);
  wakeup(p->parent);
  p->xstate = status;
  p->state = ZOMBIE; // its parent's wait frees what is left
  sched();
  panic("zombie exit");
}

// Waits for a child to exit; returns its pid and stores its status at addr.
int wait(uint addr) {
  struct proc *p = myproc();
  for (;;) {
    int havekids = 0;
    for (struct proc *pp = proc; pp < &proc[NPROC]; pp++) {
      if (pp->state == UNUSED || pp->parent != p) continue;
      havekids = 1;
      if (pp->state == ZOMBIE) {
        int pid = pp->pid;
        if (addr != 0 && copyout(p->pagetable, addr, &pp->xstate, sizeof(int)) < 0) return -1;
        freeproc(pp);
        return pid;
      }
    }
    if (!havekids || p->killed) return -1;
    sleep(p);
  }
}

// Each turn, the scheduler picks the next runnable process after the last one
// (round robin), switches to its address space and swtch-es to it. The process
// runs until it gives the CPU back with sched, which swtch-es back here.
void scheduler(void) {
  struct proc *last = &proc[NPROC - 1];
  for (;;) {
    struct proc *p = last, *found = 0;
    for (int i = 0; i < NPROC; i++) {
      p = (p == &proc[NPROC - 1]) ? proc : p + 1;
      if (p->state == RUNNABLE) {
        found = p;
        break;
      }
    }
    if (found) {
      last = found;
      found->state = RUNNING;
      current = found;
      csr_write(satp, MAKE_SATP(found->pagetable));
      sfence_vma();
      timer_arm();
      swtch(&scheduler_context, &found->context);
      current = 0;
      csr_write(satp, MAKE_SATP(kernel_pagetable));
      sfence_vma();
      continue;
    }
    // Nothing to run. Unless a process waits for time to pass, switch the timer
    // off; then sleep until an interrupt (a key, or the timer) wakes the hart.
    int timed = 0;
    for (p = proc; p < &proc[NPROC]; p++)
      if (p->state == SLEEPING && p->chan == &ticks) timed = 1;
    if (!timed && timer_on) {
      timer_on = 0;
      sbi_set_timer(0);
    }
    // wfi with interrupts off: the hart still wakes when one is pending, and
    // none can slip in between turning them on and waiting (which would leave
    // it asleep with the work already done). Then let the interrupt be taken.
    asm volatile("wfi");
    intr_on();
    intr_off();
  }
}

// Back to the scheduler. The caller has already changed its state.
void sched(void) {
  struct proc *p = myproc();
  swtch(&p->context, &scheduler_context);
}

void yield(void) {
  myproc()->state = RUNNABLE;
  sched();
}

// A new process's first return from swtch: on to user mode.
static void forkret(void) {
  static int first = 1;
  if (first) {
    first = 0;
    printf("starting init\n\n");
  }
  usertrapret();
}

void sleep(void *chan) {
  struct proc *p = myproc();
  p->chan = chan;
  p->state = SLEEPING;
  sched();
  p->chan = 0;
}

void wakeup(void *chan) {
  for (struct proc *p = proc; p < &proc[NPROC]; p++)
    if (p->state == SLEEPING && p->chan == chan) p->state = RUNNABLE;
}

// Marks a process killed: it exits the next time it is in the kernel.
int kill(int pid) {
  for (struct proc *p = proc; p < &proc[NPROC]; p++) {
    if (p->pid == pid && p->state != UNUSED) {
      p->killed = 1;
      if (p->state == SLEEPING) p->state = RUNNABLE;
      return 0;
    }
  }
  return -1;
}

// Control-C: kills every process but init and the shells.
void killforeground(void) {
  for (struct proc *p = proc; p < &proc[NPROC]; p++) {
    if (p->state != UNUSED && p->state != ZOMBIE && p != initproc && strncmp(p->name, "sh", 16) != 0) {
      p->killed = 1;
      if (p->state == SLEEPING) p->state = RUNNABLE;
    }
  }
}

// Copies to a user address (user = 1) or a kernel one.
int either_copyout(int user, uint dst, void *src, uint len) {
  if (user) return copyout(myproc()->pagetable, dst, src, len);
  memmove((void *)dst, src, len);
  return 0;
}

int either_copyin(void *dst, int user, uint src, uint len) {
  if (user) return copyin(myproc()->pagetable, dst, src, len);
  memmove(dst, (void *)src, len);
  return 0;
}

// Fills up to max struct procinfo at addr, for ps; returns how many.
int procinfo(uint addr, int max) {
  int n = 0;
  for (struct proc *p = proc; p < &proc[NPROC] && n < max; p++) {
    if (p->state == UNUSED) continue;
    struct procinfo pi;
    pi.pid = p->pid;
    pi.ppid = p->parent ? p->parent->pid : 0;
    pi.state = p->state;
    pi.size = p->sz;
    pi.syscalls = p->syscalls;
    safestrcpy(pi.name, p->name, sizeof(pi.name));
    if (copyout(myproc()->pagetable, addr + n * sizeof(pi), &pi, sizeof(pi)) < 0) return -1;
    n++;
  }
  return n;
}

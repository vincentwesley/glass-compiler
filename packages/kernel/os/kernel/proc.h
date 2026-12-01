// Glass OS: processes.
#pragma once
#include "param.h"
#include "types.h"

// The registers swtch saves: the ones a C function must preserve.
struct context {
  uint ra, sp;
  uint s[12];
};

// Every register of a user program, saved by the trap entry (trapvec.S) on
// the process's kernel stack. regs[0] is x0's slot, used to keep the user pc.
struct trapframe {
  uint epc;      // x0 is always zero, so its slot holds the user's pc
  uint regs[31]; // x1 to x31
};
#define TF_RA regs[0]
#define TF_SP regs[1]
#define TF_A0 regs[9]
#define TF_A1 regs[10]
#define TF_A7 regs[16]

enum procstate { UNUSED, SLEEPING, RUNNABLE, RUNNING, ZOMBIE };

struct proc {
  enum procstate state;
  int pid;
  struct proc *parent;
  void *chan;   // what it is sleeping on
  int killed;
  int xstate;   // exit status, for the parent's wait
  pagetable_t pagetable;
  uint sz;      // bytes of user memory, from address 0
  uint heap;    // where the heap starts (after the stack)
  uint kstack;  // the kernel stack: one page
  struct trapframe *tf; // at the top of the kernel stack
  struct context context;
  struct file *ofile[NOFILE];
  char name[16];
  uint syscalls; // system calls made, for ps
  int trace;     // print every system call it makes
};

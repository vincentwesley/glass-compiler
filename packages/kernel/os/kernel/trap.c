// Glass OS: traps. Every way into the kernel after boot comes through here: a
// system call (ecall), an interrupt (the timer, or a key on the UART), or a
// fault (a program touched memory it may not).
#include "defs.h"
#include "proc.h"
#include "riscv.h"

extern char trapvec[];
void userret(struct trapframe *tf) __attribute__((noreturn));

void trapinit(void) {
  csr_write(stvec, (uint)trapvec);
  csr_write(sscratch, 0); // in the kernel
  csr_write(sie, SIE_SEIE | SIE_STIE | SIE_SSIE);
}

// Asks machine mode for a timer interrupt in delta ticks (0: none).
void sbi_set_timer(uint delta) {
  register uint a0 asm("a0") = delta;
  register uint a7 asm("a7") = 0;
  asm volatile("ecall" : "+r"(a0) : "r"(a7) : "memory");
}

void sbi_shutdown(int code) {
  register uint a0 asm("a0") = code;
  register uint a7 asm("a7") = 8;
  asm volatile("ecall" : : "r"(a0), "r"(a7) : "memory");
  for (;;) {
  }
}

static const char *fault_name(uint cause) {
  switch (cause) {
  case 0: return "misaligned jump";
  case 1: return "instruction access fault";
  case 2: return "illegal instruction";
  case 3: return "breakpoint";
  case 4: return "misaligned load";
  case 5: return "load access fault";
  case 6: return "misaligned store";
  case 7: return "store access fault";
  case 12: return "page fault on an instruction fetch";
  case 13: return "page fault on a load";
  case 15: return "page fault on a store";
  default: return "unexpected trap";
  }
}

// An interrupt: 2 for the timer, 1 for another device, 0 if it was not one.
static int devintr(uint cause) {
  if (!(cause & INTR)) return 0;
  switch (cause & 0xFF) {
  case 5: // supervisor timer
    ticks++;
    wakeup(&ticks);
    sbi_set_timer(TICK); // the next one (this also clears the pending bit)
    return 2;
  case 9: // supervisor external: the UART has input
    consoleintr();
    return 1;
  case 1:
    csr_clear(sip, 1u << 1);
    return 1;
  }
  return 0;
}

// From user mode (trapvec.S saved the registers in tf, on this process's kernel stack).
void usertrap(struct trapframe *tf) {
  struct proc *p = myproc();
  uint cause = csr_read(scause);
  int which = 0;
  if (cause == CAUSE_ECALL_U) {
    if (p->killed) exit(-1);
    tf->epc += 4; // return past the ecall
    syscall();
  } else if ((which = devintr(cause)) == 0) {
    printf("%s (pid %d): %s at %p, address %p: killed\n", p->name, p->pid, fault_name(cause),
           tf->epc, csr_read(stval));
    p->killed = 1;
  }
  if (p->killed) exit(-1);
  if (which == 2) yield(); // its turn is over
  usertrapret();
}

void usertrapret(void) {
  struct proc *p = myproc();
  uint s = csr_read(sstatus);
  s &= ~SSTATUS_SPP; // sret goes to user mode...
  s |= SSTATUS_SPIE; // ...with interrupts on
  csr_write(sstatus, s);
  userret(p->tf);
}

// From supervisor mode: only an interrupt while the scheduler waits is expected.
void kerneltrap(void) {
  uint sepc = csr_read(sepc), sstatus = csr_read(sstatus), cause = csr_read(scause);
  if (devintr(cause) == 0) {
    printf("kernel trap: %s at %p, address %p\n", fault_name(cause), sepc, csr_read(stval));
    panic("kerneltrap");
  }
  csr_write(sepc, sepc);
  csr_write(sstatus, sstatus);
}

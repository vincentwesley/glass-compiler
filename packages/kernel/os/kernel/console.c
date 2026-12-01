// Glass OS: the console, on the UART. Output goes straight out. Input arrives
// a byte at a time by interrupt and is collected into lines: the console
// echoes what is typed, handles backspace, and hands a program a whole line
// when Enter is pressed. Control-D ends the input; Control-C kills the
// programs the shell started.
#include "defs.h"
#include "memlayout.h"
#include "proc.h"

#define REG(r) ((volatile uchar *)(UART0 + (r)))
#define RHR 0 // receive holding register
#define THR 0 // transmit holding register
#define IER 1 // interrupt enable
#define LSR 5 // line status: bit 0, a byte is waiting

#define INPUT_BUF 128
static struct {
  char buf[INPUT_BUF];
  uint r; // read up to here
  uint w; // whole lines up to here
  uint e; // edited up to here
} cons;

void consoleinit(void) { *REG(IER) = 1; } // interrupt when a byte arrives

void consputc(int c) { *REG(THR) = c; }

static void echo(int c) {
  if (c == '\b') {
    consputc('\b');
    consputc(' ');
    consputc('\b');
  } else {
    consputc(c);
  }
}

void consoleintr(void) {
  while (*REG(LSR) & 1) {
    int c = *REG(RHR);
    switch (c) {
    case 3: // Control-C
      printf("^C\n");
      killforeground();
      break;
    case 8:
    case 127: // backspace
      if (cons.e != cons.w) {
        cons.e--;
        echo('\b');
      }
      break;
    default:
      if (c == '\r') c = '\n';
      if (c != 0 && cons.e - cons.r < INPUT_BUF) {
        cons.buf[cons.e++ % INPUT_BUF] = c;
        if (c != 4) echo(c);
        if (c == '\n' || c == 4 || cons.e - cons.r == INPUT_BUF) {
          cons.w = cons.e;
          wakeup(&cons.r);
        }
      }
    }
  }
}

// Reads up to n bytes of input, waiting for a whole line.
int consoleread(int user, uint dst, int n) {
  int target = n;
  while (n > 0) {
    while (cons.r == cons.w) {
      if (myproc()->killed) return -1;
      sleep(&cons.r);
    }
    int c = cons.buf[cons.r++ % INPUT_BUF];
    if (c == 4) { // Control-D: the end of the input
      if (n < target) cons.r--; // keep it for next time, so this read returns what it has
      break;
    }
    char cbuf = c;
    if (either_copyout(user, dst, &cbuf, 1) < 0) break;
    dst++;
    n--;
    if (c == '\n') break;
  }
  return target - n;
}

int consolewrite(int user, uint src, int n) {
  for (int i = 0; i < n; i++) {
    char c;
    if (either_copyin(&c, user, src + i, 1) < 0) return i ? i : -1;
    consputc(c);
  }
  return n;
}

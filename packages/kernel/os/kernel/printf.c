// Glass OS: printf for the kernel, straight to the console.
#include <stdarg.h>
#include "defs.h"

static void printint(int xx, int base, int sign) {
  static const char digits[] = "0123456789abcdef";
  char buf[16];
  uint x = (sign && xx < 0) ? -xx : xx;
  int i = 0;
  do buf[i++] = digits[x % base];
  while ((x /= base) != 0);
  if (sign && xx < 0) buf[i++] = '-';
  while (--i >= 0) consputc(buf[i]);
}

// %d, %u, %x, %p, %s, %c and %%.
void printf(const char *fmt, ...) {
  va_list ap;
  va_start(ap, fmt);
  for (int i = 0; fmt[i]; i++) {
    char c = fmt[i];
    if (c != '%') {
      consputc(c);
      continue;
    }
    c = fmt[++i];
    if (c == 0) break;
    switch (c) {
    case 'd': printint(va_arg(ap, int), 10, 1); break;
    case 'u': printint(va_arg(ap, int), 10, 0); break;
    case 'x': printint(va_arg(ap, int), 16, 0); break;
    case 'p': {
      uint x = va_arg(ap, uint);
      consputc('0');
      consputc('x');
      for (int k = 28; k >= 0; k -= 4) consputc("0123456789abcdef"[(x >> k) & 15]);
      break;
    }
    case 's': {
      const char *s = va_arg(ap, const char *);
      for (s = s ? s : "(null)"; *s; s++) consputc(*s);
      break;
    }
    case 'c': consputc(va_arg(ap, int)); break;
    default: consputc('%'); consputc(c);
    }
  }
  va_end(ap);
}

void panic(const char *s) {
  printf("\npanic: %s\n", s);
  sbi_shutdown(1);
}

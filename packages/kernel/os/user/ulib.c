// Glass OS: the user library. Each system call is an ecall with its number in
// a7; the C library is the little every program here needs.
#include <stdarg.h>
#include "user.h"

static inline int sc(int num, int a0, int a1, int a2) {
  register int r0 asm("a0") = a0;
  register int r1 asm("a1") = a1;
  register int r2 asm("a2") = a2;
  register int r7 asm("a7") = num;
  asm volatile("ecall" : "+r"(r0) : "r"(r1), "r"(r2), "r"(r7) : "memory");
  return r0;
}

int fork(void) { return sc(SYS_fork, 0, 0, 0); }
int exit(int status) {
  sc(SYS_exit, status, 0, 0);
  for (;;) {
  }
}
int wait(int *status) { return sc(SYS_wait, (int)status, 0, 0); }
int pipe(int *fds) { return sc(SYS_pipe, (int)fds, 0, 0); }
int write(int fd, const void *buf, int n) { return sc(SYS_write, fd, (int)buf, n); }
int read(int fd, void *buf, int n) { return sc(SYS_read, fd, (int)buf, n); }
int close(int fd) { return sc(SYS_close, fd, 0, 0); }
int kill(int pid) { return sc(SYS_kill, pid, 0, 0); }
int exec(const char *path, char **argv) { return sc(SYS_exec, (int)path, (int)argv, 0); }
int open(const char *path, int mode) { return sc(SYS_open, (int)path, mode, 0); }
int unlink(const char *path) { return sc(SYS_unlink, (int)path, 0, 0); }
int fstat(int fd, struct stat *st) { return sc(SYS_fstat, fd, (int)st, 0); }
int dup(int fd) { return sc(SYS_dup, fd, 0, 0); }
int getpid(void) { return sc(SYS_getpid, 0, 0, 0); }
char *sbrk(int n) { return (char *)sc(SYS_sbrk, n, 0, 0); }
int sleep(int ticks) { return sc(SYS_sleep, ticks, 0, 0); }
int uptime(void) { return sc(SYS_uptime, 0, 0, 0); }
int ps(struct procinfo *out, int max) { return sc(SYS_ps, (int)out, max, 0); }
int halt(int code) {
  sc(SYS_halt, code, 0, 0);
  for (;;) {
  }
}
int trace(int on) { return sc(SYS_trace, on, 0, 0); }

// ---- strings and memory ----

int stat(const char *path, struct stat *st) {
  int fd = open(path, O_RDONLY);
  if (fd < 0) return -1;
  int r = fstat(fd, st);
  close(fd);
  return r;
}

char *strcpy(char *dst, const char *src) {
  char *d = dst;
  while ((*d++ = *src++) != 0) {
  }
  return dst;
}

int strcmp(const char *p, const char *q) {
  while (*p && *p == *q) p++, q++;
  return (uchar)*p - (uchar)*q;
}

int strncmp(const char *p, const char *q, uint n) {
  while (n > 0 && *p && *p == *q) n--, p++, q++;
  return n == 0 ? 0 : (uchar)*p - (uchar)*q;
}

uint strlen(const char *s) {
  uint n = 0;
  while (s[n]) n++;
  return n;
}

char *strchr(const char *s, int c) {
  for (; *s; s++)
    if (*s == c) return (char *)s;
  return 0;
}

void *memset(void *dst, int c, uint n) {
  for (uchar *d = dst; n > 0; n--) *d++ = c;
  return dst;
}

void *memmove(void *dst, const void *src, uint n) {
  uchar *d = dst;
  const uchar *s = src;
  if (s < d && s + n > d)
    while (n-- > 0) d[n] = s[n];
  else
    while (n-- > 0) *d++ = *s++;
  return dst;
}

void *memcpy(void *dst, const void *src, uint n) { return memmove(dst, src, n); }

int memcmp(const void *a, const void *b, uint n) {
  const uchar *p = a, *q = b;
  for (; n > 0; n--, p++, q++)
    if (*p != *q) return *p - *q;
  return 0;
}

int atoi(const char *s) {
  int n = 0, neg = *s == '-';
  if (neg) s++;
  while (*s >= '0' && *s <= '9') n = n * 10 + *s++ - '0';
  return neg ? -n : n;
}

// Reads a line (with its newline) from standard input.
char *gets(char *buf, int max) {
  int i = 0;
  while (i + 1 < max) {
    char c;
    if (read(0, &c, 1) < 1) break;
    buf[i++] = c;
    if (c == '\n') break;
  }
  buf[i] = 0;
  return buf;
}

// ---- printf: %d %u %x %s %c %%, with an optional width (%5d) ----

static void out(int fd, char *buf, int *n, char c) {
  buf[(*n)++] = c;
  if (*n == 128) {
    write(fd, buf, *n);
    *n = 0;
  }
}

static void vprintf(int fd, const char *fmt, va_list ap) {
  char buf[128], tmp[16];
  int n = 0;
  for (; *fmt; fmt++) {
    if (*fmt != '%') {
      out(fd, buf, &n, *fmt);
      continue;
    }
    int width = 0, left = 0;
    if (fmt[1] == '-') left = 1, fmt++;
    while (fmt[1] >= '0' && fmt[1] <= '9') width = width * 10 + *++fmt - '0';
    char c = *++fmt;
    if (c == 0) break;
    const char *s = tmp;
    int len = 0;
    if (c == 'd' || c == 'u' || c == 'x') {
      int v = va_arg(ap, int);
      uint x = (c == 'd' && v < 0) ? -v : (uint)v, base = c == 'x' ? 16 : 10;
      char rev[12];
      int k = 0;
      do rev[k++] = "0123456789abcdef"[x % base];
      while ((x /= base) != 0);
      if (c == 'd' && v < 0) rev[k++] = '-';
      while (k > 0) tmp[len++] = rev[--k];
    } else if (c == 's') {
      s = va_arg(ap, const char *);
      if (s == 0) s = "(null)";
      len = strlen(s);
    } else if (c == 'c') {
      tmp[0] = va_arg(ap, int);
      len = 1;
    } else {
      tmp[0] = c;
      len = 1;
    }
    if (!left)
      for (int k = len; k < width; k++) out(fd, buf, &n, ' ');
    for (int k = 0; k < len; k++) out(fd, buf, &n, s[k]);
    if (left)
      for (int k = len; k < width; k++) out(fd, buf, &n, ' ');
  }
  if (n) write(fd, buf, n);
}

void printf(const char *fmt, ...) {
  va_list ap;
  va_start(ap, fmt);
  vprintf(1, fmt, ap);
  va_end(ap);
}

void fprintf(int fd, const char *fmt, ...) {
  va_list ap;
  va_start(ap, fmt);
  vprintf(fd, fmt, ap);
  va_end(ap);
}

// ---- malloc: a first-fit free list of blocks, grown with sbrk ----

struct header {
  struct header *next;
  uint size; // in headers, with this one
};
static struct header base, *freep;

void free(void *ap) {
  if (ap == 0) return;
  struct header *bp = (struct header *)ap - 1, *p;
  for (p = freep; !(bp > p && bp < p->next); p = p->next)
    if (p >= p->next && (bp > p || bp < p->next)) break;
  if (bp + bp->size == p->next) {
    bp->size += p->next->size;
    bp->next = p->next->next;
  } else {
    bp->next = p->next;
  }
  if (p + p->size == bp) {
    p->size += bp->size;
    p->next = bp->next;
  } else {
    p->next = bp;
  }
  freep = p;
}

void *malloc(uint nbytes) {
  uint nunits = (nbytes + sizeof(struct header) - 1) / sizeof(struct header) + 1;
  if (freep == 0) {
    base.next = freep = &base;
    base.size = 0;
  }
  for (struct header *prev = freep, *p = prev->next;; prev = p, p = p->next) {
    if (p->size >= nunits) {
      if (p->size == nunits) {
        prev->next = p->next;
      } else {
        p->size -= nunits;
        p += p->size;
        p->size = nunits;
      }
      freep = prev;
      return p + 1;
    }
    if (p == freep) { // round the list once: ask for more
      uint n = nunits < 1024 ? 1024 : nunits;
      char *mem = sbrk(n * sizeof(struct header));
      if (mem == (char *)-1) return 0;
      struct header *h = (struct header *)mem;
      h->size = n;
      free(h + 1);
      p = freep;
    }
  }
}

// Glass OS: the few string functions the kernel needs.
#include "types.h"

void *memset(void *dst, int c, uint n) {
  char *d = dst;
  if (((uint)d | n) % 4 == 0) { // a word at a time, when it lines up
    uint w = (uchar)c * 0x01010101u;
    for (uint i = 0; i < n; i += 4) *(uint *)(d + i) = w;
    return dst;
  }
  for (uint i = 0; i < n; i++) d[i] = c;
  return dst;
}

void *memmove(void *dst, const void *src, uint n) {
  const char *s = src;
  char *d = dst;
  if (s < d && s + n > d) {
    while (n-- > 0) d[n] = s[n];
  } else if (((uint)s | (uint)d | n) % 4 == 0) {
    for (uint i = 0; i < n; i += 4) *(uint *)(d + i) = *(const uint *)(s + i);
  } else {
    while (n-- > 0) *d++ = *s++;
  }
  return dst;
}

void *memcpy(void *dst, const void *src, uint n) { return memmove(dst, src, n); }

int memcmp(const void *a, const void *b, uint n) {
  const uchar *p = a, *q = b;
  for (uint i = 0; i < n; i++)
    if (p[i] != q[i]) return p[i] - q[i];
  return 0;
}

int strncmp(const char *p, const char *q, uint n) {
  while (n > 0 && *p && *p == *q) n--, p++, q++;
  if (n == 0) return 0;
  return (uchar)*p - (uchar)*q;
}

// Copies at most n-1 bytes and always ends with a 0.
char *safestrcpy(char *s, const char *t, int n) {
  char *os = s;
  if (n <= 0) return os;
  while (--n > 0 && (*s++ = *t++) != 0) {
  }
  *s = 0;
  return os;
}

int strlen(const char *s) {
  int n = 0;
  while (s[n]) n++;
  return n;
}

/* The few C library declarations riscv-tests' "v" environment includes. The
   environment defines these functions itself, in env/v/string.c. */
#pragma once
#include <stddef.h>
void *memcpy(void *dest, const void *src, size_t len);
void *memset(void *dest, int byte, size_t len);
int memcmp(const void *a, const void *b, size_t n);
size_t strlen(const char *s);
int strcmp(const char *a, const char *b);
char *strcpy(char *dest, const char *src);

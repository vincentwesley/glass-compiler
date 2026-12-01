// Glass OS: what a user program can call. The system calls (usys in ulib.c)
// and a small C library.
#pragma once
#include "../kernel/syscall.h"

typedef unsigned int uint;
typedef unsigned char uchar;

// system calls
int fork(void);
int exit(int status) __attribute__((noreturn));
int wait(int *status);
int pipe(int *fds);
int write(int fd, const void *buf, int n);
int read(int fd, void *buf, int n);
int close(int fd);
int kill(int pid);
int exec(const char *path, char **argv);
int open(const char *path, int mode);
int unlink(const char *path);
int fstat(int fd, struct stat *st);
int dup(int fd);
int getpid(void);
char *sbrk(int n);
int sleep(int ticks);
int uptime(void);
int ps(struct procinfo *out, int max);
int halt(int code) __attribute__((noreturn));
int trace(int on);

// ulib.c
int stat(const char *path, struct stat *st);
char *strcpy(char *dst, const char *src);
int strcmp(const char *p, const char *q);
int strncmp(const char *p, const char *q, uint n);
uint strlen(const char *s);
char *strchr(const char *s, int c);
void *memset(void *dst, int c, uint n);
void *memmove(void *dst, const void *src, uint n);
void *memcpy(void *dst, const void *src, uint n);
int memcmp(const void *a, const void *b, uint n);
int atoi(const char *s);
char *gets(char *buf, int max);
void printf(const char *fmt, ...);
void fprintf(int fd, const char *fmt, ...);
void *malloc(uint n);
void free(void *p);

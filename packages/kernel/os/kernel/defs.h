// Glass OS: every function one file of the kernel calls in another.
#pragma once
#include "types.h"

struct proc;
struct file;
struct inode;
struct pipe;
struct stat;
struct context;
struct trapframe;

// console.c
void consoleinit(void);
void consoleintr(void);
void consputc(int c);
int consoleread(int user, uint dst, int n);
int consolewrite(int user, uint src, int n);

// printf.c
void printf(const char *fmt, ...);
void panic(const char *s) __attribute__((noreturn));

// string.c
void *memset(void *dst, int c, uint n);
void *memmove(void *dst, const void *src, uint n);
void *memcpy(void *dst, const void *src, uint n);
int memcmp(const void *a, const void *b, uint n);
int strncmp(const char *p, const char *q, uint n);
char *safestrcpy(char *s, const char *t, int n);
int strlen(const char *s);

// kalloc.c
void kinit(void);
void *kalloc(void);
void kfree(void *pa);
int kfreepages(void);

// vm.c
void kvminit(void);
void kvminithart(void);
pte_t *walk(pagetable_t pt, uint va, int alloc);
uint walkaddr(pagetable_t pt, uint va);
int mappages(pagetable_t pt, uint va, uint size, uint pa, int perm);
pagetable_t uvmcreate(void);
uint uvmalloc(pagetable_t pt, uint oldsz, uint newsz, int perm);
uint uvmdealloc(pagetable_t pt, uint oldsz, uint newsz);
void uvmfree(pagetable_t pt, uint sz);
int uvmcopy(pagetable_t old, pagetable_t new, uint sz);
void uvmclear(pagetable_t pt, uint va);
int copyout(pagetable_t pt, uint dstva, const void *src, uint len);
int copyin(pagetable_t pt, void *dst, uint srcva, uint len);
int copyinstr(pagetable_t pt, char *dst, uint srcva, uint max);
extern pagetable_t kernel_pagetable;

// proc.c
void procinit(void);
struct proc *myproc(void);
void userinit(void);
int fork(void);
void exit(int status) __attribute__((noreturn));
int wait(uint addr);
int growproc(int n);
void scheduler(void) __attribute__((noreturn));
void sched(void);
void yield(void);
void sleep(void *chan);
void wakeup(void *chan);
int kill(int pid);
void killforeground(void);
int either_copyout(int user, uint dst, void *src, uint len);
int either_copyin(void *dst, int user, uint src, uint len);
int procinfo(uint addr, int max);
void timer_arm(void);
extern uint ticks;

// swtch.S
void swtch(struct context *old, struct context *new);

// trap.c
void trapinit(void);
void usertrapret(void) __attribute__((noreturn));
void sbi_set_timer(uint delta);
void sbi_shutdown(int code) __attribute__((noreturn));

// syscall.c
void syscall(void);
int argint(int n);
uint argaddr(int n);
int argstr(int n, char *buf, int max);
int fetchaddr(uint addr, uint *ip);
int fetchstr(uint addr, char *buf, int max);

// exec.c
int exec(char *path, char **argv);

// disk.c
void disk_rw(uint block, void *data, int write);
uint disk_blocks(void);

// bio.c
struct buf *bread(uint blockno);
void bwrite(struct buf *b);
void brelse(struct buf *b);

// fs.c
void fsinit(void);
struct inode *ialloc(short type);
struct inode *idup(struct inode *ip);
void iput(struct inode *ip);
void iupdate(struct inode *ip);
void itrunc(struct inode *ip);
int readi(struct inode *ip, int user, uint dst, uint off, uint n);
int writei(struct inode *ip, int user, uint src, uint off, uint n);
void stati(struct inode *ip, struct stat *st);
struct inode *namei(const char *path);
int dirlink(const char *name, uint inum);
int dirunlink(const char *name);
const char *basename(const char *path);

// file.c
struct file *filealloc(void);
struct file *filedup(struct file *f);
void fileclose(struct file *f);
int filestat(struct file *f, uint addr);
int fileread(struct file *f, uint addr, int n);
int filewrite(struct file *f, uint addr, int n);

// pipe.c
int pipealloc(struct file **f0, struct file **f1);
void pipeclose(struct pipe *pi, int writable);
int piperead(struct pipe *pi, uint addr, int n);
int pipewrite(struct pipe *pi, uint addr, int n);

#define NELEM(x) (sizeof(x) / sizeof((x)[0]))

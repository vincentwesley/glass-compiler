// Glass OS: system call numbers (shared with user programs). The numbers are
// xv6's, so its documentation still applies; 22 and up are Glass OS's own.
#pragma once

#define SYS_fork 1
#define SYS_exit 2
#define SYS_wait 3
#define SYS_pipe 4
#define SYS_read 5
#define SYS_kill 6
#define SYS_exec 7
#define SYS_fstat 8
#define SYS_dup 10
#define SYS_getpid 11
#define SYS_sbrk 12
#define SYS_sleep 13
#define SYS_uptime 14
#define SYS_open 15
#define SYS_write 16
#define SYS_unlink 18
#define SYS_close 21
#define SYS_ps 22
#define SYS_halt 23
#define SYS_trace 24

// open's flags
#define O_RDONLY 0x000
#define O_WRONLY 0x001
#define O_RDWR 0x002
#define O_CREATE 0x200
#define O_TRUNC 0x400

// File types (struct stat's type, and the disk's inode types)
#define T_DIR 1
#define T_FILE 2
#define T_DEV 3

struct stat {
  int type;
  int ino;
  int nlink;
  unsigned int size;
};

// One line of ps.
struct procinfo {
  int pid;
  int ppid;
  int state; // 1 sleeping, 2 runnable, 3 running, 4 zombie
  unsigned int size; // bytes of user memory
  unsigned int syscalls;
  char name[16];
};

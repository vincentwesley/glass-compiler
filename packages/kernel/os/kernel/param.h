// Glass OS: the sizes of the kernel's tables.
#pragma once

#define NPROC 16        // processes at once
#define NOFILE 16       // open files per process
#define NFILE 64        // open files in the whole system
#define NINODE 32       // inodes held in memory at once
#define NBUF 8          // disk blocks held in memory at once
#define MAXARG 16       // arguments to exec
#define MAXPATH 30      // the longest file name
#define USTACKPAGES 16  // pages of user stack (64 KiB)
#define TICK 20000      // machine ticks between timer interrupts

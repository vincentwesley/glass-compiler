// Glass OS: open files and the inodes behind them.
#pragma once
#include "fs.h"
#include "types.h"

struct file {
  enum { FD_NONE, FD_PIPE, FD_INODE, FD_DEVICE } type;
  int ref;
  char readable;
  char writable;
  struct pipe *pipe;
  struct inode *ip;
  uint off;
};

// An inode in memory: a copy of the disk's, and how many hold it.
struct inode {
  uint inum;
  int ref;
  int valid;
  short type;
  short nlink;
  uint size;
  uint addrs[NDIRECT + 1];
};

struct buf {
  int valid;
  uint blockno;
  uint used; // when it was last used, to choose which to replace
  int refcnt;
  uchar data[BSIZE];
};

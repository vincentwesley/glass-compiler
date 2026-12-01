// Glass OS: the file system's layout on disk (mkfs, in the machine's crate,
// writes the same layout; a test checks the two agree).
//
// Blocks are 4 KiB, the disk controller's unit and the size of a page:
//   block 0      the superblock
//   block 1      the inodes: 64 of 64 bytes (inode 0 is never used; 1 is the root directory)
//   block 2      the free-block bitmap: one bit per block, 1 = in use
//   block 3 on   file contents, directory entries and indirect blocks
//
// There is one directory, the root, so a path is a file name. There is no
// log: this machine never loses power halfway through a write.
#pragma once
#include "types.h"

#define BSIZE 4096
#define FSMAGIC 0x53414C47 // "GLAS"
#define ROOTINO 1
#define NDIRECT 12
#define NINDIRECT (BSIZE / sizeof(uint))
#define MAXFILE (NDIRECT + NINDIRECT) // blocks
#define IPB (BSIZE / sizeof(struct dinode))
#define DIRSIZ 30

struct superblock {
  uint magic;
  uint size;       // blocks on the disk
  uint ninodes;
  uint inodestart; // block of the first inode
  uint bmapstart;  // block of the bitmap
  uint datastart;  // first data block
};

struct dinode {
  short type;  // 0 free, T_DIR, T_FILE or T_DEV
  short nlink; // directory entries naming it
  uint size;   // bytes
  uint addrs[NDIRECT + 1]; // data blocks; the last is the indirect block
  uint pad;
};

struct dirent {
  ushort inum; // 0: an empty slot
  char name[DIRSIZ];
};

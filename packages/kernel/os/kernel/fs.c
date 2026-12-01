// Glass OS: the file system (the layout is in fs.h).
//
// Files are inodes: a type, a size and the numbers of the blocks that hold
// the contents, twelve directly and up to 1024 more through one indirect
// block, so a file can be 4 MiB and 48 KiB. The root directory is itself a
// file of 32-byte entries, each a name and an inode number.
#include "defs.h"
#include "file.h"
#include "fs.h"
#include "param.h"
#include "syscall.h"

static struct superblock sb;
static struct inode icache[NINODE];

void fsinit(void) {
  struct buf *b = bread(0);
  memmove(&sb, b->data, sizeof(sb));
  brelse(b);
  if (sb.magic != FSMAGIC) panic("fsinit: the disk has no Glass file system");
}

// ---- blocks ----

// A zeroed free block, marked in use.
static uint balloc(void) {
  struct buf *b = bread(sb.bmapstart);
  for (uint bn = sb.datastart; bn < sb.size; bn++) {
    uchar m = 1 << (bn % 8);
    if ((b->data[bn / 8] & m) == 0) {
      b->data[bn / 8] |= m;
      bwrite(b);
      brelse(b);
      struct buf *z = bread(bn);
      memset(z->data, 0, BSIZE);
      bwrite(z);
      brelse(z);
      return bn;
    }
  }
  brelse(b);
  return 0; // the disk is full
}

static void bfree(uint bn) {
  struct buf *b = bread(sb.bmapstart);
  b->data[bn / 8] &= ~(1 << (bn % 8));
  bwrite(b);
  brelse(b);
}

// ---- inodes ----

static struct dinode *dinode_of(struct buf *b, uint inum) {
  return (struct dinode *)b->data + inum % IPB;
}

// The in-memory copy of inode inum, read from the disk if need be.
static struct inode *iget(uint inum) {
  struct inode *ip, *empty = 0;
  for (ip = icache; ip < &icache[NINODE]; ip++) {
    if (ip->ref > 0 && ip->inum == inum) {
      ip->ref++;
      return ip;
    }
    if (empty == 0 && ip->ref == 0) empty = ip;
  }
  if (empty == 0) panic("iget: no inodes");
  ip = empty;
  ip->inum = inum;
  ip->ref = 1;
  struct buf *b = bread(sb.inodestart + inum / IPB);
  struct dinode *d = dinode_of(b, inum);
  ip->type = d->type;
  ip->nlink = d->nlink;
  ip->size = d->size;
  memmove(ip->addrs, d->addrs, sizeof(ip->addrs));
  brelse(b);
  ip->valid = 1;
  return ip;
}

struct inode *ialloc(short type) {
  for (uint inum = 1; inum < sb.ninodes; inum++) {
    struct buf *b = bread(sb.inodestart + inum / IPB);
    struct dinode *d = dinode_of(b, inum);
    if (d->type == 0) {
      memset(d, 0, sizeof(*d));
      d->type = type;
      bwrite(b);
      brelse(b);
      return iget(inum);
    }
    brelse(b);
  }
  return 0; // no free inodes
}

// Writes an inode's changes back to the disk.
void iupdate(struct inode *ip) {
  struct buf *b = bread(sb.inodestart + ip->inum / IPB);
  struct dinode *d = dinode_of(b, ip->inum);
  d->type = ip->type;
  d->nlink = ip->nlink;
  d->size = ip->size;
  memmove(d->addrs, ip->addrs, sizeof(ip->addrs));
  bwrite(b);
  brelse(b);
}

struct inode *idup(struct inode *ip) {
  ip->ref++;
  return ip;
}

// Lets go of an inode. The last holder of a file no directory names frees it.
void iput(struct inode *ip) {
  if (ip->ref == 1 && ip->nlink == 0 && ip->type != 0) {
    itrunc(ip);
    ip->type = 0;
    iupdate(ip);
  }
  ip->ref--;
}

// The disk block holding byte bn * BSIZE of the file, allocated if alloc is set (0: none).
static uint bmap(struct inode *ip, uint bn, int alloc) {
  if (bn < NDIRECT) {
    if (ip->addrs[bn] == 0 && alloc) ip->addrs[bn] = balloc();
    return ip->addrs[bn];
  }
  bn -= NDIRECT;
  if (bn >= NINDIRECT) return 0;
  if (ip->addrs[NDIRECT] == 0) {
    if (!alloc || (ip->addrs[NDIRECT] = balloc()) == 0) return 0;
  }
  struct buf *b = bread(ip->addrs[NDIRECT]);
  uint *a = (uint *)b->data, addr = a[bn];
  if (addr == 0 && alloc && (addr = balloc()) != 0) {
    a[bn] = addr;
    bwrite(b);
  }
  brelse(b);
  return addr;
}

// Frees every block of a file and makes it empty.
void itrunc(struct inode *ip) {
  for (int i = 0; i < NDIRECT; i++) {
    if (ip->addrs[i]) bfree(ip->addrs[i]);
    ip->addrs[i] = 0;
  }
  if (ip->addrs[NDIRECT]) {
    struct buf *b = bread(ip->addrs[NDIRECT]);
    uint *a = (uint *)b->data;
    for (uint j = 0; j < NINDIRECT; j++)
      if (a[j]) bfree(a[j]);
    brelse(b);
    bfree(ip->addrs[NDIRECT]);
    ip->addrs[NDIRECT] = 0;
  }
  ip->size = 0;
  iupdate(ip);
}

void stati(struct inode *ip, struct stat *st) {
  st->type = ip->type;
  st->ino = ip->inum;
  st->nlink = ip->nlink;
  st->size = ip->size;
}

// Reads n bytes from offset off to dst (a user address if user is set).
int readi(struct inode *ip, int user, uint dst, uint off, uint n) {
  if (off > ip->size || off + n < off) return 0;
  if (off + n > ip->size) n = ip->size - off;
  uint tot, m;
  for (tot = 0; tot < n; tot += m, off += m, dst += m) {
    uint bn = bmap(ip, off / BSIZE, 0);
    m = BSIZE - off % BSIZE;
    if (m > n - tot) m = n - tot;
    if (bn == 0) { // a hole: zeroes
      static const uchar zeroes[64];
      for (uint k = 0; k < m; k += sizeof(zeroes)) {
        uint c = m - k < sizeof(zeroes) ? m - k : sizeof(zeroes);
        if (either_copyout(user, dst + k, (void *)zeroes, c) < 0) return -1;
      }
      continue;
    }
    struct buf *b = bread(bn);
    int bad = either_copyout(user, dst, b->data + off % BSIZE, m) < 0;
    brelse(b);
    if (bad) return -1;
  }
  return n;
}

// Writes n bytes from src at offset off, growing the file; returns how many were written.
int writei(struct inode *ip, int user, uint src, uint off, uint n) {
  if (off > ip->size || off + n < off) return -1;
  if (off + n > MAXFILE * BSIZE) return -1;
  uint tot, m;
  for (tot = 0; tot < n; tot += m, off += m, src += m) {
    uint bn = bmap(ip, off / BSIZE, 1);
    if (bn == 0) break; // the disk is full
    m = BSIZE - off % BSIZE;
    if (m > n - tot) m = n - tot;
    struct buf *b = bread(bn);
    if (either_copyin(b->data + off % BSIZE, user, src, m) < 0) {
      brelse(b);
      break;
    }
    bwrite(b);
    brelse(b);
  }
  if (off > ip->size) ip->size = off;
  iupdate(ip);
  return tot;
}

// ---- the directory ----

// "/a", "a" and "./a" all name a. "/" and "." name the root directory.
const char *basename(const char *path) {
  while (*path == '/') path++;
  if (path[0] == '.' && path[1] == '/') path += 2;
  while (*path == '/') path++;
  return path;
}

// The directory entry for name and its offset, or 0.
static uint dirlookup(const char *name, uint *poff) {
  struct inode *dp = iget(ROOTINO);
  struct dirent de;
  uint inum = 0;
  for (uint off = 0; off < dp->size; off += sizeof(de)) {
    if (readi(dp, 0, (uint)&de, off, sizeof(de)) != sizeof(de)) panic("dirlookup");
    if (de.inum != 0 && strncmp(name, de.name, DIRSIZ) == 0) {
      if (poff) *poff = off;
      inum = de.inum;
      break;
    }
  }
  iput(dp);
  return inum;
}

struct inode *namei(const char *path) {
  const char *name = basename(path);
  if (name[0] == 0 || (name[0] == '.' && name[1] == 0)) return iget(ROOTINO);
  for (const char *c = name; *c; c++)
    if (*c == '/') return 0; // there are no subdirectories
  uint inum = dirlookup(name, 0);
  return inum ? iget(inum) : 0;
}

// Adds an entry name -> inum to the root directory.
int dirlink(const char *name, uint inum) {
  if (strlen(name) > DIRSIZ || dirlookup(name, 0)) return -1;
  struct inode *dp = iget(ROOTINO);
  struct dirent de;
  uint off;
  for (off = 0; off < dp->size; off += sizeof(de)) {
    readi(dp, 0, (uint)&de, off, sizeof(de));
    if (de.inum == 0) break;
  }
  memset(&de, 0, sizeof(de));
  for (int i = 0; i < DIRSIZ && name[i]; i++) de.name[i] = name[i];
  de.inum = inum;
  int r = writei(dp, 0, (uint)&de, off, sizeof(de)) == sizeof(de) ? 0 : -1;
  iput(dp);
  return r;
}

// Removes name from the root directory; its inode goes when nothing holds it.
int dirunlink(const char *name) {
  uint off;
  uint inum = dirlookup(name, &off);
  if (inum == 0) return -1;
  struct inode *ip = iget(inum);
  if (ip->type == T_DIR) {
    iput(ip);
    return -1;
  }
  struct inode *dp = iget(ROOTINO);
  struct dirent de;
  memset(&de, 0, sizeof(de));
  writei(dp, 0, (uint)&de, off, sizeof(de));
  iput(dp);
  ip->nlink--;
  iupdate(ip);
  iput(ip);
  return 0;
}

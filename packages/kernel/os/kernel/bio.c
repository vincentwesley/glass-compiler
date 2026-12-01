// Glass OS: a small cache of disk blocks. bread returns a block's contents,
// reading it only if it is not already in memory; bwrite writes a block back
// at once (write-through), so the disk is always up to date.
#include "defs.h"
#include "file.h"
#include "param.h"

static struct buf bufs[NBUF];
static uint clock;

struct buf *bread(uint blockno) {
  struct buf *b, *victim = 0;
  for (b = bufs; b < &bufs[NBUF]; b++) {
    if (b->valid && b->blockno == blockno) {
      b->refcnt++;
      b->used = ++clock;
      return b;
    }
  }
  // Not cached: reuse the least recently used buffer nobody holds.
  for (b = bufs; b < &bufs[NBUF]; b++)
    if (b->refcnt == 0 && (victim == 0 || b->used < victim->used)) victim = b;
  if (victim == 0) panic("bread: no buffers");
  victim->blockno = blockno;
  victim->valid = 1;
  victim->refcnt = 1;
  victim->used = ++clock;
  disk_rw(blockno, victim->data, 0);
  return victim;
}

void bwrite(struct buf *b) { disk_rw(b->blockno, b->data, 1); }

void brelse(struct buf *b) {
  if (b->refcnt < 1) panic("brelse");
  b->refcnt--;
}

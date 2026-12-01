// Reads Glass OS's file system straight off the machine's disk, the way the
// kernel's fs.c does (the layout is in os/kernel/fs.h): the superblock in
// block 0, 64-byte inodes in block 1, and the root directory's 32-byte entries.

export const BSIZE = 4096;
const NDIRECT = 12;
export const T_DIR = 1;
export const T_FILE = 2;
export const T_DEV = 3;

export interface Inode {
  inum: number;
  type: number;
  nlink: number;
  size: number;
  /** The data blocks, in order (direct ones, then those in the indirect block). */
  blocks: number[];
}

export interface Entry {
  name: string;
  inode: Inode;
}

export class Disk {
  private cache = new Map<number, Uint8Array>();
  constructor(private read: (block: number) => Uint8Array) {}

  private block(n: number): DataView {
    let b = this.cache.get(n);
    if (!b) {
      b = this.read(n);
      this.cache.set(n, b);
    }
    return new DataView(b.buffer, b.byteOffset, b.byteLength);
  }

  /** The superblock, or null if this is not a Glass OS disk. */
  superblock(): { size: number; ninodes: number; datastart: number } | null {
    const b = this.block(0);
    if (b.byteLength < 24 || b.getUint32(0, true) !== 0x53414c47) return null;
    return { size: b.getUint32(4, true), ninodes: b.getUint32(8, true), datastart: b.getUint32(20, true) };
  }

  inode(inum: number): Inode {
    const b = this.block(1);
    if (b.byteLength < (inum + 1) * 64) return { inum, type: 0, nlink: 0, size: 0, blocks: [] };
    const at = inum * 64;
    const size = b.getUint32(at + 4, true);
    const addrs = Array.from({ length: NDIRECT + 1 }, (_, k) => b.getUint32(at + 8 + 4 * k, true));
    const blocks = addrs.slice(0, NDIRECT);
    if (addrs[NDIRECT]) {
      const ib = this.block(addrs[NDIRECT]!);
      for (let k = 0; k < ib.byteLength / 4; k++) blocks.push(ib.getUint32(4 * k, true));
    }
    const n = Math.ceil(size / BSIZE);
    return { inum, type: b.getInt16(at, true), nlink: b.getInt16(at + 2, true), size, blocks: blocks.slice(0, n) };
  }

  /** A file's contents (up to `max` bytes). */
  contents(ip: Inode, max = Infinity): Uint8Array {
    const n = Math.min(ip.size, max);
    const out = new Uint8Array(n);
    for (let off = 0, k = 0; off < n; off += BSIZE, k++) {
      const bn = ip.blocks[k] ?? 0;
      if (!bn) continue; // a hole reads as zeroes
      const b = this.block(bn);
      out.set(new Uint8Array(b.buffer, b.byteOffset, Math.min(b.byteLength, n - off)), off);
    }
    return out;
  }

  /** The root directory's entries (without "."). */
  list(): Entry[] {
    if (!this.superblock()) return []; // no disk (yet)
    const root = this.inode(1);
    const d = this.contents(root);
    const out: Entry[] = [];
    for (let at = 0; at + 32 <= d.length; at += 32) {
      const inum = d[at]! | (d[at + 1]! << 8);
      if (!inum) continue;
      let end = at + 2;
      while (end < at + 32 && d[end]) end++;
      const name = new TextDecoder().decode(d.subarray(at + 2, end));
      if (name !== '.') out.push({ name, inode: this.inode(inum) });
    }
    return out;
  }

  file(name: string): Uint8Array | null {
    const e = this.list().find((x) => x.name === name);
    return e ? this.contents(e.inode) : null;
  }

  /** Blocks in use, from the bitmap in block 2. */
  used(): number {
    const sb = this.superblock();
    if (!sb) return 0;
    const b = this.block(2);
    let n = 0;
    for (let k = 0; k < sb.size; k++) if (b.getUint8(k >> 3) & (1 << (k & 7))) n++;
    return n;
  }
}

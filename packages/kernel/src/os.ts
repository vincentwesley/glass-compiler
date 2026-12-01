// Glass OS's process table, read out of the machine's RAM: the kernel's
// `proc` array (os/kernel/proc.h) decoded field by field, the way a debugger
// would. The offsets are those of struct proc for RV32 (every field 4 bytes;
// a test boots the kernel and checks them).

import type { Machine } from './machine';

const PROC_SIZE = 188;
const NPROC = 16;
const OFF = { state: 0, pid: 4, parent: 8, chan: 12, killed: 16, pagetable: 24, sz: 28, heap: 32, name: 164, syscalls: 180, trace: 184 };
export const STATES = ['unused', 'sleeping', 'runnable', 'running', 'zombie'] as const;
const USTACKPAGES = 16;

export interface Proc {
  /** Its slot's address in the kernel. */
  addr: number;
  pid: number;
  ppid: number;
  state: (typeof STATES)[number];
  /** Why it sleeps, in words, when it does. */
  waiting: string;
  name: string;
  /** Bytes of user memory (from address 0). */
  size: number;
  heap: number;
  pagetable: number;
  syscalls: number;
  killed: boolean;
  current: boolean;
}

export interface Region {
  from: number;
  to: number;
  /** "r-x" and so on. */
  perm: string;
  what: string;
  pages: number;
}

const u32 = (b: (number | null)[], at: number) => ((b[at] ?? 0) | ((b[at + 1] ?? 0) << 8) | ((b[at + 2] ?? 0) << 16) | ((b[at + 3] ?? 0) << 24)) >>> 0;

export function readProcs(m: Machine, sym: Map<string, number>): Proc[] {
  const base = sym.get('proc');
  if (base === undefined) return [];
  const b = m.memory(base, PROC_SIZE * NPROC, false);
  const cur = sym.has('current') ? u32(m.memory(sym.get('current')!, 4, false), 0) : 0;
  const ticks = sym.get('ticks');
  const cons = sym.get('cons');
  const out: Proc[] = [];
  const pidAt = new Map<number, number>();
  for (let i = 0; i < NPROC; i++) pidAt.set(base + i * PROC_SIZE, u32(b, i * PROC_SIZE + OFF.pid));
  for (let i = 0; i < NPROC; i++) {
    const at = i * PROC_SIZE;
    const state = u32(b, at + OFF.state);
    if (!state) continue;
    const addr = base + at;
    const chan = u32(b, at + OFF.chan);
    let name = '';
    for (let k = 0; k < 16 && b[at + OFF.name + k]; k++) name += String.fromCharCode(b[at + OFF.name + k]!);
    let waiting = '';
    if (state === 1) {
      if (chan === ticks) waiting = 'for time to pass (sleep)';
      else if (cons !== undefined && chan === cons + 128) waiting = 'for a line from the console';
      else if (chan === addr) waiting = 'for a child to exit (wait)';
      else if (chan >= base && chan < base + NPROC * PROC_SIZE) waiting = 'to be started';
      else waiting = 'on a pipe';
    }
    out.push({
      addr,
      pid: u32(b, at + OFF.pid),
      ppid: pidAt.get(u32(b, at + OFF.parent)) ?? 0,
      state: STATES[state] ?? 'unused',
      waiting,
      name,
      size: u32(b, at + OFF.sz),
      heap: u32(b, at + OFF.heap),
      pagetable: u32(b, at + OFF.pagetable),
      syscalls: u32(b, at + OFF.syscalls),
      killed: u32(b, at + OFF.killed) !== 0,
      current: addr === cur,
    });
  }
  return out;
}

/** A process's user address space, from its page table: runs of pages with the same permissions. */
export function regions(m: Machine, p: Proc): Region[] {
  if (!p.pagetable) return [];
  const root = m.memory(p.pagetable, 4096, false);
  const out: Region[] = [];
  const stackLow = p.heap - USTACKPAGES * 4096;
  const what = (va: number, perm: string) => (va >= p.heap ? 'heap' : va >= stackLow ? 'stack' : perm.includes('x') ? 'code' : 'data');
  // User addresses are below 0x1000_0000: the first 64 root entries.
  for (let i = 0; i < 64; i++) {
    const pte = u32(root, i * 4);
    if (!(pte & 1)) continue;
    const table = m.memory((pte >>> 10) * 4096, 4096, false);
    for (let j = 0; j < 1024; j++) {
      const e = u32(table, j * 4);
      if (!(e & 1) || !(e & 16)) continue;
      const va = (i << 22) | (j << 12);
      const perm = `${e & 2 ? 'r' : '-'}${e & 4 ? 'w' : '-'}${e & 8 ? 'x' : '-'}`;
      const w = what(va, perm);
      const last = out.at(-1);
      if (last && last.to === va && last.perm === perm && last.what === w) {
        last.to += 4096;
        last.pages++;
      } else out.push({ from: va, to: va + 4096, perm, what: w, pages: 1 });
    }
  }
  return out;
}

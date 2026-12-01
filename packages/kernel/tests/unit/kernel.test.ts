import { readFileSync } from 'node:fs';
import { beforeAll, describe, expect, it } from 'vitest';
import { Machine, Stop } from '../../src/machine';
import { causeName, pteFlags } from '../../src/riscv';

let m: Machine;
const program = (name: string) => new Uint8Array(readFileSync(new URL(`../../public/programs/${name}.elf`, import.meta.url)));
beforeAll(async () => {
  m = await Machine.fromBytes(readFileSync(new URL('../../generated/glass_kernel.wasm', import.meta.url)));
});

describe('the machine built for the browser', () => {
  it('runs the traps program to the end, through every kind of trap', () => {
    expect(m.load(program('traps'))).toBeNull();
    expect(m.state()).toMatchObject({ pc: 0x80000000, prv: 3, ticks: 0 });
    expect(m.run(1_000_000)).toBe(Stop.Off);
    const s = m.state();
    expect(s.off).toBe(0);
    expect(m.uart(0)).toContain('1 + 2 + ... + 2000 = 2001000\n');
    const causes = new Set(s.traps.map((t) => causeName(t.cause)));
    expect([...causes].sort()).toEqual(['ecall from user mode', 'illegal instruction', 'machine timer interrupt']);
    // Every trap went from user mode to machine mode.
    expect(s.traps.every((t) => t.from === 0 && t.to === 3)).toBe(true);
  });

  it('pages memory in on demand, and the page table explains each address', () => {
    expect(m.load(program('paging'))).toBeNull();
    const syms = new Map(m.symbols());
    expect(syms.get('user_code')).toBeGreaterThan(0x80000000);
    // Run until the user program is running at 0x00400000, then look at its translation.
    while (m.state().pc !== 0x400000) expect(m.run(1)).toBe(Stop.Done);
    const s = m.state();
    expect(s.prv).toBe(0);
    const w = m.walk(0x400000, 0);
    expect(w.ok).toBe(true);
    expect(w.walk.paddr).toBe(syms.get('user_code'));
    expect(w.walk.ptes.map((p) => p[0])).toEqual([1, 0]);
    expect(pteFlags(w.walk.ptes[1]![2])).toMatch(/^VR·XU/);
    // The data area is not mapped yet: a store would fault (15 = store page fault).
    expect(m.walk(0x800000, 2)).toMatchObject({ ok: false, fault: 15 });
    // The code is readable through the page table, and disassembles.
    expect(m.code(0x400000, 1)[0]!.t).toBe('lui s0, 0x800');
    expect(m.run(1_000_000)).toBe(Stop.Off);
    expect(m.uart(0).match(/Page fault at/g)).toHaveLength(3);
    expect(m.memory(0x800000, 4, true)).toEqual([null, null, null, null]);
  });

  it('stops at breakpoints and steps back exactly', () => {
    expect(m.load(program('traps'))).toBeNull();
    const putn = new Map(m.symbols()).get('putn')!;
    m.breakpoints([putn]);
    expect(m.run(1_000_000)).toBe(Stop.Breakpoint);
    const at = m.state();
    expect(at.pc).toBe(putn);
    m.breakpoints([]);
    expect(m.run(500)).toBe(Stop.Done);
    expect(m.back(500)).toBe(true);
    const again = m.state();
    expect({ ...again, oldest: 0 }).toEqual({ ...at, oldest: 0 });
    // Going back further than the start stops at the start.
    expect(m.back(1_000_000)).toBe(true);
    expect(m.state()).toMatchObject({ ticks: 0, pc: 0x80000000, traps: [] });
    expect(m.uart(0)).toBe('');
  });

  it('refuses what is not a RISC-V program', () => {
    expect(m.load(new Uint8Array([1, 2, 3]))).toMatch(/not an ELF file/);
  });
});

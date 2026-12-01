import { readFileSync } from 'node:fs';
import { beforeAll, describe, expect, it } from 'vitest';
import { decode } from '../../src/disasm';
import { GAMES, OCTO, quirkBits, VIP } from '../../src/games';
import { Machine } from '../../src/machine';

let m: Machine;
beforeAll(async () => {
  m = await Machine.fromBytes(readFileSync(new URL('../../generated/glass_console.wasm', import.meta.url)));
});
const rom = (...words: number[]) => new Uint8Array(words.flatMap((w) => [w >> 8, w & 0xff]));

describe('the machine built for the browser', () => {
  it('runs every bundled program for ten seconds without an error', () => {
    for (const g of GAMES) {
      const bytes = new Uint8Array(readFileSync(new URL(`../../public/roms/${g.id}.ch8`, import.meta.url)));
      expect(m.load(bytes, quirkBits(g.quirks), g.ipf), g.id).toBeNull();
      m.frames(600);
      const s = m.state();
      expect(s.error, g.id).toBeNull();
      expect(s.frame).toBe(600);
      expect(m.display().some((p) => p === 1), `${g.id} draws something`).toBe(true);
    }
  });

  it('refuses a program too big for memory', () => {
    expect(m.load(new Uint8Array(4000), quirkBits(VIP), 15)).toMatch(/only 3584 fit/);
  });

  it('steps, explains a pixel, and goes back exactly', () => {
    // V0 = 10, V1 = 5, I = the font's "A" (0x50 + 10 × 5), draw it at (10, 5), then loop.
    expect(m.load(rom(0x600a, 0x6105, 0xf029, 0xd015, 0x1208), quirkBits(VIP), 15)).toBeNull();
    for (let i = 0; i < 4; i++) m.step();
    const s = m.state();
    expect(s.pc).toBe(0x208);
    expect(s.v.slice(0, 2)).toEqual([10, 5]);
    expect(m.display()[5 * 64 + 10]).toBe(1);
    const o = m.pixel(10, 5)!;
    expect(o).toMatchObject({ pc: 0x206, opcode: 0xd015, sprite: 0x82, row: 0 });
    expect(m.pixel(0, 0)).toBeNull();
    expect(m.back(1)).toBe(1);
    expect(m.state().pc).toBe(0x206);
    expect(m.display()[5 * 64 + 10]).toBe(0);
  });

  it('reports what stopped a broken program', () => {
    m.load(rom(0x00ee), quirkBits(VIP), 15);
    m.frames(1);
    expect(m.state().error).toMatch(/empty stack/);
  });

  it('keys reach the program (Fx0A waits for press and release)', () => {
    m.load(rom(0xf20a, 0x1202), quirkBits(OCTO), 15);
    m.frames(2);
    expect(m.state().pc).toBe(0x200);
    m.key(9, true);
    m.frames(2);
    m.key(9, false);
    m.frames(2);
    expect(m.state().v[2]).toBe(9);
  });
});

describe('the disassembler', () => {
  it.each([
    [0x00e0, 'CLS'],
    [0x00ee, 'RET'],
    [0x1234, 'JP 234'],
    [0x2abc, 'CALL ABC'],
    [0x3a42, 'SE VA, 42'],
    [0x8ab4, 'ADD VA, VB'],
    [0x8ab6, 'SHR VA, VB'],
    [0xa050, 'LD I, 050'],
    [0xd125, 'DRW V1, V2, 5'],
    [0xe39e, 'SKP V3'],
    [0xf40a, 'LD V4, K'],
    [0xf533, 'LD B, V5'],
    [0xf655, 'LD [I], V6'],
    [0x5121, 'DATA 5121'],
  ])('%s', (op, text) => {
    const d = decode(op);
    expect(d.text).toBe(text);
    expect(d.help.length).toBeGreaterThan(10);
  });
});

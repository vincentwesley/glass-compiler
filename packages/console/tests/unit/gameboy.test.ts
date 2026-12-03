import { readFileSync } from 'node:fs';
import { beforeAll, describe, expect, it } from 'vitest';
import { decodeGb } from '../../src/gb/disasm';
import { GameBoy } from '../../src/gb/machine';

let gb: GameBoy;
beforeAll(async () => {
  gb = await GameBoy.fromBytes(readFileSync(new URL('../../generated/glass_console.wasm', import.meta.url)));
});
const cart = (f: string) => new Uint8Array(readFileSync(new URL(`../../public/gb/${f}`, import.meta.url)));

describe('the Game Boy built for the browser', () => {
  it('runs cgb-acid2 on a Game Boy Color, in colour', () => {
    expect(gb.load(cart('cgb-acid2.gbc'))).toBeNull();
    gb.frames(60);
    const s = gb.state();
    expect(s.cgb).toBe(true);
    expect(s.bgPal).toHaveLength(32);
    // The picture uses many colours, not just four shades.
    expect(new Set(gb.rgb()).size).toBeGreaterThan(4);
    const banks = new Set<number>();
    const palettes = new Set<number>();
    for (let y = 0; y < 144; y += 2)
      for (let x = 0; x < 160; x += 2) {
        const p = gb.pixel(x, y);
        if (p.layer <= 2) {
          banks.add(p.bank!);
          palettes.add(p.palette!);
        }
      }
    expect([...banks].sort()).toEqual([0, 1]);
    expect(palettes.size).toBeGreaterThan(2);
  });

  it('runs both bundled cartridges and draws', () => {
    for (const f of ['life.gb', 'dmg-acid2.gb']) {
      expect(gb.load(cart(f)), f).toBeNull();
      gb.frames(120);
      const s = gb.state();
      expect(s.error, f).toBeNull();
      // Frames count only while the LCD is on (programs switch it off to load their tiles).
      expect(s.frame, f).toBeGreaterThan(100);
      expect(new Set(gb.screen()).size, `${f} draws more than one shade`).toBeGreaterThan(1);
    }
  });

  it('explains dmg-acid2’s pixels by layer, tile and sprite', () => {
    gb.load(cart('dmg-acid2.gb'));
    gb.frames(60);
    const layers = new Set<number>();
    for (let y = 0; y < 144; y += 4) for (let x = 0; x < 160; x += 4) layers.add(gb.pixel(x, y).layer);
    // The test picture uses the background, the window and sprites.
    expect([...layers].sort()).toEqual(expect.arrayContaining([0, 1, 2]));
    const p = gb.pixel(80, 72);
    expect(p.tileAddr).toBeGreaterThanOrEqual(0x8000);
  });

  it('steps one instruction back exactly, and frames back', () => {
    gb.load(cart('life.gb'));
    gb.frames(30);
    for (let i = 0; i < 10; i++) gb.step();
    const before = gb.state();
    gb.step();
    expect(gb.back(0)).toBe(true);
    const after = gb.state();
    expect({ pc: after.pc, a: after.a, steps: after.steps, cycles: after.cycles }).toEqual({ pc: before.pc, a: before.a, steps: before.steps, cycles: before.cycles });
    expect(gb.back(10)).toBe(true);
    expect(gb.state().frame).toBeLessThan(before.frame);
  });

  it('refuses what is not a cartridge, and reports a locked CPU', () => {
    expect(gb.load(new Uint8Array(100))).toMatch(/too small/);
    const rom = new Uint8Array(0x8000);
    rom[0x100] = 0xdd; // an opcode the SM83 doesn't have
    expect(gb.load(rom)).toBeNull();
    gb.frames(1);
    expect(gb.state().error).toMatch(/opcode DD at 0100 does not exist/);
  });

  it('produces sound samples and lets channels be muted', () => {
    gb.load(cart('life.gb'));
    gb.frames(10);
    const a = gb.audio();
    expect(a.length).toBeGreaterThan(48000 / 6); // stereo samples for about 10 frames
    gb.mute(0b1111);
    gb.frames(1);
    expect(gb.audio().every((x) => x === 0)).toBe(true);
  });
});

describe('the SM83 disassembler', () => {
  const at = (bytes: number[]) => (a: number) => bytes[a] ?? 0;
  it.each([
    [[0x00], 'NOP', 1],
    [[0x3e, 0x42], 'LD A, $42', 2],
    [[0x21, 0x34, 0x12], 'LD HL, $1234', 3],
    [[0x7e], 'LD A, [HL]', 1],
    [[0xc3, 0x50, 0x01], 'JP $0150', 3],
    [[0x20, 0xfe], 'JR NZ, $0000', 2],
    [[0xcb, 0x7c], 'BIT 7, H', 2],
    [[0xcb, 0x37], 'SWAP A', 2],
    [[0xe0, 0x40], 'LDH [$40], A', 2],
    [[0xf5], 'PUSH AF', 1],
    [[0xd9], 'RETI', 1],
    [[0xff], 'RST $38', 1],
    [[0x76], 'HALT', 1],
    [[0xdd], 'DB $DD', 1],
  ])('%j', (bytes, text, len) => {
    expect(decodeGb(at(bytes as number[]), 0)).toEqual({ text, len });
  });
});

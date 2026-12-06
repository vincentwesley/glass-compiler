// The Game Boy side of Glass Console's machine (the same WebAssembly module as
// the CHIP-8), wrapped in typed functions.

export interface GbState {
  a: number;
  f: number;
  b: number;
  c: number;
  d: number;
  e: number;
  h: number;
  l: number;
  sp: number;
  pc: number;
  ime: boolean;
  halted: boolean;
  ie: number;
  if: number;
  cycles: number;
  steps: number;
  frame: number;
  lcdc: number;
  stat: number;
  ly: number;
  lyc: number;
  scx: number;
  scy: number;
  wx: number;
  wy: number;
  bgp: number;
  obp0: number;
  obp1: number;
  mode: number;
  div: number;
  tima: number;
  tma: number;
  tac: number;
  levels: number[];
  buttons: number;
  title: string;
  mbc: string;
  back: number;
  last: { addr: number; value: number; write: boolean } | null;
  error: string | null;
  /** Game Boy Color mode, double speed, and the VRAM bank the CPU sees. */
  cgb: boolean;
  doubleSpeed: boolean;
  vbk: number;
  /** The Game Boy Color's 8 background and 8 sprite palettes: 32 15-bit colours each. */
  bgPal: number[];
  obPal: number[];
  /** The MBC3's clock (seconds, minutes, hours, day low byte, control), or null. */
  rtc: number[] | null;
}

/** Where a pixel came from. layer: 0 background, 1 window, 2 sprite, 3 nothing, 4 unknown (after stepping back). */
export interface GbPixel {
  layer: number;
  tile?: number;
  tileAddr?: number;
  row?: number;
  col?: number;
  sprite?: number;
  color?: number;
  /** Game Boy Color: the palette and VRAM bank (DMG sprites: 0 for OBP0, 1 for OBP1). */
  palette?: number;
  bank?: number;
  shade: number;
  /** The pixel's 15-bit colour. */
  rgb: number;
}

/** A 15-bit Game Boy Color colour as [r, g, b], each widened to 8 bits. */
export function rgb555(c: number): [number, number, number] {
  const e = (v: number) => (v << 3) | (v >> 2);
  return [e(c & 31), e((c >> 5) & 31), e((c >> 10) & 31)];
}

/** A 15-bit colour as #rrggbb. */
export function cssColour(c: number): string {
  return '#' + rgb555(c).map((v) => v.toString(16).padStart(2, '0')).join('');
}

interface Exports {
  memory: WebAssembly.Memory;
  gc_alloc(len: number): number;
  gc_free(ptr: number, len: number): void;
  gc_out_ptr(): number;
  gc_out_len(): number;
  gb_load(ptr: number, len: number): number;
  gb_frames(n: number): void;
  gb_step(): void;
  gb_back(frames: number): number;
  gb_reset(): void;
  gb_buttons(mask: number): void;
  gb_mute(mask: number): void;
  gb_screen(): number;
  gb_rgb(): number;
  gb_vram(): number;
  gb_oam(): number;
  gb_memory(addr: number, len: number): number;
  gb_audio(): number;
  gb_state(): number;
  gb_pixel(x: number, y: number): number;
}

const dec = new TextDecoder();

export class GameBoy {
  private constructor(private x: Exports) {}

  static async fromBytes(bytes: BufferSource): Promise<GameBoy> {
    const { instance } = await WebAssembly.instantiate(bytes, {});
    return new GameBoy(instance.exports as unknown as Exports);
  }

  private outBytes(): Uint8Array {
    return new Uint8Array(this.x.memory.buffer, this.x.gc_out_ptr(), this.x.gc_out_len()).slice();
  }
  private out(): string {
    return dec.decode(this.outBytes());
  }

  /** Loads a cartridge; returns an error message, or null. */
  load(rom: Uint8Array): string | null {
    const p = this.x.gc_alloc(rom.length);
    new Uint8Array(this.x.memory.buffer, p, rom.length).set(rom);
    try {
      return this.x.gb_load(p, rom.length) === 0 ? null : this.out();
    } finally {
      this.x.gc_free(p, rom.length);
    }
  }
  frames(n: number) {
    this.x.gb_frames(n);
  }
  step() {
    this.x.gb_step();
  }
  /** One instruction back (frames = 0) or `frames` frames back; false if there is no history. */
  back(frames = 0): boolean {
    return this.x.gb_back(frames) === 1;
  }
  reset() {
    this.x.gb_reset();
  }
  buttons(mask: number) {
    this.x.gb_buttons(mask);
  }
  mute(mask: number) {
    this.x.gb_mute(mask);
  }
  /** 160 × 144 shades (0 lightest – 3), a view. */
  screen(): Uint8Array {
    return new Uint8Array(this.x.memory.buffer, this.x.gb_screen(), 160 * 144);
  }
  /** 160 × 144 15-bit colours, a view. */
  rgb(): Uint16Array {
    return new Uint16Array(this.x.memory.buffer, this.x.gb_rgb(), 160 * 144);
  }
  /** Both VRAM banks (bank 1 is used only by the Game Boy Color). */
  vram(): Uint8Array {
    return new Uint8Array(this.x.memory.buffer, this.x.gb_vram(), 0x4000);
  }
  oam(): Uint8Array {
    return new Uint8Array(this.x.memory.buffer, this.x.gb_oam(), 160);
  }
  memory(addr: number, len: number): Uint8Array {
    this.x.gb_memory(addr, len);
    return this.outBytes();
  }
  /** Interleaved stereo samples at 48 kHz produced since the last call. */
  audio(): Float32Array {
    this.x.gb_audio();
    const b = this.outBytes();
    return new Float32Array(b.buffer, b.byteOffset, b.length / 4);
  }
  state(): GbState {
    this.x.gb_state();
    return JSON.parse(this.out()) as GbState;
  }
  pixel(x: number, y: number): GbPixel {
    this.x.gb_pixel(x, y);
    return JSON.parse(this.out()) as GbPixel;
  }
}

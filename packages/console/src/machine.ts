// Loads Glass Console's machine (Rust compiled to WebAssembly) and wraps its
// C-ABI exports. The display and memory are read straight out of its memory.

export interface MachineState {
  pc: number;
  i: number;
  v: number[];
  stack: number[];
  delay: number;
  sound: number;
  frame: number;
  steps: number;
  ipf: number;
  quirks: number;
  keys: number[];
  lastMem: { addr: number; len: number; write: boolean } | null;
  /** How many remembered states there are to go back to. */
  back: number;
  error: string | null;
}

export interface PixelOrigin {
  step: number;
  frame: number;
  pc: number;
  opcode: number;
  sprite: number;
  row: number;
}

interface Exports {
  memory: WebAssembly.Memory;
  gc_alloc(len: number): number;
  gc_free(ptr: number, len: number): void;
  gc_out_ptr(): number;
  gc_out_len(): number;
  gc_load(ptr: number, len: number, quirks: number, ipf: number): number;
  gc_set(quirks: number, ipf: number): void;
  gc_key(key: number, down: number): void;
  gc_frames(n: number): void;
  gc_step(): void;
  gc_back(n: number): number;
  gc_reset(): void;
  gc_display(): number;
  gc_memory(): number;
  gc_state(): number;
  gc_pixel(x: number, y: number): number;
}

const dec = new TextDecoder();

export class Machine {
  private constructor(private x: Exports) {}

  static async fromBytes(bytes: BufferSource): Promise<Machine> {
    const { instance } = await WebAssembly.instantiate(bytes, {});
    return new Machine(instance.exports as unknown as Exports);
  }

  private out(): string {
    return dec.decode(new Uint8Array(this.x.memory.buffer, this.x.gc_out_ptr(), this.x.gc_out_len()));
  }

  /** Loads a program; returns an error message, or null. */
  load(rom: Uint8Array, quirks: number, ipf: number): string | null {
    const p = this.x.gc_alloc(rom.length);
    new Uint8Array(this.x.memory.buffer, p, rom.length).set(rom);
    try {
      return this.x.gc_load(p, rom.length, quirks, ipf) === 0 ? null : this.out();
    } finally {
      this.x.gc_free(p, rom.length);
    }
  }

  configure(quirks: number, ipf: number) {
    this.x.gc_set(quirks, ipf);
  }
  key(k: number, down: boolean) {
    this.x.gc_key(k, down ? 1 : 0);
  }
  frames(n: number) {
    this.x.gc_frames(n);
  }
  step() {
    this.x.gc_step();
  }
  back(n: number): number {
    return this.x.gc_back(n);
  }
  reset() {
    this.x.gc_reset();
  }
  /** 64 × 32 bytes, 1 for a lit pixel (a view: copy it to keep it). */
  display(): Uint8Array {
    return new Uint8Array(this.x.memory.buffer, this.x.gc_display(), 64 * 32);
  }
  /** The 4 KiB of CHIP-8 memory (a view). */
  memory(): Uint8Array {
    return new Uint8Array(this.x.memory.buffer, this.x.gc_memory(), 4096);
  }
  state(): MachineState {
    this.x.gc_state();
    return JSON.parse(this.out()) as MachineState;
  }
  pixel(x: number, y: number): PixelOrigin | null {
    this.x.gc_pixel(x, y);
    return JSON.parse(this.out()) as PixelOrigin | null;
  }
}

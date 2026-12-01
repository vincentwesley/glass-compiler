// Glass Kernel's RISC-V machine (Rust compiled to WebAssembly), wrapped in typed functions.

export interface TrapRecord {
  cause: number;
  tval: number;
  pc: number;
  from: number;
  to: number;
  tick: number;
}

export interface WalkRecord {
  vaddr: number;
  /** [level, address of the entry, the entry]. */
  ptes: [number, number, number][];
  paddr: number | null;
}

export interface KState {
  x: number[];
  pc: number;
  /** Privilege mode: 0 user, 1 supervisor, 3 machine. */
  prv: number;
  wfi: boolean;
  ticks: number;
  steps: number;
  mtime: number;
  mtimecmp: number | null;
  mstatus: number;
  misa: number;
  medeleg: number;
  mideleg: number;
  mie: number;
  mip: number;
  mtvec: number;
  mscratch: number;
  mepc: number;
  mcause: number;
  mtval: number;
  stvec: number;
  sscratch: number;
  sepc: number;
  scause: number;
  stval: number;
  satp: number;
  /** null while on; 0 when switched off normally, or the failure code. */
  off: number | null;
  tohost: number;
  /** Bytes written to the UART so far. */
  uart: number;
  /** The earliest tick the machine can go back to. */
  oldest: number;
  /** Newest first. */
  traps: TrapRecord[];
  walk: WalkRecord | null;
  last: { addr: number; value: number; write: boolean } | null;
}

export interface CodeLine {
  a: number;
  w: number | null;
  t: string;
}

export const enum Stop {
  Done = 0,
  Breakpoint = 1,
  Off = 2,
  Idle = 3,
}

interface Exports {
  memory: WebAssembly.Memory;
  gk_alloc(len: number): number;
  gk_free(ptr: number, len: number): void;
  gk_out_ptr(): number;
  gk_out_len(): number;
  gk_load(ptr: number, len: number): number;
  gk_load_os(ptr: number, len: number, dptr: number, dlen: number): number;
  gk_disk(block: number): number;
  gk_run(n: number): number;
  gk_back(n: number): number;
  gk_reset(): void;
  gk_key(b: number): void;
  gk_breaks(ptr: number, n: number): void;
  gk_state(): number;
  gk_uart(from: number): number;
  gk_code(addr: number, count: number): number;
  gk_memory(addr: number, len: number, virt: number): number;
  gk_walk(va: number, kind: number): number;
  gk_symbols(): number;
}

const dec = new TextDecoder();

export class Machine {
  private constructor(private x: Exports) {}

  static async fromBytes(bytes: BufferSource): Promise<Machine> {
    const { instance } = await WebAssembly.instantiate(bytes, {});
    return new Machine(instance.exports as unknown as Exports);
  }

  private outBytes(): Uint8Array {
    return new Uint8Array(this.x.memory.buffer, this.x.gk_out_ptr(), this.x.gk_out_len()).slice();
  }
  private json<T>(): T {
    return JSON.parse(dec.decode(this.outBytes())) as T;
  }
  private withBytes<T>(b: Uint8Array, f: (p: number) => T): T {
    const p = this.x.gk_alloc(b.length);
    new Uint8Array(this.x.memory.buffer, p, b.length).set(b);
    try {
      return f(p);
    } finally {
      this.x.gk_free(p, b.length);
    }
  }

  /** Loads a RISC-V ELF program; returns an error message, or null. */
  load(elf: Uint8Array): string | null {
    return this.withBytes(elf, (p) => (this.x.gk_load(p, elf.length) === 0 ? null : dec.decode(this.outBytes())));
  }
  /** Boots Glass OS: its kernel and its disk image; returns an error message, or null. */
  loadOs(elf: Uint8Array, disk: Uint8Array): string | null {
    return this.withBytes(elf, (p) => this.withBytes(disk, (d) => (this.x.gk_load_os(p, elf.length, d, disk.length) === 0 ? null : dec.decode(this.outBytes()))));
  }
  /** One 4 KiB block of the disk as it is now (empty if there is none). */
  disk(block: number): Uint8Array {
    this.x.gk_disk(block);
    return this.outBytes();
  }
  run(n: number): Stop {
    return this.x.gk_run(n) as Stop;
  }
  /** Goes back `n` steps; false if there is no history that far. */
  back(n: number): boolean {
    return this.x.gk_back(n) === 1;
  }
  reset() {
    this.x.gk_reset();
  }
  key(b: number) {
    this.x.gk_key(b);
  }
  breakpoints(addrs: number[]) {
    const b = new Uint8Array(new Uint32Array(addrs.map((a) => a >>> 0)).buffer);
    this.withBytes(b, (p) => this.x.gk_breaks(p, addrs.length));
  }
  state(): KState {
    this.x.gk_state();
    return this.json<KState>();
  }
  /** UART output from byte `from` on. */
  uart(from: number): string {
    this.x.gk_uart(from);
    return dec.decode(this.outBytes());
  }
  code(addr: number, count: number): CodeLine[] {
    this.x.gk_code(addr >>> 0, count);
    return this.json<CodeLine[]>();
  }
  /** Bytes, and whether each is RAM (null if not), read through the page table now or physically. */
  memory(addr: number, len: number, virt: boolean): (number | null)[] {
    this.x.gk_memory(addr >>> 0, len, virt ? 1 : 0);
    const b = this.outBytes();
    const out: (number | null)[] = [];
    for (let i = 0; i < b.length; i += 2) out.push(b[i + 1] ? b[i]! : null);
    return out;
  }
  /** How the hart would translate `va` now: kind 0 fetch, 1 load, 2 store. */
  walk(va: number, kind: number): { ok: boolean; fault: number | null; walk: WalkRecord } {
    this.x.gk_walk(va >>> 0, kind);
    return this.json();
  }
  symbols(): [string, number][] {
    this.x.gk_symbols();
    return this.json<[string, number][]>();
  }
}

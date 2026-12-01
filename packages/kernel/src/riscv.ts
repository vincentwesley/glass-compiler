// RISC-V names for the page: privilege modes, trap causes, CSR bits.

export const hex = (n: number, w = 8) => (n >>> 0).toString(16).padStart(w, '0');
export const MODES: Record<number, string> = { 0: 'U', 1: 'S', 3: 'M' };
export const MODE_NAMES: Record<number, string> = { 0: 'user', 1: 'supervisor', 3: 'machine' };

export const REGS = ['zero', 'ra', 'sp', 'gp', 'tp', 't0', 't1', 't2', 's0', 's1', 'a0', 'a1', 'a2', 'a3', 'a4', 'a5', 'a6', 'a7', 's2', 's3', 's4', 's5', 's6', 's7', 's8', 's9', 's10', 's11', 't3', 't4', 't5', 't6'];

const EXCEPTIONS: Record<number, string> = {
  0: 'instruction address misaligned',
  1: 'instruction access fault',
  2: 'illegal instruction',
  3: 'breakpoint',
  4: 'load address misaligned',
  5: 'load access fault',
  6: 'store address misaligned',
  7: 'store access fault',
  8: 'ecall from user mode',
  9: 'ecall from supervisor mode',
  11: 'ecall from machine mode',
  12: 'instruction page fault',
  13: 'load page fault',
  15: 'store page fault',
};
const INTERRUPTS: Record<number, string> = {
  1: 'supervisor software interrupt',
  3: 'machine software interrupt',
  5: 'supervisor timer interrupt',
  7: 'machine timer interrupt',
  9: 'supervisor external interrupt',
  11: 'machine external interrupt',
};

/** A trap cause (mcause or scause) in words. */
export function causeName(cause: number): string {
  const interrupt = cause < 0 || cause >= 0x80000000;
  const code = cause & 0x7fffffff;
  return (interrupt ? INTERRUPTS[code] : EXCEPTIONS[code]) ?? `cause ${code}`;
}
export const isInterrupt = (cause: number) => cause < 0 || cause >= 0x80000000;

/** mstatus fields worth showing, as [name, value, meaning]. */
export function mstatusFields(v: number): [string, number, string][] {
  const mpp = (v >> 11) & 3;
  return [
    ['MIE', (v >> 3) & 1, 'machine interrupts enabled'],
    ['MPIE', (v >> 7) & 1, 'MIE before the last trap to M'],
    ['MPP', mpp, `mode before the last trap to M: ${MODE_NAMES[mpp] ?? '?'}`],
    ['SIE', (v >> 1) & 1, 'supervisor interrupts enabled'],
    ['SPIE', (v >> 5) & 1, 'SIE before the last trap to S'],
    ['SPP', (v >> 8) & 1, `mode before the last trap to S: ${(v >> 8) & 1 ? 'supervisor' : 'user'}`],
    ['MPRV', (v >> 17) & 1, 'M loads and stores as if in MPP'],
    ['SUM', (v >> 18) & 1, 'S may touch user pages'],
    ['MXR', (v >> 19) & 1, 'execute-only pages readable'],
  ];
}

/** The flags of a page-table entry, as letters (V R W X U G A D, dash when clear). */
export function pteFlags(pte: number): string {
  return 'VRWXUGAD'
    .split('')
    .map((c, i) => (pte & (1 << i) ? c : '·'))
    .join('');
}

/** The interrupt bits of mie/mip as names. */
export function irqBits(v: number): string {
  const names: [number, string][] = [
    [11, 'MEI'],
    [7, 'MTI'],
    [3, 'MSI'],
    [9, 'SEI'],
    [5, 'STI'],
    [1, 'SSI'],
  ];
  const on = names.filter(([b]) => v & (1 << b)).map(([, n]) => n);
  return on.length ? on.join(' ') : 'none';
}

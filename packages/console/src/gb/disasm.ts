// SM83 (the Game Boy CPU) instructions as text, with their length, for the
// code panel. Operands follow the usual RGBDS spelling.

const R = ['B', 'C', 'D', 'E', 'H', 'L', '[HL]', 'A'];
const RP = ['BC', 'DE', 'HL', 'SP'];
const RP2 = ['BC', 'DE', 'HL', 'AF'];
const CC = ['NZ', 'Z', 'NC', 'C'];
const ALU = ['ADD A,', 'ADC A,', 'SUB', 'SBC A,', 'AND', 'XOR', 'OR', 'CP'];
const ROT = ['RLC', 'RRC', 'RL', 'RR', 'SLA', 'SRA', 'SWAP', 'SRL'];

export const hex = (n: number, w = 2) => n.toString(16).toUpperCase().padStart(w, '0');

export interface GbInstr {
  text: string;
  len: number;
}

/** Decodes the instruction at `pc`, reading bytes with `at`. */
export function decodeGb(at: (addr: number) => number, pc: number): GbInstr {
  const op = at(pc);
  const n8 = () => `$${hex(at((pc + 1) & 0xffff))}`;
  const n16 = () => `$${hex(at((pc + 1) & 0xffff) | (at((pc + 2) & 0xffff) << 8), 4)}`;
  const e8 = () => {
    const e = (at((pc + 1) & 0xffff) << 24) >> 24;
    return `$${hex((pc + 2 + e) & 0xffff, 4)}`;
  };
  const x = op >> 6;
  const y = (op >> 3) & 7;
  const z = op & 7;
  const d = (text: string, len = 1): GbInstr => ({ text, len });
  if (op === 0xcb) {
    const cb = at((pc + 1) & 0xffff);
    const cx = cb >> 6;
    const cy = (cb >> 3) & 7;
    const r = R[cb & 7]!;
    if (cx === 0) return d(`${ROT[cy]} ${r}`, 2);
    return d(`${['', 'BIT', 'RES', 'SET'][cx]} ${cy}, ${r}`, 2);
  }
  if (x === 1) return op === 0x76 ? d('HALT') : d(`LD ${R[y]}, ${R[z]}`);
  if (x === 2) return d(`${ALU[y]} ${R[z]}`);
  if (x === 0) {
    switch (z) {
      case 0:
        if (y === 0) return d('NOP');
        if (y === 1) return d(`LD [${n16()}], SP`, 3);
        if (y === 2) return d('STOP', 2);
        if (y === 3) return d(`JR ${e8()}`, 2);
        return d(`JR ${CC[y - 4]}, ${e8()}`, 2);
      case 1:
        return y & 1 ? d(`ADD HL, ${RP[y >> 1]}`) : d(`LD ${RP[y >> 1]}, ${n16()}`, 3);
      case 2: {
        const m = ['[BC]', '[DE]', '[HL+]', '[HL-]'][y >> 1]!;
        return y & 1 ? d(`LD A, ${m}`) : d(`LD ${m}, A`);
      }
      case 3:
        return d(`${y & 1 ? 'DEC' : 'INC'} ${RP[y >> 1]}`);
      case 4:
        return d(`INC ${R[y]}`);
      case 5:
        return d(`DEC ${R[y]}`);
      case 6:
        return d(`LD ${R[y]}, ${n8()}`, 2);
      default:
        return d(['RLCA', 'RRCA', 'RLA', 'RRA', 'DAA', 'CPL', 'SCF', 'CCF'][y]!);
    }
  }
  // x === 3
  switch (z) {
    case 0:
      if (y < 4) return d(`RET ${CC[y]}`);
      if (y === 4) return d(`LDH [${n8()}], A`, 2);
      if (y === 5) return d(`ADD SP, ${n8()}`, 2);
      if (y === 6) return d(`LDH A, [${n8()}]`, 2);
      return d(`LD HL, SP+${n8()}`, 2);
    case 1:
      if (!(y & 1)) return d(`POP ${RP2[y >> 1]}`);
      return d(['RET', 'RETI', 'JP HL', 'LD SP, HL'][y >> 1]!);
    case 2:
      if (y < 4) return d(`JP ${CC[y]}, ${n16()}`, 3);
      if (y === 4) return d('LDH [C], A');
      if (y === 5) return d(`LD [${n16()}], A`, 3);
      if (y === 6) return d('LDH A, [C]');
      return d(`LD A, [${n16()}]`, 3);
    case 3:
      if (y === 0) return d(`JP ${n16()}`, 3);
      if (y === 6) return d('DI');
      if (y === 7) return d('EI');
      return d(`DB $${hex(op)}`); // not an instruction
    case 4:
      return y < 4 ? d(`CALL ${CC[y]}, ${n16()}`, 3) : d(`DB $${hex(op)}`);
    case 5:
      if (!(y & 1)) return d(`PUSH ${RP2[y >> 1]}`);
      return y === 1 ? d(`CALL ${n16()}`, 3) : d(`DB $${hex(op)}`);
    case 6:
      return d(`${ALU[y]} ${n8()}`, 2);
    default:
      return d(`RST $${hex(y * 8)}`);
  }
}

// CHIP-8 instructions as text (Cowgod's mnemonics), with a plain-English
// explanation of each, for the code panel and the pixel explainer.

const hex = (n: number, w = 1) => n.toString(16).toUpperCase().padStart(w, '0');

export interface Decoded {
  text: string;
  /** What it does, in words. */
  help: string;
  /** For jumps and calls: where it goes. */
  target?: number;
}

export function decode(op: number): Decoded {
  const x = (op >> 8) & 0xf;
  const y = (op >> 4) & 0xf;
  const n = op & 0xf;
  const nn = op & 0xff;
  const nnn = op & 0xfff;
  const V = (r: number) => `V${hex(r)}`;
  const d = (text: string, help: string, target?: number): Decoded => ({ text, help, ...(target !== undefined ? { target } : {}) });
  switch (op >> 12) {
    case 0x0:
      if (op === 0x00e0) return d('CLS', 'Clears the screen.');
      if (op === 0x00ee) return d('RET', 'Returns from a subroutine: the address on top of the stack becomes the PC.');
      return d(`SYS ${hex(nnn, 3)}`, 'Calls COSMAC VIP machine code. Not supported: the machine stops.');
    case 0x1:
      return d(`JP ${hex(nnn, 3)}`, `Jumps to ${hex(nnn, 3)}.`, nnn);
    case 0x2:
      return d(`CALL ${hex(nnn, 3)}`, `Calls the subroutine at ${hex(nnn, 3)}, pushing the return address on the stack.`, nnn);
    case 0x3:
      return d(`SE ${V(x)}, ${hex(nn, 2)}`, `Skips the next instruction if ${V(x)} equals ${hex(nn, 2)}.`);
    case 0x4:
      return d(`SNE ${V(x)}, ${hex(nn, 2)}`, `Skips the next instruction if ${V(x)} is not ${hex(nn, 2)}.`);
    case 0x5:
      return n === 0 ? d(`SE ${V(x)}, ${V(y)}`, `Skips the next instruction if ${V(x)} equals ${V(y)}.`) : d(`DATA ${hex(op, 4)}`, 'Not an instruction.');
    case 0x6:
      return d(`LD ${V(x)}, ${hex(nn, 2)}`, `Sets ${V(x)} to ${hex(nn, 2)} (${nn}).`);
    case 0x7:
      return d(`ADD ${V(x)}, ${hex(nn, 2)}`, `Adds ${nn} to ${V(x)}, wrapping at 256. VF is not changed.`);
    case 0x8:
      switch (n) {
        case 0x0:
          return d(`LD ${V(x)}, ${V(y)}`, `Copies ${V(y)} into ${V(x)}.`);
        case 0x1:
          return d(`OR ${V(x)}, ${V(y)}`, `${V(x)} |= ${V(y)}. On the COSMAC VIP this also resets VF to 0.`);
        case 0x2:
          return d(`AND ${V(x)}, ${V(y)}`, `${V(x)} &= ${V(y)}. On the COSMAC VIP this also resets VF to 0.`);
        case 0x3:
          return d(`XOR ${V(x)}, ${V(y)}`, `${V(x)} ^= ${V(y)}. On the COSMAC VIP this also resets VF to 0.`);
        case 0x4:
          return d(`ADD ${V(x)}, ${V(y)}`, `${V(x)} += ${V(y)}; VF becomes 1 if it carried past 255, else 0.`);
        case 0x5:
          return d(`SUB ${V(x)}, ${V(y)}`, `${V(x)} -= ${V(y)}; VF becomes 1 if there was no borrow, else 0.`);
        case 0x6:
          return d(`SHR ${V(x)}, ${V(y)}`, `${V(x)} = ${V(y)} >> 1 (the VIP shifts VY); VF gets the bit shifted out.`);
        case 0x7:
          return d(`SUBN ${V(x)}, ${V(y)}`, `${V(x)} = ${V(y)} - ${V(x)}; VF becomes 1 if there was no borrow, else 0.`);
        case 0xe:
          return d(`SHL ${V(x)}, ${V(y)}`, `${V(x)} = ${V(y)} << 1 (the VIP shifts VY); VF gets the bit shifted out.`);
        default:
          return d(`DATA ${hex(op, 4)}`, 'Not an instruction.');
      }
    case 0x9:
      return n === 0 ? d(`SNE ${V(x)}, ${V(y)}`, `Skips the next instruction if ${V(x)} is not ${V(y)}.`) : d(`DATA ${hex(op, 4)}`, 'Not an instruction.');
    case 0xa:
      return d(`LD I, ${hex(nnn, 3)}`, `Points I at ${hex(nnn, 3)} (usually a sprite or some data).`);
    case 0xb:
      return d(`JP V0, ${hex(nnn, 3)}`, `Jumps to ${hex(nnn, 3)} plus V0.`);
    case 0xc:
      return d(`RND ${V(x)}, ${hex(nn, 2)}`, `Sets ${V(x)} to a random byte ANDed with ${hex(nn, 2)}.`);
    case 0xd:
      return d(
        `DRW ${V(x)}, ${V(y)}, ${n}`,
        `Draws the ${n}-row sprite at I at (${V(x)}, ${V(y)}), XORing it onto the screen; VF becomes 1 if it erased a lit pixel. On the VIP it then waits for the next frame.`,
      );
    case 0xe:
      if (nn === 0x9e) return d(`SKP ${V(x)}`, `Skips the next instruction if the key in ${V(x)} is held down.`);
      if (nn === 0xa1) return d(`SKNP ${V(x)}`, `Skips the next instruction if the key in ${V(x)} is not held down.`);
      return d(`DATA ${hex(op, 4)}`, 'Not an instruction.');
    case 0xf:
      switch (nn) {
        case 0x07:
          return d(`LD ${V(x)}, DT`, `Reads the delay timer into ${V(x)}.`);
        case 0x0a:
          return d(`LD ${V(x)}, K`, `Waits until a key is pressed and released, then puts it in ${V(x)}.`);
        case 0x15:
          return d(`LD DT, ${V(x)}`, `Sets the delay timer to ${V(x)}; it counts down 60 times a second.`);
        case 0x18:
          return d(`LD ST, ${V(x)}`, `Sets the sound timer to ${V(x)}; the buzzer sounds while it is above 0.`);
        case 0x1e:
          return d(`ADD I, ${V(x)}`, `Adds ${V(x)} to I.`);
        case 0x29:
          return d(`LD F, ${V(x)}`, `Points I at the built-in font's picture of the digit in ${V(x)}.`);
        case 0x33:
          return d(`LD B, ${V(x)}`, `Writes ${V(x)} as three decimal digits at I, I+1 and I+2.`);
        case 0x55:
          return d(`LD [I], ${V(x)}`, `Stores V0 to ${V(x)} in memory at I; on the VIP, I moves past them.`);
        case 0x65:
          return d(`LD ${V(x)}, [I]`, `Loads V0 to ${V(x)} from memory at I; on the VIP, I moves past them.`);
        default:
          return d(`DATA ${hex(op, 4)}`, 'Not an instruction.');
      }
    default:
      return d(`DATA ${hex(op, 4)}`, 'Not an instruction.');
  }
}

export { hex };

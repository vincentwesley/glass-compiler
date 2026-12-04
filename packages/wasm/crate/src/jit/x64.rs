//! A small x86-64 assembler: exactly the instructions Glass Wasm's JIT emits,
//! encoded by hand (REX prefix, opcode, ModRM, SIB, displacement, immediate),
//! with labels for forward and backward jumps.

pub const RAX: u8 = 0;
pub const RCX: u8 = 1;
pub const RDX: u8 = 2;
pub const RBX: u8 = 3;
pub const RSP: u8 = 4;
pub const RBP: u8 = 5;
pub const RSI: u8 = 6;
pub const RDI: u8 = 7;
pub const R8: u8 = 8;
pub const R9: u8 = 9;
pub const R10: u8 = 10;
pub const R11: u8 = 11;
pub const R12: u8 = 12;
pub const R13: u8 = 13;
pub const R14: u8 = 14;
pub const R15: u8 = 15;

/// Condition codes for jcc and setcc.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cond {
    O = 0x0,
    B = 0x2,  // unsigned <
    AE = 0x3, // unsigned >=
    E = 0x4,
    NE = 0x5,
    P = 0xa, // parity: unordered after ucomis
    NP = 0xb,
    BE = 0x6, // unsigned <=
    A = 0x7,  // unsigned >
    L = 0xc,  // signed <
    GE = 0xd,
    LE = 0xe,
    G = 0xf,
}

impl Cond {
    /// The opposite condition (x86 pairs them, differing in the lowest bit).
    pub fn invert(self) -> Cond {
        use Cond::*;
        match self {
            O => unreachable!("no-overflow is never needed"),
            B => AE,
            AE => B,
            E => NE,
            NE => E,
            P => NP,
            NP => P,
            BE => A,
            A => BE,
            L => GE,
            GE => L,
            LE => G,
            G => LE,
        }
    }
}

/// A memory operand: [base + index + disp].
#[derive(Clone, Copy)]
pub struct Mem {
    pub base: u8,
    pub index: Option<u8>,
    pub disp: i32,
}

pub fn mem(base: u8, disp: i32) -> Mem {
    Mem {
        base,
        index: None,
        disp,
    }
}
pub fn mem_idx(base: u8, index: u8, disp: i32) -> Mem {
    Mem {
        base,
        index: Some(index),
        disp,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Label(pub usize);

#[derive(Default)]
pub struct Asm {
    pub code: Vec<u8>,
    labels: Vec<Option<usize>>,
    /// (where the rel32 is, which label)
    fixups: Vec<(usize, Label)>,
}

impl Asm {
    pub fn new() -> Asm {
        Asm::default()
    }

    pub fn label(&mut self) -> Label {
        self.labels.push(None);
        Label(self.labels.len() - 1)
    }

    pub fn bind(&mut self, l: Label) {
        debug_assert!(self.labels[l.0].is_none(), "label bound twice");
        self.labels[l.0] = Some(self.code.len());
    }

    /// Resolves every jump. Returns the code.
    pub fn finish(mut self) -> Vec<u8> {
        for (at, l) in core::mem::take(&mut self.fixups) {
            let target = self.labels[l.0].expect("every label used is bound");
            let rel = target as i64 - (at as i64 + 4);
            self.code[at..at + 4].copy_from_slice(&(rel as i32).to_le_bytes());
        }
        self.code
    }

    fn b(&mut self, x: u8) {
        self.code.push(x);
    }
    fn d32(&mut self, x: i32) {
        self.code.extend_from_slice(&x.to_le_bytes());
    }

    fn rex(&mut self, w: bool, reg: u8, index: u8, base: u8, force: bool) {
        let r = 0x40
            | (w as u8) << 3
            | ((reg >> 3) & 1) << 2
            | ((index >> 3) & 1) << 1
            | ((base >> 3) & 1);
        if r != 0x40 || force {
            self.b(r);
        }
    }

    /// opcode with a register operand (reg field) and a memory operand.
    fn op_mem(&mut self, w: bool, opcode: &[u8], reg: u8, m: Mem) {
        self.op_mem_rex(w, opcode, reg, m, false);
    }

    /// The same, with `force` writing a REX prefix even when it is 0x40 (byte registers).
    fn op_mem_rex(&mut self, w: bool, opcode: &[u8], reg: u8, m: Mem, force: bool) {
        self.rex(w, reg, m.index.unwrap_or(0), m.base, force);
        self.code.extend_from_slice(opcode);
        let r = (reg & 7) << 3;
        let need_sib = m.index.is_some() || m.base & 7 == RSP;
        // [rbp]/[r13] always need a displacement.
        let (modbits, disp8) = if m.disp == 0 && m.base & 7 != RBP {
            (0u8, false)
        } else if (-128..128).contains(&m.disp) {
            (1, true)
        } else {
            (2, false)
        };
        if need_sib {
            self.b(modbits << 6 | r | 4);
            let idx = m.index.unwrap_or(RSP); // 100 = no index
            self.b((idx & 7) << 3 | (m.base & 7));
        } else {
            self.b(modbits << 6 | r | (m.base & 7));
        }
        if disp8 {
            self.b(m.disp as i8 as u8);
        } else if modbits == 2 {
            self.d32(m.disp);
        }
    }

    /// opcode with two register operands: reg field and rm field.
    fn op_rr(&mut self, w: bool, opcode: &[u8], reg: u8, rm: u8) {
        self.rex(w, reg, 0, rm, false);
        self.code.extend_from_slice(opcode);
        self.b(0xc0 | (reg & 7) << 3 | (rm & 7));
    }

    // ---- moves ----

    /// mov r64, imm64 (or a shorter form when it fits).
    pub fn mov_imm(&mut self, r: u8, v: u64) {
        if v <= u32::MAX as u64 {
            self.rex(false, 0, 0, r, false);
            self.b(0xb8 + (r & 7));
            self.d32(v as u32 as i32);
        } else {
            self.rex(true, 0, 0, r, false);
            self.b(0xb8 + (r & 7));
            self.code.extend_from_slice(&v.to_le_bytes());
        }
    }
    /// mov r64, [m]
    pub fn load64(&mut self, r: u8, m: Mem) {
        self.op_mem(true, &[0x8b], r, m);
    }
    /// mov r32, [m] (zero-extends)
    pub fn load32(&mut self, r: u8, m: Mem) {
        self.op_mem(false, &[0x8b], r, m);
    }
    /// mov [m], r64
    pub fn store64(&mut self, m: Mem, r: u8) {
        self.op_mem(true, &[0x89], r, m);
    }
    /// mov [m], r32
    pub fn store32(&mut self, m: Mem, r: u8) {
        self.op_mem(false, &[0x89], r, m);
    }
    /// mov [m], r16
    pub fn store16(&mut self, m: Mem, r: u8) {
        self.b(0x66);
        self.op_mem(false, &[0x89], r, m);
    }
    /// mov [m], r8 (always with a REX, so the low byte of rsi/rdi is meant, not dh/bh)
    pub fn store8(&mut self, m: Mem, r: u8) {
        self.op_mem_rex(false, &[0x88], r, m, true);
    }
    /// movzx r32, byte/word [m]; movsx r64, byte/word/dword [m]
    pub fn load8u(&mut self, r: u8, m: Mem) {
        self.op_mem(false, &[0x0f, 0xb6], r, m);
    }
    pub fn load16u(&mut self, r: u8, m: Mem) {
        self.op_mem(false, &[0x0f, 0xb7], r, m);
    }
    pub fn load8s(&mut self, w: bool, r: u8, m: Mem) {
        self.op_mem(w, &[0x0f, 0xbe], r, m);
    }
    pub fn load16s(&mut self, w: bool, r: u8, m: Mem) {
        self.op_mem(w, &[0x0f, 0xbf], r, m);
    }
    pub fn load32s(&mut self, r: u8, m: Mem) {
        self.op_mem(true, &[0x63], r, m);
    }
    /// mov dst, src (64 or 32 bits; 32 zero-extends)
    pub fn mov_rr(&mut self, w: bool, dst: u8, src: u8) {
        self.op_rr(w, &[0x89], src, dst);
    }
    /// movsxd r64, r32
    pub fn movsxd(&mut self, dst: u8, src: u8) {
        self.op_rr(true, &[0x63], dst, src);
    }
    pub fn lea(&mut self, r: u8, m: Mem) {
        self.op_mem(true, &[0x8d], r, m);
    }

    // ---- arithmetic ----

    /// add/or/and/sub/xor/cmp dst, src: op is the ALU group number (0 add, 1 or, 4 and, 5 sub, 6 xor, 7 cmp).
    pub fn alu_rr(&mut self, w: bool, op: u8, dst: u8, src: u8) {
        self.op_rr(w, &[op << 3 | 1], src, dst);
    }
    /// ALU op with an imm32 (sign-extended for 64-bit).
    pub fn alu_ri(&mut self, w: bool, op: u8, dst: u8, imm: i32) {
        self.op_rr(w, &[0x81], op, dst);
        self.d32(imm);
    }
    /// ALU op dst, [m]
    pub fn alu_rm(&mut self, w: bool, op: u8, dst: u8, m: Mem) {
        self.op_mem(w, &[op << 3 | 3], dst, m);
    }
    pub fn imul_rr(&mut self, w: bool, dst: u8, src: u8) {
        self.op_rr(w, &[0x0f, 0xaf], dst, src);
    }
    /// test a, b
    pub fn test_rr(&mut self, w: bool, a: u8, b: u8) {
        self.op_rr(w, &[0x85], b, a);
    }
    /// Group 3 (f7): 2 not, 3 neg, 6 div, 7 idiv on r.
    pub fn group3(&mut self, w: bool, ext: u8, r: u8) {
        self.op_rr(w, &[0xf7], ext, r);
    }
    /// Shift/rotate by cl: 0 rol, 1 ror, 4 shl, 5 shr, 7 sar.
    pub fn shift_cl(&mut self, w: bool, ext: u8, r: u8) {
        self.op_rr(w, &[0xd3], ext, r);
    }
    /// cdq (32) or cqo (64): sign-extend eax/rax into edx/rdx.
    pub fn cdq(&mut self, w: bool) {
        if w {
            self.b(0x48);
        }
        self.b(0x99);
    }
    /// setcc on the low byte of r, then movzx r32 from it: r = condition ? 1 : 0.
    pub fn setcc(&mut self, c: Cond, r: u8) {
        self.rex(false, 0, 0, r, true);
        self.b(0x0f);
        self.b(0x90 | c as u8);
        self.b(0xc0 | (r & 7));
        self.rex(false, r, 0, r, true);
        self.b(0x0f);
        self.b(0xb6);
        self.b(0xc0 | (r & 7) << 3 | (r & 7));
    }

    // ---- SSE2 (xmm registers 0-15) ----

    /// prefix 0F op xmm, [m] (the prefix comes before any REX).
    fn sse_mem(&mut self, prefix: u8, w: bool, op: u8, xmm: u8, m: Mem) {
        self.b(prefix);
        self.op_mem(w, &[0x0f, op], xmm, m);
    }
    /// A packed SSE/SSE2 instruction, register to register: [prefix] 0F op dst, src.
    pub fn sse_rr(&mut self, prefix: Option<u8>, op: u8, dst: u8, src: u8) {
        if let Some(p) = prefix {
            self.b(p);
        }
        self.op_rr(false, &[0x0f, op], dst, src);
    }
    /// The same with an 8-bit immediate (cmpps/cmppd, pshufd).
    pub fn sse_rr_imm(&mut self, prefix: Option<u8>, op: u8, dst: u8, src: u8, imm: u8) {
        self.sse_rr(prefix, op, dst, src);
        self.b(imm);
    }
    /// movups xmm, [m]: 16 bytes, any alignment.
    pub fn movups_load(&mut self, xmm: u8, m: Mem) {
        self.op_mem(false, &[0x0f, 0x10], xmm, m);
    }
    /// movups [m], xmm
    pub fn movups_store(&mut self, m: Mem, xmm: u8) {
        self.op_mem(false, &[0x0f, 0x11], xmm, m);
    }
    /// movq xmm, [m]
    pub fn movq_load(&mut self, xmm: u8, m: Mem) {
        self.sse_mem(0xf3, false, 0x7e, xmm, m);
    }
    /// movd xmm, [m]
    pub fn movd_load(&mut self, xmm: u8, m: Mem) {
        self.sse_mem(0x66, false, 0x6e, xmm, m);
    }
    /// movq r64, xmm (66 REX.W 0F 7E /r, with rm the general register)
    pub fn movq_to_gpr(&mut self, r: u8, xmm: u8) {
        self.b(0x66);
        self.op_rr(true, &[0x0f, 0x7e], xmm, r);
    }
    /// movq xmm, r64 (66 REX.W 0F 6E /r)
    pub fn movq_from_gpr(&mut self, xmm: u8, r: u8) {
        self.b(0x66);
        self.op_rr(true, &[0x0f, 0x6e], xmm, r);
    }
    /// movd r32, xmm
    pub fn movd_to_gpr(&mut self, r: u8, xmm: u8) {
        self.b(0x66);
        self.op_rr(false, &[0x0f, 0x7e], xmm, r);
    }
    /// addsd/subsd/mulsd/divsd (double) or the ss forms: xmm op= [m].
    /// op: 0x58 add, 0x5c sub, 0x59 mul, 0x5e div, 0x51 sqrt.
    pub fn sse_arith(&mut self, double: bool, op: u8, xmm: u8, m: Mem) {
        self.sse_mem(if double { 0xf2 } else { 0xf3 }, false, op, xmm, m);
    }
    /// ucomisd/ucomiss xmm, [m]
    pub fn ucomis(&mut self, double: bool, xmm: u8, m: Mem) {
        if double {
            self.b(0x66);
        }
        self.op_mem(false, &[0x0f, 0x2e], xmm, m);
    }
    /// cvtsi2sd/cvtsi2ss xmm, r32/r64 (signed)
    pub fn cvtsi2(&mut self, double: bool, w: bool, xmm: u8, r: u8) {
        self.b(if double { 0xf2 } else { 0xf3 });
        self.op_rr(w, &[0x0f, 0x2a], xmm, r);
    }
    /// and r8, r8 style combine of two setcc results: and eax, ecx
    pub fn and32(&mut self, dst: u8, src: u8) {
        self.alu_rr(false, 4, dst, src);
    }
    pub fn or32(&mut self, dst: u8, src: u8) {
        self.alu_rr(false, 1, dst, src);
    }

    // ---- control ----

    pub fn jmp(&mut self, l: Label) {
        self.b(0xe9);
        self.fixups.push((self.code.len(), l));
        self.d32(0);
    }
    pub fn jcc(&mut self, c: Cond, l: Label) {
        self.b(0x0f);
        self.b(0x80 | c as u8);
        self.fixups.push((self.code.len(), l));
        self.d32(0);
    }
    pub fn call_label(&mut self, l: Label) {
        self.b(0xe8);
        self.fixups.push((self.code.len(), l));
        self.d32(0);
    }
    /// jmp r
    pub fn jmp_r(&mut self, r: u8) {
        self.op_rr(false, &[0xff], 4, r);
    }
    /// call r
    pub fn call_r(&mut self, r: u8) {
        self.op_rr(false, &[0xff], 2, r);
    }
    pub fn ret(&mut self) {
        self.b(0xc3);
    }
    pub fn push(&mut self, r: u8) {
        self.rex(false, 0, 0, r, false);
        self.b(0x50 + (r & 7));
    }
    pub fn pop(&mut self, r: u8) {
        self.rex(false, 0, 0, r, false);
        self.b(0x58 + (r & 7));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enc(f: impl FnOnce(&mut Asm)) -> Vec<u8> {
        let mut a = Asm::new();
        f(&mut a);
        a.finish()
    }

    /// Byte patterns checked against the Intel manual (and objdump).
    #[test]
    fn encodings() {
        assert_eq!(
            enc(|a| a.load64(RAX, mem(RBX, 8))),
            [0x48, 0x8b, 0x43, 0x08]
        );
        assert_eq!(
            enc(|a| a.load64(RAX, mem(R15, 0x100))),
            [0x49, 0x8b, 0x87, 0x00, 0x01, 0x00, 0x00]
        );
        assert_eq!(enc(|a| a.store64(mem(RBX, 0), RCX)), [0x48, 0x89, 0x0b]);
        assert_eq!(
            enc(|a| a.load32(RAX, mem_idx(R14, RAX, 4))),
            [0x41, 0x8b, 0x44, 0x06, 0x04]
        );
        assert_eq!(
            enc(|a| a.load64(RAX, mem(R13, 0))),
            [0x49, 0x8b, 0x45, 0x00]
        );
        assert_eq!(
            enc(|a| a.load64(RCX, mem(RSP, 8))),
            [0x48, 0x8b, 0x4c, 0x24, 0x08]
        );
        assert_eq!(enc(|a| a.alu_rr(true, 0, RAX, RCX)), [0x48, 0x01, 0xc8]); // add rax, rcx
        assert_eq!(enc(|a| a.alu_rr(false, 5, RAX, RCX)), [0x29, 0xc8]); // sub eax, ecx
        assert_eq!(
            enc(|a| a.alu_ri(true, 7, RAX, 1024)),
            [0x48, 0x81, 0xf8, 0x00, 0x04, 0x00, 0x00]
        );
        assert_eq!(enc(|a| a.imul_rr(true, RAX, RCX)), [0x48, 0x0f, 0xaf, 0xc1]);
        assert_eq!(enc(|a| a.group3(false, 7, RCX)), [0xf7, 0xf9]); // idiv ecx
        assert_eq!(enc(|a| a.shift_cl(true, 7, RAX)), [0x48, 0xd3, 0xf8]); // sar rax, cl
        assert_eq!(enc(|a| a.mov_imm(RAX, 5)), [0xb8, 5, 0, 0, 0]);
        assert_eq!(
            enc(|a| a.mov_imm(RCX, u64::MAX)),
            [0x48, 0xb9, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]
        );
        assert_eq!(enc(|a| a.movsxd(RAX, RAX)), [0x48, 0x63, 0xc0]);
        assert_eq!(enc(|a| a.call_r(RAX)), [0xff, 0xd0]);
        assert_eq!(enc(|a| a.push(R15)), [0x41, 0x57]);
        assert_eq!(enc(|a| a.pop(RBX)), [0x5b]);
        assert_eq!(enc(|a| a.lea(RBX, mem(RBX, -16))), [0x48, 0x8d, 0x5b, 0xf0]);
        assert_eq!(
            enc(|a| a.store8(mem_idx(R14, RAX, 0), RCX)),
            [0x41, 0x88, 0x0c, 0x06]
        );
        assert_eq!(
            enc(|a| a.store16(mem_idx(R14, RAX, 2), RCX)),
            [0x66, 0x41, 0x89, 0x4c, 0x06, 0x02]
        );
        assert_eq!(
            enc(|a| a.load8s(true, RAX, mem_idx(R14, RAX, 0))),
            [0x49, 0x0f, 0xbe, 0x04, 0x06]
        );
        assert_eq!(
            enc(|a| a.setcc(Cond::L, RAX)),
            [0x40, 0x0f, 0x9c, 0xc0, 0x40, 0x0f, 0xb6, 0xc0]
        );
        assert_eq!(
            enc(|a| a.movq_load(0, mem(RBX, 8))),
            [0xf3, 0x0f, 0x7e, 0x43, 0x08]
        );
        assert_eq!(
            enc(|a| a.movd_load(1, mem(RBX, 16))),
            [0x66, 0x0f, 0x6e, 0x4b, 0x10]
        );
        assert_eq!(
            enc(|a| a.sse_arith(true, 0x58, 0, mem(RBX, 8))),
            [0xf2, 0x0f, 0x58, 0x43, 0x08]
        ); // addsd
        assert_eq!(
            enc(|a| a.sse_arith(false, 0x59, 0, mem(RBX, 8))),
            [0xf3, 0x0f, 0x59, 0x43, 0x08]
        ); // mulss
        assert_eq!(
            enc(|a| a.ucomis(true, 0, mem(RBX, 8))),
            [0x66, 0x0f, 0x2e, 0x43, 0x08]
        );
        assert_eq!(
            enc(|a| a.movq_to_gpr(RAX, 0)),
            [0x66, 0x48, 0x0f, 0x7e, 0xc0]
        );
        assert_eq!(enc(|a| a.movd_to_gpr(RAX, 0)), [0x66, 0x0f, 0x7e, 0xc0]);
        assert_eq!(
            enc(|a| a.cvtsi2(true, true, 0, RAX)),
            [0xf2, 0x48, 0x0f, 0x2a, 0xc0]
        );
        // jumps resolve backward and forward
        let code = enc(|a| {
            let l = a.label();
            a.bind(l);
            a.jmp(l);
        });
        assert_eq!(code, [0xe9, 0xfb, 0xff, 0xff, 0xff]);
    }
}

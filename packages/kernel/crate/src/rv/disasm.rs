//! RV32IMA + Zicsr instructions as text, with ABI register names.

pub const REG: [&str; 32] = [
    "zero", "ra", "sp", "gp", "tp", "t0", "t1", "t2", "s0", "s1", "a0", "a1", "a2", "a3", "a4",
    "a5", "a6", "a7", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9", "s10", "s11", "t3", "t4",
    "t5", "t6",
];

pub fn csr_name(c: u32) -> String {
    let n = match c {
        0x300 => "mstatus",
        0x301 => "misa",
        0x302 => "medeleg",
        0x303 => "mideleg",
        0x304 => "mie",
        0x305 => "mtvec",
        0x306 => "mcounteren",
        0x340 => "mscratch",
        0x341 => "mepc",
        0x342 => "mcause",
        0x343 => "mtval",
        0x344 => "mip",
        0x100 => "sstatus",
        0x104 => "sie",
        0x105 => "stvec",
        0x106 => "scounteren",
        0x140 => "sscratch",
        0x141 => "sepc",
        0x142 => "scause",
        0x143 => "stval",
        0x144 => "sip",
        0x180 => "satp",
        0xC00 => "cycle",
        0xC01 => "time",
        0xC02 => "instret",
        0xF14 => "mhartid",
        _ => return format!("0x{c:03x}"),
    };
    n.to_string()
}

/// Decodes one instruction at `pc`.
pub fn disasm(i: u32, pc: u32) -> String {
    let op = i & 0x7F;
    let rd = REG[((i >> 7) & 31) as usize];
    let rs1 = REG[((i >> 15) & 31) as usize];
    let rs2 = REG[((i >> 20) & 31) as usize];
    let f3 = (i >> 12) & 7;
    let f7 = i >> 25;
    let imm_i = (i as i32) >> 20;
    let imm_s = (((i as i32) >> 25) << 5) | ((i >> 7) & 31) as i32;
    let imm_b = ((((i as i32) >> 31) << 12) as u32
        | ((i & 0x80) << 4)
        | ((i >> 20) & 0x7E0)
        | ((i >> 7) & 0x1E)) as i32;
    let imm_j = ((((i as i32) >> 31) << 20) as u32
        | (i & 0xFF000)
        | ((i >> 9) & 0x800)
        | ((i >> 20) & 0x7FE)) as i32;
    let unknown = || format!(".word 0x{i:08x}");
    match op {
        0x37 => format!("lui {rd}, 0x{:x}", i >> 12),
        0x17 => format!("auipc {rd}, 0x{:x}", i >> 12),
        0x6F if (i >> 7) & 31 == 0 => format!("j 0x{:08x}", pc.wrapping_add(imm_j as u32)),
        0x6F => format!("jal {rd}, 0x{:08x}", pc.wrapping_add(imm_j as u32)),
        0x67 if i == 0x0000_8067 => "ret".into(),
        0x67 => format!("jalr {rd}, {imm_i}({rs1})"),
        0x63 => {
            let n = ["beq", "bne", "", "", "blt", "bge", "bltu", "bgeu"][f3 as usize];
            if n.is_empty() {
                return unknown();
            }
            format!("{n} {rs1}, {rs2}, 0x{:08x}", pc.wrapping_add(imm_b as u32))
        }
        0x03 => {
            let n = ["lb", "lh", "lw", "", "lbu", "lhu", "", ""][f3 as usize];
            if n.is_empty() {
                return unknown();
            }
            format!("{n} {rd}, {imm_i}({rs1})")
        }
        0x23 => {
            let n = ["sb", "sh", "sw", "", "", "", "", ""][f3 as usize];
            if n.is_empty() {
                return unknown();
            }
            format!("{n} {rs2}, {imm_s}({rs1})")
        }
        0x13 => {
            if i == 0x13 {
                return "nop".into();
            }
            match f3 {
                0 if (i >> 15) & 31 == 0 => format!("li {rd}, {imm_i}"),
                0 if imm_i == 0 => format!("mv {rd}, {rs1}"),
                1 => format!("slli {rd}, {rs1}, {}", imm_i & 31),
                5 if f7 == 0x20 => format!("srai {rd}, {rs1}, {}", imm_i & 31),
                5 => format!("srli {rd}, {rs1}, {}", imm_i & 31),
                _ => format!(
                    "{} {rd}, {rs1}, {imm_i}",
                    ["addi", "", "slti", "sltiu", "xori", "", "ori", "andi"][f3 as usize]
                ),
            }
        }
        0x33 if f7 == 1 => format!(
            "{} {rd}, {rs1}, {rs2}",
            ["mul", "mulh", "mulhsu", "mulhu", "div", "divu", "rem", "remu"][f3 as usize]
        ),
        0x33 => {
            let n = match (f3, f7) {
                (0, 0x20) => "sub",
                (5, 0x20) => "sra",
                (_, 0) => ["add", "sll", "slt", "sltu", "xor", "srl", "or", "and"][f3 as usize],
                _ => return unknown(),
            };
            format!("{n} {rd}, {rs1}, {rs2}")
        }
        0x0F => if f3 == 1 { "fence.i" } else { "fence" }.into(),
        0x2F if f3 == 2 => {
            let n = match i >> 27 {
                2 => return format!("lr.w {rd}, ({rs1})"),
                3 => "sc.w",
                0 => "amoadd.w",
                1 => "amoswap.w",
                4 => "amoxor.w",
                8 => "amoor.w",
                12 => "amoand.w",
                16 => "amomin.w",
                20 => "amomax.w",
                24 => "amominu.w",
                28 => "amomaxu.w",
                _ => return unknown(),
            };
            format!("{n} {rd}, {rs2}, ({rs1})")
        }
        0x73 => match (f3, i) {
            (0, 0x73) => "ecall".into(),
            (0, 0x0010_0073) => "ebreak".into(),
            (0, 0x3020_0073) => "mret".into(),
            (0, 0x1020_0073) => "sret".into(),
            (0, 0x1050_0073) => "wfi".into(),
            (0, _) if f7 == 9 => format!("sfence.vma {rs1}, {rs2}"),
            (1..=3, _) | (5..=7, _) => {
                let n = [
                    "", "csrrw", "csrrs", "csrrc", "", "csrrwi", "csrrsi", "csrrci",
                ][f3 as usize];
                let src = if f3 >= 5 {
                    ((i >> 15) & 31).to_string()
                } else {
                    rs1.to_string()
                };
                let csr = csr_name(i >> 20);
                if (i >> 7) & 31 == 0 && f3 == 1 {
                    format!("csrw {csr}, {src}")
                } else if (i >> 15) & 31 == 0 && f3 == 2 {
                    format!("csrr {rd}, {csr}")
                } else {
                    format!("{n} {rd}, {csr}, {src}")
                }
            }
            _ => unknown(),
        },
        _ => unknown(),
    }
}

#[cfg(test)]
mod tests {
    use super::disasm;

    #[test]
    fn common_forms() {
        assert_eq!(disasm(0xFFB00093, 0), "li ra, -5");
        assert_eq!(disasm(0x022081B3, 0), "mul gp, ra, sp");
        assert_eq!(disasm(0x00008067, 0), "ret");
        assert_eq!(disasm(0x30200073, 0), "mret");
        assert_eq!(disasm(0x34202573, 0), "csrr a0, mcause");
    }
}

//! A RISC-V machine: one RV32IMA hart (with Zicsr and Zifencei) in machine,
//! supervisor and user modes, Sv32 paging, and the devices of a small board:
//! RAM at 0x8000_0000, a CLINT (timer and software interrupts) at 0x0200_0000,
//! a UART at 0x1000_0000 and a power switch at 0x0010_0000 (write 0x5555 to
//! power off; 0x3333 | code << 16 to power off with a failure code), as on
//! QEMU's `virt` board, and a disk controller at 0x1000_1000.
//!
//! Two simplifications against real hardware, both for the sake of a kernel
//! that is short enough to read: the UART's receive interrupt arrives directly
//! as the supervisor external interrupt (SEIP), with no interrupt controller in
//! between, and the disk moves a whole 4 KiB block to or from RAM the moment it
//! is asked (real disks take time and interrupt when done).
//!
//! The disk's registers: BLOCK (+0x0), ADDR (+0x4, a physical address), CMD
//! (+0x8: write 1 to read BLOCK into RAM at ADDR, 2 to write it out), STATUS
//! (+0xC: 0 done, 1 no such block or address) and BLOCKS (+0x10, the disk's size).
//!
//! Every step is one instruction (or one trap). Traps, page walks and memory
//! accesses are recorded for the page, which shows them as they happen.

pub mod disasm;
pub mod paged;
pub mod session;

pub const RAM_BASE: u32 = 0x8000_0000;
pub const CLINT_BASE: u32 = 0x0200_0000;
pub const UART_BASE: u32 = 0x1000_0000;
pub const POWER_BASE: u32 = 0x0010_0000;
pub const DISK_BASE: u32 = 0x1000_1000;
pub const BLOCK: usize = 4096;

/// misa: RV32 with A, I, M, S and U.
pub const MISA: u32 = (1 << 30) | (1 << 0) | (1 << 8) | (1 << 12) | (1 << 18) | (1 << 20);

pub const PRV_U: u8 = 0;
pub const PRV_S: u8 = 1;
pub const PRV_M: u8 = 3;

// Exception causes.
pub const INSN_MISALIGNED: u32 = 0;
pub const INSN_ACCESS: u32 = 1;
pub const ILLEGAL: u32 = 2;
pub const BREAKPOINT: u32 = 3;
pub const LOAD_MISALIGNED: u32 = 4;
pub const LOAD_ACCESS: u32 = 5;
pub const STORE_MISALIGNED: u32 = 6;
pub const STORE_ACCESS: u32 = 7;
pub const ECALL_U: u32 = 8;
pub const INSN_PAGE: u32 = 12;
pub const LOAD_PAGE: u32 = 13;
pub const STORE_PAGE: u32 = 15;
pub const INTERRUPT: u32 = 1 << 31;

// mip/mie bits.
pub const SSIP: u32 = 1 << 1;
pub const MSIP: u32 = 1 << 3;
pub const STIP: u32 = 1 << 5;
pub const MTIP: u32 = 1 << 7;
pub const SEIP: u32 = 1 << 9;
pub const MEIP: u32 = 1 << 11;

// mstatus bits.
const SIE: u32 = 1 << 1;
const MIE: u32 = 1 << 3;
const SPIE: u32 = 1 << 5;
const MPIE: u32 = 1 << 7;
const SPP: u32 = 1 << 8;
const MPP: u32 = 3 << 11;
const MPRV: u32 = 1 << 17;
const SUM: u32 = 1 << 18;
const MXR: u32 = 1 << 19;
const TVM: u32 = 1 << 20;
const TW: u32 = 1 << 21;
const TSR: u32 = 1 << 22;
const SSTATUS_MASK: u32 = SIE | SPIE | SPP | (3 << 13) | (3 << 15) | SUM | MXR | (1 << 31);
const MSTATUS_WRITABLE: u32 =
    SIE | MIE | SPIE | MPIE | SPP | MPP | (3 << 13) | MPRV | SUM | MXR | TVM | TW | TSR;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Access {
    Fetch,
    Load,
    Store,
}

/// A trap that happened, for the page.
#[derive(Clone, Debug, PartialEq)]
pub struct TrapInfo {
    pub cause: u32,
    pub tval: u32,
    pub pc: u32,
    pub from: u8,
    pub to: u8,
    /// The machine's tick when it happened.
    pub tick: u64,
}

/// The last page-table walk, for the page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Walk {
    pub vaddr: u32,
    /// (level, address of the PTE, the PTE).
    pub ptes: Vec<(u8, u32, u32)>,
    pub paddr: Option<u32>,
}

#[derive(Clone)]
pub struct Machine {
    pub x: [u32; 32],
    pub pc: u32,
    pub prv: u8,
    // CSRs.
    pub mstatus: u32,
    pub medeleg: u32,
    pub mideleg: u32,
    pub mie: u32,
    /// Software-set pending bits (SSIP, STIP, SEIP); MTIP and MSIP come from the CLINT.
    mip_sw: u32,
    pub mtvec: u32,
    pub mscratch: u32,
    pub mepc: u32,
    pub mcause: u32,
    pub mtval: u32,
    pub mcounteren: u32,
    pub stvec: u32,
    pub sscratch: u32,
    pub sepc: u32,
    pub scause: u32,
    pub stval: u32,
    pub scounteren: u32,
    pub satp: u32,
    pub ram: paged::Paged,
    /// The disk: 4 KiB blocks, read and written whole by the disk controller.
    pub disk: paged::Paged,
    disk_block: u32,
    disk_addr: u32,
    disk_status: u32,
    /// The UART's interrupt enable register: bit 0 asks for an interrupt when a byte arrives.
    pub uart_ier: u8,
    pub mtime: u64,
    pub mtimecmp: u64,
    msip: bool,
    reservation: Option<u32>,
    /// Set when an instruction writes minstret, so it does not count itself.
    instret_written: bool,
    pub wfi: bool,
    /// Instructions retired (minstret).
    pub steps: u64,
    /// Calls to `step`: instructions, traps taken and cycles waiting for an interrupt.
    pub ticks: u64,
    /// Everything written to the UART.
    pub uart_out: Vec<u8>,
    /// Bytes waiting to be read from the UART.
    pub uart_in: std::collections::VecDeque<u8>,
    /// riscv-tests' host interface (HTIF): the `tohost` and `fromhost` words,
    /// and the exit value a program wrote (1 is a pass; (n << 1) | 1 a failure).
    pub tohost_addr: Option<u32>,
    pub fromhost_addr: Option<u32>,
    pub tohost: u32,
    /// Set when the program switched the machine off: 0, or its failure code.
    pub powered_off: Option<u32>,
    htif_due: Option<u64>,
    pub last_trap: Option<TrapInfo>,
    pub last_walk: Option<Walk>,
    pub last_access: Option<(u32, u32, bool)>,
}

impl Machine {
    pub fn new(ram_size: usize) -> Machine {
        Machine {
            x: [0; 32],
            pc: RAM_BASE,
            prv: PRV_M,
            mstatus: 0,
            medeleg: 0,
            mideleg: 0,
            mie: 0,
            mip_sw: 0,
            mtvec: 0,
            mscratch: 0,
            mepc: 0,
            mcause: 0,
            mtval: 0,
            mcounteren: 0,
            stvec: 0,
            sscratch: 0,
            sepc: 0,
            scause: 0,
            stval: 0,
            scounteren: 0,
            satp: 0,
            ram: paged::Paged::new(ram_size),
            disk: paged::Paged::default(),
            disk_block: 0,
            disk_addr: 0,
            disk_status: 0,
            uart_ier: 0,
            mtime: 0,
            mtimecmp: u64::MAX,
            msip: false,
            reservation: None,
            instret_written: false,
            wfi: false,
            steps: 0,
            ticks: 0,
            uart_out: Vec::new(),
            uart_in: Default::default(),
            tohost_addr: None,
            fromhost_addr: None,
            tohost: 0,
            powered_off: None,
            htif_due: None,
            last_trap: None,
            last_walk: None,
            last_access: None,
        }
    }

    /// Loads an ELF program into RAM and points the PC at its entry.
    pub fn load_elf(&mut self, e: &crate::elf::Elf) -> Result<(), String> {
        for s in &e.segments {
            // In u64: in the browser usize is 32 bits, and a segment claiming
            // 4 GiB of zeros wrapped round to a small end and crashed the loader.
            let off = s.addr.wrapping_sub(RAM_BASE) as u64;
            let size = s.data.len() as u64 + s.zero as u64;
            if s.addr < RAM_BASE || off + size > self.ram.len() as u64 {
                return Err(format!(
                    "a segment at 0x{:08X} ({} bytes) does not fit in RAM",
                    s.addr, size
                ));
            }
            let (off, end) = (off as usize, (off + size) as usize);
            self.ram.bytes[off..off + s.data.len()].copy_from_slice(&s.data);
            self.ram.bytes[off + s.data.len()..end].fill(0);
            self.ram.mark(off, end - off);
        }
        self.pc = e.entry;
        self.tohost_addr = e.symbol("tohost");
        self.fromhost_addr = e.symbol("fromhost");
        Ok(())
    }

    pub fn mip(&self) -> u32 {
        let mut v = self.mip_sw;
        if self.mtime >= self.mtimecmp {
            v |= MTIP;
        }
        if self.msip {
            v |= MSIP;
        }
        if self.uart_ier & 1 != 0 && !self.uart_in.is_empty() {
            v |= SEIP;
        }
        v
    }

    /// Gives the machine a disk with these contents (padded to whole blocks).
    pub fn set_disk(&mut self, mut data: Vec<u8>) {
        data.resize(data.len().div_ceil(BLOCK) * BLOCK, 0);
        self.disk = paged::Paged::new(data.len());
        self.disk.bytes = data;
    }

    /// Runs a disk command: copies one block between the disk and RAM.
    fn disk_command(&mut self, cmd: u32) {
        let at = self.disk_block as usize * BLOCK;
        let ram = self.disk_addr.wrapping_sub(RAM_BASE) as usize;
        let ok = self.disk_addr >= RAM_BASE
            && at + BLOCK <= self.disk.len()
            && ram + BLOCK <= self.ram.len();
        self.disk_status = match (ok, cmd) {
            (true, 1) => {
                let block = &self.disk.bytes[at..at + BLOCK];
                self.ram.bytes[ram..ram + BLOCK].copy_from_slice(block);
                self.ram.mark(ram, BLOCK);
                0
            }
            (true, 2) => {
                let page = &self.ram.bytes[ram..ram + BLOCK];
                self.disk.bytes[at..at + BLOCK].copy_from_slice(page);
                self.disk.mark(at, BLOCK);
                0
            }
            _ => 1,
        };
    }

    // ------------------------------------------------------------ physical memory

    fn phys_read(&mut self, pa: u32, size: u32) -> Option<u32> {
        if pa >= RAM_BASE {
            let o = (pa - RAM_BASE) as usize;
            if o + size as usize > self.ram.len() {
                return None;
            }
            let mut v = 0u32;
            for i in 0..size as usize {
                v |= (self.ram.bytes[o + i] as u32) << (8 * i);
            }
            return Some(v);
        }
        if (CLINT_BASE..CLINT_BASE + 0x10000).contains(&pa) {
            let o = pa - CLINT_BASE;
            return Some(match o {
                0 => self.msip as u32,
                0x4000 => self.mtimecmp as u32,
                0x4004 => (self.mtimecmp >> 32) as u32,
                0xBFF8 => self.mtime as u32,
                0xBFFC => (self.mtime >> 32) as u32,
                _ => 0,
            });
        }
        if (UART_BASE..UART_BASE + 8).contains(&pa) {
            return Some(match pa - UART_BASE {
                0 => self.uart_in.pop_front().unwrap_or(0) as u32,
                1 => self.uart_ier as u32,
                5 => 0x60 | (!self.uart_in.is_empty()) as u32, // transmitter empty; data ready
                _ => 0,
            });
        }
        if (DISK_BASE..DISK_BASE + 0x14).contains(&pa) {
            return Some(match pa - DISK_BASE {
                0 => self.disk_block,
                4 => self.disk_addr,
                0xC => self.disk_status,
                0x10 => (self.disk.len() / BLOCK) as u32,
                _ => 0,
            });
        }
        None
    }

    fn phys_write(&mut self, pa: u32, size: u32, v: u32) -> bool {
        if pa >= RAM_BASE {
            let o = (pa - RAM_BASE) as usize;
            if o + size as usize > self.ram.len() {
                return false;
            }
            for i in 0..size as usize {
                self.ram.bytes[o + i] = (v >> (8 * i)) as u8;
            }
            self.ram.mark(o, size as usize);
            if let Some(t) = self.tohost_addr {
                // The 64-bit tohost word is written as two halves, in either order, so
                // the host looks at it a little later, as a real host polls it.
                if pa & !7 == t {
                    self.htif_due.get_or_insert(self.mtime + 16);
                }
            }
            // A store to a reserved address breaks the reservation.
            if self.reservation.is_some_and(|r| r & !3 == pa & !3) {
                self.reservation = None;
            }
            return true;
        }
        if (CLINT_BASE..CLINT_BASE + 0x10000).contains(&pa) {
            match pa - CLINT_BASE {
                0 => self.msip = v & 1 != 0,
                0x4000 => self.mtimecmp = (self.mtimecmp & !0xFFFF_FFFF) | v as u64,
                0x4004 => self.mtimecmp = (self.mtimecmp & 0xFFFF_FFFF) | ((v as u64) << 32),
                0xBFF8 => self.mtime = (self.mtime & !0xFFFF_FFFF) | v as u64,
                0xBFFC => self.mtime = (self.mtime & 0xFFFF_FFFF) | ((v as u64) << 32),
                _ => {}
            }
            return true;
        }
        if pa == POWER_BASE {
            match v & 0xFFFF {
                0x5555 => self.powered_off = Some(0),
                0x3333 => self.powered_off = Some((v >> 16).max(1)),
                _ => return false,
            }
            return true;
        }
        if (UART_BASE..UART_BASE + 8).contains(&pa) {
            match pa - UART_BASE {
                0 => self.uart_out.push(v as u8),
                1 => self.uart_ier = v as u8 & 0xF,
                _ => {}
            }
            return true;
        }
        if (DISK_BASE..DISK_BASE + 0x14).contains(&pa) {
            match pa - DISK_BASE {
                0 => self.disk_block = v,
                4 => self.disk_addr = v,
                8 => self.disk_command(v),
                _ => {}
            }
            return true;
        }
        false
    }

    fn ram_u64(&self, pa: u32) -> u64 {
        let o = pa.wrapping_sub(RAM_BASE) as usize;
        self.ram
            .bytes
            .get(o..o + 8)
            .map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()))
    }

    fn set_ram_u64(&mut self, pa: u32, v: u64) {
        let o = pa.wrapping_sub(RAM_BASE) as usize;
        if let Some(b) = self.ram.bytes.get_mut(o..o + 8) {
            b.copy_from_slice(&v.to_le_bytes());
            self.ram.mark(o, 8);
        }
    }

    /// The host side of riscv-tests' HTIF: an exit, a character, or a write system call.
    fn htif(&mut self) {
        let Some(t) = self.tohost_addr else { return };
        let v = self.ram_u64(t);
        if v == 0 {
            return;
        }
        let (dev, cmd, payload) = (v >> 56, (v >> 48) & 0xFF, v & 0xFFFF_FFFF_FFFF);
        if dev == 1 && cmd == 1 {
            self.uart_out.push(payload as u8);
        } else if dev == 0 && payload & 1 == 1 {
            self.tohost = payload as u32;
            return;
        } else if dev == 0 {
            // A pointer to a system call: (number, arguments...); only write(64) is served.
            let p = payload as u32;
            if self.ram_u64(p) == 64 {
                let (buf, len) = (self.ram_u64(p + 16) as u32, self.ram_u64(p + 24) as u32);
                for k in 0..len.min(4096) {
                    let o = buf.wrapping_add(k).wrapping_sub(RAM_BASE) as usize;
                    if let Some(&b) = self.ram.bytes.get(o) {
                        self.uart_out.push(b);
                    }
                }
            }
            if let Some(f) = self.fromhost_addr {
                self.set_ram_u64(f, 1);
            }
        }
        self.set_ram_u64(t, 0);
    }

    // ------------------------------------------------------------ virtual memory

    fn effective_prv(&self, a: Access) -> u8 {
        if a != Access::Fetch && self.mstatus & MPRV != 0 && self.prv == PRV_M {
            ((self.mstatus & MPP) >> 11) as u8
        } else {
            self.prv
        }
    }

    /// Walks the Sv32 page table for `va` as an access of kind `a` by privilege
    /// `prv`, without changing anything. Returns the physical address or the
    /// fault, the walk, and the leaf PTE's address and its value with the accessed
    /// (and, for a store, dirty) bits set, for `translate` to write back.
    pub fn walk(
        &self,
        va: u32,
        a: Access,
        prv: u8,
    ) -> (Result<u32, u32>, Walk, Option<(u32, u32)>) {
        let page_fault = match a {
            Access::Fetch => INSN_PAGE,
            Access::Load => LOAD_PAGE,
            Access::Store => STORE_PAGE,
        };
        let access_fault = match a {
            Access::Fetch => INSN_ACCESS,
            Access::Load => LOAD_ACCESS,
            Access::Store => STORE_ACCESS,
        };
        let mut walk = Walk {
            vaddr: va,
            ..Default::default()
        };
        if prv == PRV_M || self.satp >> 31 == 0 {
            walk.paddr = Some(va);
            return (Ok(va), walk, None);
        }
        let vpn = [(va >> 12) & 0x3FF, (va >> 22) & 0x3FF];
        let mut table = (self.satp & 0x3F_FFFF) << 12;
        let mut level = 1i32;
        loop {
            let pte_addr = table.wrapping_add(vpn[level as usize] * 4);
            let Some(pte) = self.ram_word(pte_addr) else {
                return (Err(access_fault), walk, None);
            };
            walk.ptes.push((level as u8, pte_addr, pte));
            let (v, r, w, x) = (pte & 1, pte & 2, pte & 4, pte & 8);
            if v == 0 || (r == 0 && w != 0) {
                return (Err(page_fault), walk, None);
            }
            if r == 0 && x == 0 {
                // A pointer to the next level.
                level -= 1;
                if level < 0 {
                    return (Err(page_fault), walk, None);
                }
                table = (pte >> 10) << 12;
                continue;
            }
            // A leaf: check the permissions.
            let u = pte & 16 != 0;
            let ok = match a {
                Access::Fetch => x != 0,
                Access::Load => r != 0 || (x != 0 && self.mstatus & MXR != 0),
                Access::Store => w != 0,
            } && match prv {
                PRV_U => u,
                _ => !u || (a != Access::Fetch && self.mstatus & SUM != 0),
            };
            let ppn = pte >> 10;
            // A superpage must be aligned to 4 MiB.
            if !ok || (level == 1 && ppn & 0x3FF != 0) {
                return (Err(page_fault), walk, None);
            }
            let pa = if level == 1 {
                ((ppn >> 10) << 22) | (va & 0x3F_FFFF)
            } else {
                (ppn << 12) | (va & 0xFFF)
            };
            walk.paddr = Some(pa);
            let want = pte | 0x40 | if a == Access::Store { 0x80 } else { 0 };
            return (Ok(pa), walk, Some((pte_addr, want)));
        }
    }

    /// Translates a virtual address for the hart, setting the accessed and
    /// dirty bits as hardware may (Svadu), and records the walk for the page.
    pub fn translate(&mut self, va: u32, a: Access) -> Result<u32, u32> {
        let prv = self.effective_prv(a);
        if prv == PRV_M || self.satp >> 31 == 0 {
            return Ok(va);
        }
        let (r, walk, update) = self.walk(va, a, prv);
        if let Some((addr, want)) = update {
            if self.ram_word(addr) != Some(want) {
                self.phys_write(addr, 4, want);
            }
        }
        self.last_walk = Some(walk);
        r
    }

    fn ram_word(&self, pa: u32) -> Option<u32> {
        let o = pa.checked_sub(RAM_BASE)? as usize;
        self.ram
            .bytes
            .get(o..o + 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    }

    fn load(&mut self, va: u32, size: u32) -> Result<u32, (u32, u32)> {
        if !va.is_multiple_of(size) {
            // Misaligned: allowed, done a byte at a time (each byte may be on another page).
            let mut v = 0;
            for k in 0..size {
                v |= self.load(va.wrapping_add(k), 1)? << (8 * k);
            }
            return Ok(v);
        }
        let pa = self.translate(va, Access::Load).map_err(|c| (c, va))?;
        let v = self.phys_read(pa, size).ok_or((LOAD_ACCESS, va))?;
        self.last_access = Some((pa, v, false));
        Ok(v)
    }

    fn store(&mut self, va: u32, size: u32, v: u32) -> Result<(), (u32, u32)> {
        if !va.is_multiple_of(size) {
            // Check every byte can be written before writing any.
            for k in 0..size {
                let a = va.wrapping_add(k);
                self.translate(a, Access::Store).map_err(|c| (c, a))?;
            }
            for k in 0..size {
                self.store(va.wrapping_add(k), 1, (v >> (8 * k)) & 0xFF)?;
            }
            return Ok(());
        }
        let pa = self.translate(va, Access::Store).map_err(|c| (c, va))?;
        if !self.phys_write(pa, size, v) {
            return Err((STORE_ACCESS, va));
        }
        self.last_access = Some((pa, v, true));
        Ok(())
    }

    /// Reads a byte of RAM as the hart would see it now (through its page
    /// table, as a load or a fetch), changing nothing. For the page.
    pub fn peek(&self, va: u32, a: Access) -> Option<u8> {
        let prv = self.effective_prv(a);
        let pa = self.walk(va, a, prv).0.ok()?;
        self.ram
            .bytes
            .get(pa.checked_sub(RAM_BASE)? as usize)
            .copied()
    }

    /// An instruction word as the hart would fetch it now, changing nothing.
    pub fn peek_insn(&self, va: u32) -> Option<u32> {
        let pa = self.walk(va, Access::Fetch, self.prv).0.ok()?;
        self.ram_word(pa)
    }

    // ------------------------------------------------------------ traps

    fn trap(&mut self, cause: u32, tval: u32) {
        let interrupt = cause & INTERRUPT != 0;
        let code = cause & !INTERRUPT;
        let deleg = if interrupt {
            self.mideleg
        } else {
            self.medeleg
        };
        let from = self.prv;
        if self.prv <= PRV_S && deleg & (1 << code) != 0 {
            self.sepc = self.pc;
            self.scause = cause;
            self.stval = tval;
            let sie = self.mstatus & SIE != 0;
            self.mstatus = (self.mstatus & !(SPIE | SIE | SPP))
                | if sie { SPIE } else { 0 }
                | if self.prv == PRV_S { SPP } else { 0 };
            self.prv = PRV_S;
            self.pc = (self.stvec & !3)
                + if interrupt && self.stvec & 1 == 1 {
                    4 * code
                } else {
                    0
                };
        } else {
            self.mepc = self.pc;
            self.mcause = cause;
            self.mtval = tval;
            let mie = self.mstatus & MIE != 0;
            self.mstatus = (self.mstatus & !(MPIE | MIE | MPP))
                | if mie { MPIE } else { 0 }
                | ((self.prv as u32) << 11);
            self.prv = PRV_M;
            self.pc = (self.mtvec & !3)
                + if interrupt && self.mtvec & 1 == 1 {
                    4 * code
                } else {
                    0
                };
        }
        self.last_trap = Some(TrapInfo {
            cause,
            tval,
            pc: if self.prv == PRV_S {
                self.sepc
            } else {
                self.mepc
            },
            from,
            to: self.prv,
            tick: self.ticks,
        });
    }

    /// The interrupt to take now, if any.
    fn pending_interrupt(&self) -> Option<u32> {
        let pending = self.mip() & self.mie;
        if pending == 0 {
            return None;
        }
        let m_enabled = self.prv < PRV_M || self.mstatus & MIE != 0;
        let s_enabled = self.prv < PRV_S || (self.prv == PRV_S && self.mstatus & SIE != 0);
        let m = pending & !self.mideleg;
        let s = pending & self.mideleg;
        let pick = |bits: u32| {
            [11u32, 3, 7, 9, 1, 5]
                .into_iter()
                .find(|&b| bits & (1 << b) != 0)
        };
        if m_enabled {
            if let Some(b) = pick(m) {
                return Some(b);
            }
        }
        if s_enabled {
            if let Some(b) = pick(s) {
                return Some(b);
            }
        }
        None
    }

    // ------------------------------------------------------------ CSRs

    fn csr_read(&self, csr: u32) -> Option<u32> {
        let counter_ok = |bit: u32| {
            self.prv == PRV_M
                || (self.mcounteren & bit != 0 && (self.prv == PRV_S || self.scounteren & bit != 0))
        };
        Some(match csr {
            0x300 => self.mstatus,
            0x310 => 0, // mstatush
            0x301 => MISA,
            0x302 => self.medeleg,
            0x303 => self.mideleg,
            0x304 => self.mie,
            0x305 => self.mtvec,
            0x306 => self.mcounteren,
            0x340 => self.mscratch,
            0x341 => self.mepc,
            0x342 => self.mcause,
            0x343 => self.mtval,
            0x344 => self.mip(),
            0x30A | 0x31A | 0x10A => 0, // menvcfg(h), senvcfg
            0x320 => 0,                 // mcountinhibit
            0x7A0..=0x7A5 => 0,         // debug triggers: none (tdata1 reads type 0)
            0x3A0..=0x3EF => 0,         // PMP: everything allowed
            0xF11..=0xF15 => 0,         // vendor, arch, impl, hart id, config pointer
            0x100 => self.mstatus & SSTATUS_MASK,
            0x104 => self.mie & self.mideleg,
            0x105 => self.stvec,
            0x106 => self.scounteren,
            0x140 => self.sscratch,
            0x141 => self.sepc,
            0x142 => self.scause,
            0x143 => self.stval,
            0x144 => self.mip() & self.mideleg,
            0x180 => {
                if self.prv == PRV_S && self.mstatus & TVM != 0 {
                    return None;
                }
                self.satp
            }
            0xB00 | 0xB02 => self.steps as u32,
            0xB80 | 0xB82 => (self.steps >> 32) as u32,
            0xB03..=0xB1F | 0xB83..=0xB9F | 0x323..=0x33F => 0,
            0xC00 | 0xC02 if counter_ok(if csr == 0xC00 { 1 } else { 4 }) => self.steps as u32,
            0xC80 | 0xC82 if counter_ok(if csr == 0xC80 { 1 } else { 4 }) => {
                (self.steps >> 32) as u32
            }
            0xC01 if counter_ok(2) => self.mtime as u32,
            0xC81 if counter_ok(2) => (self.mtime >> 32) as u32,
            _ => return None,
        })
    }

    fn csr_write(&mut self, csr: u32, v: u32) -> bool {
        match csr {
            0x300 => self.mstatus = v & MSTATUS_WRITABLE,
            0x310 => {}
            0x301 => {} // misa: fixed
            0x302 => self.medeleg = v & 0xB3FF,
            0x303 => self.mideleg = v & (SSIP | STIP | SEIP),
            0x304 => self.mie = v & (SSIP | MSIP | STIP | MTIP | SEIP | MEIP),
            0x305 => self.mtvec = v & !2,
            0x306 => self.mcounteren = v & 7,
            0x340 => self.mscratch = v,
            0x341 => self.mepc = v & !3,
            0x342 => self.mcause = v,
            0x343 => self.mtval = v,
            0x344 => {
                self.mip_sw = (self.mip_sw & !(SSIP | STIP | SEIP)) | (v & (SSIP | STIP | SEIP))
            }
            0x30A | 0x31A | 0x10A | 0x320 | 0x7A0..=0x7A5 => {}
            0x3A0..=0x3EF => {}
            0x100 => {
                self.mstatus =
                    (self.mstatus & !SSTATUS_MASK) | (v & SSTATUS_MASK & MSTATUS_WRITABLE)
            }
            0x104 => self.mie = (self.mie & !self.mideleg) | (v & self.mideleg),
            0x105 => self.stvec = v & !2,
            0x106 => self.scounteren = v & 7,
            0x140 => self.sscratch = v,
            0x141 => self.sepc = v & !3,
            0x142 => self.scause = v,
            0x143 => self.stval = v,
            0x144 => {
                self.mip_sw = (self.mip_sw & !(SSIP & self.mideleg)) | (v & SSIP & self.mideleg)
            }
            0x180 => {
                if self.prv == PRV_S && self.mstatus & TVM != 0 {
                    return false;
                }
                // Sv32 or bare; the ASID is not used.
                self.satp = v & 0x803F_FFFF;
            }
            0xB00 | 0xB02 => {
                self.steps = (self.steps & !0xFFFF_FFFF) | v as u64;
                self.instret_written = true;
            }
            0xB80 | 0xB82 => {
                self.steps = (self.steps & 0xFFFF_FFFF) | ((v as u64) << 32);
                self.instret_written = true;
            }
            0xB03..=0xB1F | 0xB83..=0xB9F | 0x323..=0x33F => {}
            _ => return false,
        }
        true
    }

    // ------------------------------------------------------------ the hart

    fn reg(&self, i: u32) -> u32 {
        self.x[i as usize]
    }
    fn set(&mut self, i: u32, v: u32) {
        if i != 0 {
            self.x[i as usize] = v;
        }
    }

    /// Runs one instruction, or takes a pending interrupt.
    pub fn step(&mut self) {
        if self.powered_off.is_some() {
            return;
        }
        self.ticks += 1;
        self.mtime += 1;
        if self.htif_due.is_some_and(|d| self.mtime >= d) {
            self.htif_due = None;
            self.htif();
        }
        if let Some(code) = self.pending_interrupt() {
            self.wfi = false;
            self.trap(INTERRUPT | code, 0);
            return;
        }
        if self.wfi {
            // Waiting for an interrupt: skip ahead to the timer.
            if self.mip() & self.mie != 0 {
                self.wfi = false;
            } else if self.mtimecmp != u64::MAX && self.mtime < self.mtimecmp {
                self.mtime = self.mtimecmp;
            }
            return;
        }
        let pc = self.pc;
        let insn = match self.translate(pc, Access::Fetch) {
            Err(c) => return self.trap(c, pc),
            Ok(pa) => match self.phys_read(pa, 4) {
                Some(i) => i,
                None => return self.trap(INSN_ACCESS, pc),
            },
        };
        self.instret_written = false;
        match self.exec(insn) {
            Err((cause, tval)) => self.trap(cause, tval),
            Ok(()) if !self.instret_written => self.steps = self.steps.wrapping_add(1),
            Ok(()) => {}
        }
    }

    fn exec(&mut self, i: u32) -> Result<(), (u32, u32)> {
        let illegal = Err((ILLEGAL, i));
        let op = i & 0x7F;
        let rd = (i >> 7) & 31;
        let rs1 = (i >> 15) & 31;
        let rs2 = (i >> 20) & 31;
        let f3 = (i >> 12) & 7;
        let f7 = i >> 25;
        let imm_i = ((i as i32) >> 20) as u32;
        let imm_s = (((i as i32) >> 25) << 5) as u32 | ((i >> 7) & 31);
        let imm_b = ((((i as i32) >> 31) << 12) as u32)
            | ((i & 0x80) << 4)
            | ((i >> 20) & 0x7E0)
            | ((i >> 7) & 0x1E);
        let imm_j = ((((i as i32) >> 31) << 20) as u32)
            | (i & 0xFF000)
            | ((i >> 9) & 0x800)
            | ((i >> 20) & 0x7FE);
        let a = self.reg(rs1);
        let b = self.reg(rs2);
        let mut next = self.pc.wrapping_add(4);
        let jump = |t: u32| {
            if t & 3 != 0 {
                Err((INSN_MISALIGNED, t))
            } else {
                Ok(t)
            }
        };
        match op {
            0x37 => self.set(rd, i & 0xFFFF_F000),
            0x17 => self.set(rd, self.pc.wrapping_add(i & 0xFFFF_F000)),
            0x6F => {
                let t = jump(self.pc.wrapping_add(imm_j))?;
                self.set(rd, next);
                next = t;
            }
            0x67 if f3 == 0 => {
                let t = jump(a.wrapping_add(imm_i) & !1)?;
                self.set(rd, next);
                next = t;
            }
            0x63 => {
                let take = match f3 {
                    0 => a == b,
                    1 => a != b,
                    4 => (a as i32) < (b as i32),
                    5 => (a as i32) >= (b as i32),
                    6 => a < b,
                    7 => a >= b,
                    _ => return illegal,
                };
                if take {
                    next = jump(self.pc.wrapping_add(imm_b))?;
                }
            }
            0x03 => {
                let addr = a.wrapping_add(imm_i);
                let v = match f3 {
                    0 => self.load(addr, 1)? as i8 as i32 as u32,
                    1 => self.load(addr, 2)? as i16 as i32 as u32,
                    2 => self.load(addr, 4)?,
                    4 => self.load(addr, 1)?,
                    5 => self.load(addr, 2)?,
                    _ => return illegal,
                };
                self.set(rd, v);
            }
            0x23 => {
                let addr = a.wrapping_add(imm_s);
                match f3 {
                    0 => self.store(addr, 1, b & 0xFF)?,
                    1 => self.store(addr, 2, b & 0xFFFF)?,
                    2 => self.store(addr, 4, b)?,
                    _ => return illegal,
                }
            }
            0x13 => {
                let sh = imm_i & 31;
                let v = match f3 {
                    0 => a.wrapping_add(imm_i),
                    2 => ((a as i32) < (imm_i as i32)) as u32,
                    3 => (a < imm_i) as u32,
                    4 => a ^ imm_i,
                    6 => a | imm_i,
                    7 => a & imm_i,
                    1 if f7 == 0 => a << sh,
                    5 if f7 == 0 => a >> sh,
                    5 if f7 == 0x20 => ((a as i32) >> sh) as u32,
                    _ => return illegal,
                };
                self.set(rd, v);
            }
            0x33 if f7 == 1 => {
                // M extension.
                let (sa, sb) = (a as i32, b as i32);
                let v = match f3 {
                    0 => a.wrapping_mul(b),
                    1 => ((sa as i64 * sb as i64) >> 32) as u32,
                    2 => ((sa as i64 * b as i64) >> 32) as u32,
                    3 => ((a as u64 * b as u64) >> 32) as u32,
                    4 => {
                        if b == 0 {
                            u32::MAX
                        } else {
                            sa.wrapping_div(sb) as u32
                        }
                    }
                    5 => a.checked_div(b).unwrap_or(u32::MAX),
                    6 => {
                        if b == 0 {
                            a
                        } else {
                            sa.wrapping_rem(sb) as u32
                        }
                    }
                    _ => {
                        if b == 0 {
                            a
                        } else {
                            a % b
                        }
                    }
                };
                self.set(rd, v);
            }
            0x33 => {
                let v = match (f3, f7) {
                    (0, 0) => a.wrapping_add(b),
                    (0, 0x20) => a.wrapping_sub(b),
                    (1, 0) => a << (b & 31),
                    (2, 0) => ((a as i32) < (b as i32)) as u32,
                    (3, 0) => (a < b) as u32,
                    (4, 0) => a ^ b,
                    (5, 0) => a >> (b & 31),
                    (5, 0x20) => ((a as i32) >> (b & 31)) as u32,
                    (6, 0) => a | b,
                    (7, 0) => a & b,
                    _ => return illegal,
                };
                self.set(rd, v);
            }
            0x0F => {
                // FENCE and FENCE.I: one hart, no caches to flush.
                if f3 > 1 {
                    return illegal;
                }
            }
            0x2F if f3 == 2 => self.amo(i, rd, a, b)?,
            0x73 => return self.system(i, rd, rs1, f3),
            _ => return illegal,
        }
        self.pc = next;
        Ok(())
    }

    fn amo(&mut self, i: u32, rd: u32, addr: u32, b: u32) -> Result<(), (u32, u32)> {
        let f5 = i >> 27;
        if addr & 3 != 0 {
            return Err((
                if f5 == 2 {
                    LOAD_MISALIGNED
                } else {
                    STORE_MISALIGNED
                },
                addr,
            ));
        }
        match f5 {
            2 => {
                // LR.W
                let v = self.load(addr, 4)?;
                self.reservation = Some(addr);
                self.set(rd, v);
            }
            3 => {
                // SC.W
                if self.reservation == Some(addr) {
                    self.store(addr, 4, b)?;
                    self.set(rd, 0);
                } else {
                    // Even a failed SC must have the rights to store.
                    self.translate(addr, Access::Store).map_err(|c| (c, addr))?;
                    self.set(rd, 1);
                }
                self.reservation = None;
            }
            _ => {
                // AMOs need store permission even to read.
                let pa = self.translate(addr, Access::Store).map_err(|c| (c, addr))?;
                let old = self.phys_read(pa, 4).ok_or((STORE_ACCESS, addr))?;
                let new = match f5 {
                    0 => old.wrapping_add(b),
                    1 => b,
                    4 => old ^ b,
                    8 => old | b,
                    12 => old & b,
                    16 => (old as i32).min(b as i32) as u32,
                    20 => (old as i32).max(b as i32) as u32,
                    24 => old.min(b),
                    28 => old.max(b),
                    _ => return Err((ILLEGAL, i)),
                };
                if !self.phys_write(pa, 4, new) {
                    return Err((STORE_ACCESS, addr));
                }
                self.last_access = Some((pa, new, true));
                self.set(rd, old);
            }
        }
        self.pc = self.pc.wrapping_add(4);
        Ok(())
    }

    fn system(&mut self, i: u32, rd: u32, rs1: u32, f3: u32) -> Result<(), (u32, u32)> {
        let illegal = Err((ILLEGAL, i));
        if f3 == 0 {
            match i {
                0x0000_0073 => return Err((ECALL_U + self.prv as u32, 0)),
                0x0010_0073 => return Err((BREAKPOINT, self.pc)),
                0x3020_0073 => {
                    // MRET
                    if self.prv < PRV_M {
                        return illegal;
                    }
                    let mpp = ((self.mstatus & MPP) >> 11) as u8;
                    let mpie = self.mstatus & MPIE != 0;
                    self.mstatus =
                        (self.mstatus & !(MIE | MPP)) | if mpie { MIE } else { 0 } | MPIE;
                    if mpp != PRV_M {
                        self.mstatus &= !MPRV;
                    }
                    self.prv = mpp;
                    self.pc = self.mepc;
                    return Ok(());
                }
                0x1020_0073 => {
                    // SRET
                    if self.prv < PRV_S || (self.prv == PRV_S && self.mstatus & TSR != 0) {
                        return illegal;
                    }
                    let spp = if self.mstatus & SPP != 0 {
                        PRV_S
                    } else {
                        PRV_U
                    };
                    let spie = self.mstatus & SPIE != 0;
                    self.mstatus =
                        (self.mstatus & !(SIE | SPP | MPRV)) | if spie { SIE } else { 0 } | SPIE;
                    self.prv = spp;
                    self.pc = self.sepc;
                    return Ok(());
                }
                0x1050_0073 => {
                    // WFI
                    if self.prv < PRV_M && self.mstatus & TW != 0 {
                        return illegal;
                    }
                    if self.prv == PRV_U {
                        return illegal;
                    }
                    self.wfi = true;
                }
                _ if i >> 25 == 0x09 => {
                    // SFENCE.VMA: no TLB to flush.
                    if self.prv == PRV_U || (self.prv == PRV_S && self.mstatus & TVM != 0) {
                        return illegal;
                    }
                }
                _ => return illegal,
            }
            self.pc = self.pc.wrapping_add(4);
            return Ok(());
        }
        // Zicsr.
        let csr = i >> 20;
        if (csr >> 8) & 3 > self.prv as u32 {
            return illegal;
        }
        let src = if f3 & 4 != 0 { rs1 } else { self.reg(rs1) };
        let writes = !(f3 & 3 != 1 && rs1 == 0);
        if writes && csr >> 10 == 3 {
            return illegal; // read-only CSR
        }
        let Some(old) = self.csr_read(csr) else {
            return illegal;
        };
        if writes {
            // The privileged spec: a read-modify-write of mip (or sip) sees only the
            // software-written SEIP bit, not the device's interrupt line, so setting
            // another bit never latches a UART interrupt on for good.
            let base = match csr {
                0x344 | 0x144 => {
                    (old & !SEIP)
                        | (self.mip_sw & SEIP & if csr == 0x144 { self.mideleg } else { !0 })
                }
                _ => old,
            };
            let v = match f3 & 3 {
                1 => src,
                2 => base | src,
                _ => base & !src,
            };
            if !self.csr_write(csr, v) {
                return illegal;
            }
        }
        self.set(rd, old);
        self.pc = self.pc.wrapping_add(4);
        Ok(())
    }

    pub fn uart_text(&self) -> String {
        String::from_utf8_lossy(&self.uart_out).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(words: &[u32], steps: usize) -> Machine {
        let mut m = Machine::new(1 << 16);
        for (k, w) in words.iter().enumerate() {
            m.ram.write(k * 4, &w.to_le_bytes());
        }
        for _ in 0..steps {
            m.step();
        }
        m
    }

    /// A segment claiming 4 GiB of zeros: refused with its real size. (In the
    /// browser the old sum wrapped round and the loader crashed.)
    #[test]
    fn huge_segment_is_refused_whole() {
        let mut m = Machine::new(1 << 16);
        let e = crate::elf::Elf {
            entry: RAM_BASE,
            segments: vec![crate::elf::Segment {
                addr: RAM_BASE + 0x100,
                data: vec![1; 16],
                zero: u32::MAX - 15,
            }],
            symbols: Vec::new(),
        };
        let err = m.load_elf(&e).expect_err("must be refused");
        assert!(
            err.contains("4294967296 bytes") && err.contains("does not fit"),
            "{err}"
        );
    }

    #[test]
    fn arithmetic() {
        // addi x1, x0, -5; addi x2, x0, 3; mul x3, x1, x2; div x4, x1, x2; remu x5, x1, x2
        let m = run(
            &[0xFFB00093, 0x00300113, 0x022081B3, 0x0220C233, 0x0220F2B3],
            5,
        );
        assert_eq!(m.x[3] as i32, -15);
        assert_eq!(m.x[4] as i32, -1);
        assert_eq!(m.x[5], (-5i32 as u32) % 3);
    }

    #[test]
    fn illegal_instruction_traps_to_mtvec() {
        // csrw mtvec, x0 isn't needed: mtvec is 0, so the trap lands at 0 (an access fault follows).
        let mut m = run(&[0xFFFFFFFF], 1);
        assert_eq!((m.mcause, m.mtval, m.mepc), (ILLEGAL, 0xFFFFFFFF, RAM_BASE));
        m.step();
        assert_eq!(m.mcause, INSN_ACCESS);
    }

    #[test]
    fn csrs_mip_does_not_latch_the_uart_interrupt() {
        // M: csrs mip, t0 (t0 = STIP) while the UART has a byte waiting.
        let mut m = Machine::new(1 << 16);
        m.uart_ier = 1;
        m.uart_in.push_back(b'x');
        m.x[5] = STIP;
        m.ram.write(0, &0x3442_a073u32.to_le_bytes());
        m.step();
        m.uart_in.clear();
        assert_eq!(m.mip() & SEIP, 0);
        assert_ne!(m.mip() & STIP, 0);
    }

    #[test]
    fn sv32_translation_and_faults() {
        let mut m = Machine::new(1 << 20);
        // Root table at RAM+0x1000; a 4 MiB superpage mapping VA 0x4000_0000 to RAM, readable only.
        let root = RAM_BASE + 0x1000;
        let pte = ((RAM_BASE >> 12) << 10) | 0b0001_0011; // V R U
        let at = (root - RAM_BASE) as usize + (0x4000_0000u32 >> 22) as usize * 4;
        m.ram.write(at, &pte.to_le_bytes());
        m.satp = (1 << 31) | (root >> 12);
        m.prv = PRV_U;
        assert_eq!(
            m.translate(0x4000_1234, Access::Load),
            Ok(RAM_BASE + 0x1234)
        );
        assert_eq!(m.translate(0x4000_1234, Access::Store), Err(STORE_PAGE));
        assert_eq!(m.translate(0x5000_0000, Access::Load), Err(LOAD_PAGE));
        // The accessed bit was set.
        let now = u32::from_le_bytes(m.ram.bytes[at..at + 4].try_into().unwrap());
        assert_eq!(now & 0x40, 0x40);
    }
}

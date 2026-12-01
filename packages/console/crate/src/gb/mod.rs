//! A Game Boy (DMG): the SM83 CPU, the memory bus, timer, picture processor,
//! sound unit, joypad, serial port and OAM DMA.
//!
//! Every memory access the CPU makes advances the rest of the machine by one
//! M-cycle (4 clocks) first, so the timer, the PPU and DMA see each access on
//! the cycle it happens. There is no boot ROM (it is Nintendo's): the machine
//! starts in the state the DMG boot ROM leaves.

pub mod apu;
pub mod cart;
pub mod ppu;
pub mod session;
pub mod timer;

use apu::Apu;
use cart::Cart;
use ppu::Ppu;
use timer::Timer;

pub const IF_VBLANK: u8 = 1;
pub const IF_STAT: u8 = 2;
pub const IF_TIMER: u8 = 4;
pub const IF_SERIAL: u8 = 8;
pub const IF_JOYPAD: u8 = 16;

/// Joypad buttons, as bits of `GameBoy::buttons`.
pub const BTN_RIGHT: u8 = 1;
pub const BTN_LEFT: u8 = 2;
pub const BTN_UP: u8 = 4;
pub const BTN_DOWN: u8 = 8;
pub const BTN_A: u8 = 16;
pub const BTN_B: u8 = 32;
pub const BTN_SELECT: u8 = 64;
pub const BTN_START: u8 = 128;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Regs {
    pub a: u8,
    pub f: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,
    pub sp: u16,
    pub pc: u16,
}

#[derive(Clone)]
pub struct GameBoy {
    pub r: Regs,
    pub ime: bool,
    ei_delay: u8,
    pub halted: bool,
    halt_bug: bool,
    /// The CPU ran an opcode that doesn't exist and stopped for good.
    pub locked: Option<String>,
    pub cart: Cart,
    pub wram: Vec<u8>,
    pub hram: [u8; 0x7F],
    pub ie: u8,
    pub iflag: u8,
    pub timer: Timer,
    pub ppu: Ppu,
    pub apu: Apu,
    joyp: u8,
    /// Buttons held (BTN_* bits).
    pub buttons: u8,
    sb: u8,
    sc: u8,
    /// Everything written to the serial port (Blargg's tests report here).
    pub serial: Vec<u8>,
    dma: u8,
    /// OAM DMA: next byte to copy (0–159), or None. `dma_delay` cycles before it starts.
    dma_pos: Option<u8>,
    dma_delay: u8,
    /// The byte DMA moved on the last cycle: what the CPU reads on the same bus meanwhile.
    dma_byte: u8,
    /// A DMA started while another runs: the old one keeps the bus during the new one's delay.
    dma_was_active: bool,
    dma_cycle: bool,
    /// M-cycles since power on.
    pub cycles: u64,
    /// Instructions executed.
    pub steps: u64,
    /// The last memory access (address, value, write), for the page.
    pub last_access: Option<(u16, u8, bool)>,
    /// Set when the CPU runs LD B,B (Mooneye's tests use it as a breakpoint).
    pub ld_b_b: bool,
}

impl GameBoy {
    pub fn new(rom: Vec<u8>) -> Result<GameBoy, String> {
        let cart = Cart::new(rom)?;
        let mut gb = GameBoy {
            r: Regs {
                a: 0x01,
                f: 0xB0,
                b: 0x00,
                c: 0x13,
                d: 0x00,
                e: 0xD8,
                h: 0x01,
                l: 0x4D,
                sp: 0xFFFE,
                pc: 0x0100,
            },
            ime: false,
            ei_delay: 0,
            halted: false,
            halt_bug: false,
            locked: None,
            cart,
            wram: vec![0; 0x2000],
            hram: [0; 0x7F],
            ie: 0,
            iflag: 0xE1,
            timer: Timer::default(),
            ppu: Ppu::default(),
            apu: Apu::default(),
            joyp: 0xCF,
            buttons: 0,
            sb: 0,
            sc: 0x7E,
            serial: Vec::new(),
            dma: 0xFF,
            dma_pos: None,
            dma_delay: 0,
            dma_byte: 0xFF,
            dma_was_active: false,
            dma_cycle: false,
            cycles: 0,
            steps: 0,
            last_access: None,
            ld_b_b: false,
        };
        gb.timer.counter = 0xABCC;
        Ok(gb)
    }

    // ------------------------------------------------------------ the bus

    /// One M-cycle of everything except the CPU.
    fn tick(&mut self) {
        self.cycles += 1;
        self.timer.step();
        if self.timer.irq {
            self.timer.irq = false;
            self.iflag |= IF_TIMER;
        }
        self.ppu.step();
        if self.ppu.irq_vblank {
            self.ppu.irq_vblank = false;
            self.iflag |= IF_VBLANK;
        }
        if self.ppu.irq_stat {
            self.ppu.irq_stat = false;
            self.iflag |= IF_STAT;
        }
        self.apu.step();
        // OAM DMA: one setup cycle after the write to FF46, then one byte a cycle for 160 cycles.
        self.dma_cycle = false;
        if let Some(pos) = self.dma_pos {
            if self.dma_delay > 0 {
                self.dma_delay -= 1;
                // A restarted DMA: the old one still holds the bus during the new one's setup.
                self.dma_cycle = self.dma_was_active;
                self.dma_was_active = false;
            } else {
                // Sources at 0xE000 and above read the work RAM echo.
                let src = ((self.dma as u16) << 8) | pos as u16;
                let src = if src >= 0xE000 { src - 0x2000 } else { src };
                let v = self.dma_source_read(src);
                self.dma_byte = v;
                self.ppu.oam[pos as usize] = v;
                self.dma_pos = if pos == 159 { None } else { Some(pos + 1) };
                self.dma_cycle = true;
            }
        }
    }

    fn dma_source_read(&self, addr: u16) -> u8 {
        match addr {
            0x8000..=0x9FFF => self.ppu.vram[(addr - 0x8000) as usize],
            0xC000..=0xDFFF => self.wram[(addr - 0xC000) as usize],
            _ => self.cart.read(addr),
        }
    }

    /// DMA is using the bus this cycle.
    fn dma_active(&self) -> bool {
        self.dma_cycle
    }

    /// The DMG has two buses: VRAM, and everything else outside the chip (cartridge and work RAM).
    fn same_bus_as_dma(&self, addr: u16) -> bool {
        let vram = |a: u16| (0x8000..=0x9FFF).contains(&a);
        let external = |a: u16| a < 0x8000 || (0xA000..0xFE00).contains(&a);
        let src = (self.dma as u16) << 8;
        (vram(addr) && vram(src)) || (external(addr) && external(src))
    }

    /// What the CPU sees at `addr` without any side effect (also used by DMA and the page).
    pub fn peek_raw(&self, addr: u16) -> u8 {
        match addr {
            0x0000..=0x7FFF | 0xA000..=0xBFFF => self.cart.read(addr),
            0x8000..=0x9FFF => self.ppu.read(addr),
            0xC000..=0xDFFF => self.wram[(addr - 0xC000) as usize],
            0xE000..=0xFDFF => self.wram[(addr - 0xE000) as usize],
            0xFE00..=0xFE9F => {
                if self.dma_active() {
                    0xFF
                } else {
                    self.ppu.read(addr)
                }
            }
            0xFEA0..=0xFEFF => 0x00,
            0xFF00 => {
                let mut low = 0x0F;
                if self.joyp & 0x10 == 0 {
                    low &= !(self.buttons & 0x0F);
                }
                if self.joyp & 0x20 == 0 {
                    low &= !(self.buttons >> 4);
                }
                0xC0 | (self.joyp & 0x30) | low
            }
            0xFF01 => self.sb,
            0xFF02 => self.sc | 0x7E,
            0xFF04..=0xFF07 => self.timer.read(addr),
            0xFF0F => self.iflag | 0xE0,
            0xFF10..=0xFF3F => self.apu.read(addr),
            0xFF46 => self.dma,
            0xFF40..=0xFF4B => self.ppu.read(addr),
            0xFF80..=0xFFFE => self.hram[(addr - 0xFF80) as usize],
            0xFFFF => self.ie,
            _ => 0xFF,
        }
    }

    fn read(&mut self, addr: u16) -> u8 {
        self.tick();
        // During OAM DMA: OAM reads 0xFF, and the bus DMA is using gives the byte DMA is moving.
        let v = if self.dma_active() && (0xFE00..0xFF00).contains(&addr) {
            0xFF
        } else if self.dma_active() && self.same_bus_as_dma(addr) {
            self.dma_byte
        } else {
            self.peek_raw(addr)
        };
        self.last_access = Some((addr, v, false));
        v
    }

    fn write(&mut self, addr: u16, v: u8) {
        self.tick();
        self.last_access = Some((addr, v, true));
        if self.dma_active() && ((0xFE00..0xFF00).contains(&addr) || self.same_bus_as_dma(addr)) {
            return;
        }
        self.poke(addr, v);
    }

    /// A write without a cycle (the bus side of `write`).
    pub fn poke(&mut self, addr: u16, v: u8) {
        match addr {
            0x0000..=0x7FFF | 0xA000..=0xBFFF => self.cart.write(addr, v),
            0x8000..=0x9FFF => self.ppu.write(addr, v),
            0xC000..=0xDFFF => self.wram[(addr - 0xC000) as usize] = v,
            0xE000..=0xFDFF => self.wram[(addr - 0xE000) as usize] = v,
            0xFE00..=0xFE9F => self.ppu.write(addr, v),
            0xFF00 => self.joyp = v & 0x30,
            0xFF01 => self.sb = v,
            0xFF02 => {
                self.sc = v;
                if v & 0x81 == 0x81 {
                    // Internal clock, no partner: the byte goes out and 0xFF comes back.
                    self.serial.push(self.sb);
                    self.sb = 0xFF;
                    self.sc &= 0x7F;
                    self.iflag |= IF_SERIAL;
                }
            }
            0xFF04..=0xFF07 => self.timer.write(addr, v),
            0xFF0F => self.iflag = v & 0x1F,
            0xFF10..=0xFF3F => self.apu.write(addr, v),
            0xFF46 => {
                self.dma_was_active = self.dma_cycle;
                self.dma = v;
                self.dma_pos = Some(0);
                self.dma_delay = 1;
            }
            0xFF40..=0xFF4B => self.ppu.write(addr, v),
            0xFF80..=0xFFFE => self.hram[(addr - 0xFF80) as usize] = v,
            0xFFFF => self.ie = v,
            _ => {}
        }
    }

    pub fn set_buttons(&mut self, b: u8) {
        if b & !self.buttons != 0 {
            self.iflag |= IF_JOYPAD;
        }
        self.buttons = b;
    }

    // ------------------------------------------------------------ the CPU

    fn fetch(&mut self) -> u8 {
        let v = self.read(self.r.pc);
        if self.halt_bug {
            self.halt_bug = false;
        } else {
            self.r.pc = self.r.pc.wrapping_add(1);
        }
        v
    }
    fn fetch16(&mut self) -> u16 {
        let lo = self.fetch() as u16;
        let hi = self.fetch() as u16;
        (hi << 8) | lo
    }
    fn push(&mut self, v: u16) {
        self.r.sp = self.r.sp.wrapping_sub(1);
        self.write(self.r.sp, (v >> 8) as u8);
        self.r.sp = self.r.sp.wrapping_sub(1);
        self.write(self.r.sp, v as u8);
    }
    fn pop(&mut self) -> u16 {
        let lo = self.read(self.r.sp) as u16;
        self.r.sp = self.r.sp.wrapping_add(1);
        let hi = self.read(self.r.sp) as u16;
        self.r.sp = self.r.sp.wrapping_add(1);
        (hi << 8) | lo
    }

    pub fn bc(&self) -> u16 {
        ((self.r.b as u16) << 8) | self.r.c as u16
    }
    pub fn de(&self) -> u16 {
        ((self.r.d as u16) << 8) | self.r.e as u16
    }
    pub fn hl(&self) -> u16 {
        ((self.r.h as u16) << 8) | self.r.l as u16
    }
    fn set_hl(&mut self, v: u16) {
        self.r.h = (v >> 8) as u8;
        self.r.l = v as u8;
    }
    fn rr16(&self, i: u8) -> u16 {
        match i {
            0 => self.bc(),
            1 => self.de(),
            2 => self.hl(),
            _ => self.r.sp,
        }
    }
    fn set_rr16(&mut self, i: u8, v: u16) {
        match i {
            0 => {
                self.r.b = (v >> 8) as u8;
                self.r.c = v as u8;
            }
            1 => {
                self.r.d = (v >> 8) as u8;
                self.r.e = v as u8;
            }
            2 => self.set_hl(v),
            _ => self.r.sp = v,
        }
    }

    /// Register by its 3-bit code: B C D E H L (HL) A. (HL) costs a memory access.
    fn get_r(&mut self, i: u8) -> u8 {
        match i {
            0 => self.r.b,
            1 => self.r.c,
            2 => self.r.d,
            3 => self.r.e,
            4 => self.r.h,
            5 => self.r.l,
            6 => self.read(self.hl()),
            _ => self.r.a,
        }
    }
    fn set_r(&mut self, i: u8, v: u8) {
        match i {
            0 => self.r.b = v,
            1 => self.r.c = v,
            2 => self.r.d = v,
            3 => self.r.e = v,
            4 => self.r.h = v,
            5 => self.r.l = v,
            6 => self.write(self.hl(), v),
            _ => self.r.a = v,
        }
    }

    fn flags(&mut self, z: bool, n: bool, h: bool, c: bool) {
        self.r.f = ((z as u8) << 7) | ((n as u8) << 6) | ((h as u8) << 5) | ((c as u8) << 4);
    }
    fn fz(&self) -> bool {
        self.r.f & 0x80 != 0
    }
    fn fc(&self) -> bool {
        self.r.f & 0x10 != 0
    }
    fn cond(&self, i: u8) -> bool {
        match i {
            0 => !self.fz(),
            1 => self.fz(),
            2 => !self.fc(),
            _ => self.fc(),
        }
    }

    fn alu(&mut self, op: u8, v: u8) {
        let a = self.r.a;
        let c = self.fc() as u8;
        match op {
            0 | 1 => {
                let carry = if op == 1 { c } else { 0 };
                let r = a as u16 + v as u16 + carry as u16;
                self.flags(
                    r as u8 == 0,
                    false,
                    (a & 0xF) + (v & 0xF) + carry > 0xF,
                    r > 0xFF,
                );
                self.r.a = r as u8;
            }
            2 | 3 | 7 => {
                let carry = if op == 3 { c } else { 0 };
                let r = (a as i16) - (v as i16) - carry as i16;
                self.flags(
                    r as u8 == 0,
                    true,
                    ((a & 0xF) as i16) - ((v & 0xF) as i16) - (carry as i16) < 0,
                    r < 0,
                );
                if op != 7 {
                    self.r.a = r as u8;
                }
            }
            4 => {
                self.r.a = a & v;
                self.flags(self.r.a == 0, false, true, false);
            }
            5 => {
                self.r.a = a ^ v;
                self.flags(self.r.a == 0, false, false, false);
            }
            _ => {
                self.r.a = a | v;
                self.flags(self.r.a == 0, false, false, false);
            }
        }
    }

    /// SP + signed e, with the flags ADD SP,e and LD HL,SP+e set (from the low byte).
    fn sp_plus(&mut self, e: u8) -> u16 {
        let sp = self.r.sp;
        let r = sp.wrapping_add(e as i8 as u16);
        self.flags(
            false,
            false,
            (sp & 0xF) + (e as u16 & 0xF) > 0xF,
            (sp & 0xFF) + e as u16 > 0xFF,
        );
        r
    }

    fn cb(&mut self) {
        let op = self.fetch();
        let r = op & 7;
        let v = self.get_r(r);
        let c = self.fc() as u8;
        let bit = (op >> 3) & 7;
        let out = match op >> 6 {
            0 => {
                let (res, carry) = match bit {
                    0 => (v.rotate_left(1), v >> 7),
                    1 => (v.rotate_right(1), v & 1),
                    2 => ((v << 1) | c, v >> 7),
                    3 => ((v >> 1) | (c << 7), v & 1),
                    4 => (v << 1, v >> 7),
                    5 => ((v >> 1) | (v & 0x80), v & 1),
                    6 => (v.rotate_left(4), 0),
                    _ => (v >> 1, v & 1),
                };
                self.flags(res == 0, false, false, carry == 1);
                Some(res)
            }
            1 => {
                self.r.f = (self.r.f & 0x10) | 0x20 | if v & (1 << bit) == 0 { 0x80 } else { 0 };
                None
            }
            2 => Some(v & !(1 << bit)),
            _ => Some(v | (1 << bit)),
        };
        if let Some(o) = out {
            self.set_r(r, o);
        }
    }

    /// Takes a pending interrupt if interrupts are enabled: 5 M-cycles.
    fn interrupt(&mut self) -> bool {
        let pending = self.ie & self.iflag & 0x1F;
        if !self.ime || pending == 0 {
            return false;
        }
        self.ime = false;
        self.tick();
        self.tick();
        let pc = self.r.pc;
        self.r.sp = self.r.sp.wrapping_sub(1);
        self.write(self.r.sp, (pc >> 8) as u8);
        // Pushing the high byte can overwrite IE; the interrupt is chosen after it.
        let pending = self.ie & self.iflag & 0x1F;
        self.r.sp = self.r.sp.wrapping_sub(1);
        self.write(self.r.sp, pc as u8);
        if pending == 0 {
            self.r.pc = 0;
        } else {
            let n = pending.trailing_zeros() as u16;
            self.iflag &= !(1 << n);
            self.r.pc = 0x40 + n * 8;
        }
        self.tick();
        true
    }

    /// Runs one instruction (or one cycle of HALT, or an interrupt dispatch).
    pub fn step(&mut self) {
        if self.locked.is_some() {
            self.tick();
            return;
        }
        if self.halted {
            if self.ie & self.iflag & 0x1F == 0 {
                self.tick();
                return;
            }
            self.halted = false;
        }
        if self.interrupt() {
            return;
        }
        let enable_after = self.ei_delay == 1;
        if self.ei_delay > 0 {
            self.ei_delay -= 1;
        }
        let pc = self.r.pc;
        let op = self.fetch();
        self.exec(op, pc);
        self.steps += 1;
        // EI takes effect after the next instruction, unless that instruction is DI.
        if enable_after && op != 0xF3 {
            self.ime = true;
        }
    }

    fn exec(&mut self, op: u8, pc: u16) {
        match op {
            0x00 => {}
            0x10 => {
                self.fetch(); // STOP's second byte; no low-power mode here
            }
            0x76 => {
                if !self.ime && self.ie & self.iflag & 0x1F != 0 {
                    self.halt_bug = true; // the next byte is read twice
                } else {
                    self.halted = true;
                }
            }
            0xF3 => {
                self.ime = false;
                self.ei_delay = 0;
            }
            0xFB => self.ei_delay = 1,
            0xCB => self.cb(),
            0x40..=0x7F => {
                if op == 0x40 {
                    self.ld_b_b = true;
                }
                let v = self.get_r(op & 7);
                self.set_r((op >> 3) & 7, v);
            }
            0x80..=0xBF => {
                let v = self.get_r(op & 7);
                self.alu((op >> 3) & 7, v);
            }
            0xC6 | 0xCE | 0xD6 | 0xDE | 0xE6 | 0xEE | 0xF6 | 0xFE => {
                let v = self.fetch();
                self.alu((op >> 3) & 7, v);
            }
            0x06 | 0x0E | 0x16 | 0x1E | 0x26 | 0x2E | 0x36 | 0x3E => {
                let v = self.fetch();
                self.set_r(op >> 3, v);
            }
            0x04 | 0x0C | 0x14 | 0x1C | 0x24 | 0x2C | 0x34 | 0x3C => {
                let r = op >> 3;
                let v = self.get_r(r);
                let n = v.wrapping_add(1);
                self.r.f = (self.r.f & 0x10)
                    | if n == 0 { 0x80 } else { 0 }
                    | if v & 0xF == 0xF { 0x20 } else { 0 };
                self.set_r(r, n);
            }
            0x05 | 0x0D | 0x15 | 0x1D | 0x25 | 0x2D | 0x35 | 0x3D => {
                let r = op >> 3;
                let v = self.get_r(r);
                let n = v.wrapping_sub(1);
                self.r.f = (self.r.f & 0x10)
                    | 0x40
                    | if n == 0 { 0x80 } else { 0 }
                    | if v & 0xF == 0 { 0x20 } else { 0 };
                self.set_r(r, n);
            }
            0x01 | 0x11 | 0x21 | 0x31 => {
                let v = self.fetch16();
                self.set_rr16(op >> 4, v);
            }
            0x03 | 0x13 | 0x23 | 0x33 => {
                let i = op >> 4;
                let v = self.rr16(i).wrapping_add(1);
                self.set_rr16(i, v);
                self.tick();
            }
            0x0B | 0x1B | 0x2B | 0x3B => {
                let i = op >> 4;
                let v = self.rr16(i).wrapping_sub(1);
                self.set_rr16(i, v);
                self.tick();
            }
            0x09 | 0x19 | 0x29 | 0x39 => {
                let hl = self.hl();
                let v = self.rr16(op >> 4);
                let r = hl as u32 + v as u32;
                self.r.f = (self.r.f & 0x80)
                    | if (hl & 0xFFF) + (v & 0xFFF) > 0xFFF {
                        0x20
                    } else {
                        0
                    }
                    | if r > 0xFFFF { 0x10 } else { 0 };
                self.set_hl(r as u16);
                self.tick();
            }
            0x02 => self.write(self.bc(), self.r.a),
            0x12 => self.write(self.de(), self.r.a),
            0x22 => {
                let hl = self.hl();
                self.write(hl, self.r.a);
                self.set_hl(hl.wrapping_add(1));
            }
            0x32 => {
                let hl = self.hl();
                self.write(hl, self.r.a);
                self.set_hl(hl.wrapping_sub(1));
            }
            0x0A => self.r.a = self.read(self.bc()),
            0x1A => self.r.a = self.read(self.de()),
            0x2A => {
                let hl = self.hl();
                self.r.a = self.read(hl);
                self.set_hl(hl.wrapping_add(1));
            }
            0x3A => {
                let hl = self.hl();
                self.r.a = self.read(hl);
                self.set_hl(hl.wrapping_sub(1));
            }
            0x07 => {
                let a = self.r.a;
                self.r.a = a.rotate_left(1);
                self.flags(false, false, false, a & 0x80 != 0);
            }
            0x0F => {
                let a = self.r.a;
                self.r.a = a.rotate_right(1);
                self.flags(false, false, false, a & 1 != 0);
            }
            0x17 => {
                let a = self.r.a;
                self.r.a = (a << 1) | self.fc() as u8;
                self.flags(false, false, false, a & 0x80 != 0);
            }
            0x1F => {
                let a = self.r.a;
                self.r.a = (a >> 1) | ((self.fc() as u8) << 7);
                self.flags(false, false, false, a & 1 != 0);
            }
            0x27 => {
                // DAA: correct A after a BCD addition or subtraction.
                let n = self.r.f & 0x40 != 0;
                let h = self.r.f & 0x20 != 0;
                let mut c = self.fc();
                let mut a = self.r.a;
                if !n {
                    if c || a > 0x99 {
                        a = a.wrapping_add(0x60);
                        c = true;
                    }
                    if h || a & 0xF > 9 {
                        a = a.wrapping_add(6);
                    }
                } else {
                    if c {
                        a = a.wrapping_sub(0x60);
                    }
                    if h {
                        a = a.wrapping_sub(6);
                    }
                }
                self.r.a = a;
                self.r.f =
                    if a == 0 { 0x80 } else { 0 } | (self.r.f & 0x40) | if c { 0x10 } else { 0 };
            }
            0x2F => {
                self.r.a = !self.r.a;
                self.r.f |= 0x60;
            }
            0x37 => self.r.f = (self.r.f & 0x80) | 0x10,
            0x3F => self.r.f = (self.r.f & 0x90) ^ 0x10,
            0x08 => {
                let a = self.fetch16();
                let sp = self.r.sp;
                self.write(a, sp as u8);
                self.write(a.wrapping_add(1), (sp >> 8) as u8);
            }
            0x18 => {
                let e = self.fetch() as i8;
                self.r.pc = self.r.pc.wrapping_add(e as u16);
                self.tick();
            }
            0x20 | 0x28 | 0x30 | 0x38 => {
                let e = self.fetch() as i8;
                if self.cond((op >> 3) & 3) {
                    self.r.pc = self.r.pc.wrapping_add(e as u16);
                    self.tick();
                }
            }
            0xC3 => {
                self.r.pc = self.fetch16();
                self.tick();
            }
            0xC2 | 0xCA | 0xD2 | 0xDA => {
                let a = self.fetch16();
                if self.cond((op >> 3) & 3) {
                    self.r.pc = a;
                    self.tick();
                }
            }
            0xE9 => self.r.pc = self.hl(),
            0xCD => {
                let a = self.fetch16();
                self.tick();
                self.push(self.r.pc);
                self.r.pc = a;
            }
            0xC4 | 0xCC | 0xD4 | 0xDC => {
                let a = self.fetch16();
                if self.cond((op >> 3) & 3) {
                    self.tick();
                    self.push(self.r.pc);
                    self.r.pc = a;
                }
            }
            0xC9 => {
                self.r.pc = self.pop();
                self.tick();
            }
            0xD9 => {
                self.r.pc = self.pop();
                self.tick();
                self.ime = true;
            }
            0xC0 | 0xC8 | 0xD0 | 0xD8 => {
                self.tick();
                if self.cond((op >> 3) & 3) {
                    self.r.pc = self.pop();
                    self.tick();
                }
            }
            0xC7 | 0xCF | 0xD7 | 0xDF | 0xE7 | 0xEF | 0xF7 | 0xFF => {
                self.tick();
                self.push(self.r.pc);
                self.r.pc = (op & 0x38) as u16;
            }
            0xC1 | 0xD1 | 0xE1 => {
                let v = self.pop();
                self.set_rr16((op >> 4) & 3, v);
            }
            0xF1 => {
                let v = self.pop();
                self.r.a = (v >> 8) as u8;
                self.r.f = v as u8 & 0xF0;
            }
            0xC5 | 0xD5 | 0xE5 => {
                self.tick();
                let v = self.rr16((op >> 4) & 3);
                self.push(v);
            }
            0xF5 => {
                self.tick();
                self.push(((self.r.a as u16) << 8) | self.r.f as u16);
            }
            0xE0 => {
                let n = self.fetch();
                self.write(0xFF00 | n as u16, self.r.a);
            }
            0xF0 => {
                let n = self.fetch();
                self.r.a = self.read(0xFF00 | n as u16);
            }
            0xE2 => self.write(0xFF00 | self.r.c as u16, self.r.a),
            0xF2 => self.r.a = self.read(0xFF00 | self.r.c as u16),
            0xEA => {
                let a = self.fetch16();
                self.write(a, self.r.a);
            }
            0xFA => {
                let a = self.fetch16();
                self.r.a = self.read(a);
            }
            0xE8 => {
                let e = self.fetch();
                self.r.sp = self.sp_plus(e);
                self.tick();
                self.tick();
            }
            0xF8 => {
                let e = self.fetch();
                let v = self.sp_plus(e);
                self.set_hl(v);
                self.tick();
            }
            0xF9 => {
                self.r.sp = self.hl();
                self.tick();
            }
            _ => {
                // D3 DB DD E3 E4 EB EC ED F4 FC FD: the real CPU locks up.
                self.locked = Some(format!("opcode {op:02X} at {pc:04X} does not exist; the CPU has locked up, as a real Game Boy does"));
            }
        }
    }

    /// Runs until the PPU finishes a frame (or about a frame's worth of cycles with the LCD off).
    pub fn run_frame(&mut self) {
        let frame = self.ppu.frames;
        let start = self.cycles;
        while self.ppu.frames == frame && self.cycles - start < 17_556 {
            self.step();
        }
    }

    /// The serial output as text (Blargg's tests print their results there).
    pub fn serial_text(&self) -> String {
        String::from_utf8_lossy(&self.serial).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rom_with(code: &[u8]) -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        rom[0x100..0x100 + code.len()].copy_from_slice(code);
        rom
    }

    #[test]
    fn starts_where_the_boot_rom_leaves_off() {
        let gb = GameBoy::new(rom_with(&[])).unwrap();
        assert_eq!(
            (gb.r.a, gb.r.f, gb.bc(), gb.de(), gb.hl(), gb.r.sp, gb.r.pc),
            (0x01, 0xB0, 0x0013, 0x00D8, 0x014D, 0xFFFE, 0x0100)
        );
    }

    #[test]
    fn arithmetic_flags_and_daa() {
        // LD A,0x45; ADD A,0x38; DAA -> 0x83 (BCD 45 + 38)
        let mut gb = GameBoy::new(rom_with(&[0x3E, 0x45, 0xC6, 0x38, 0x27])).unwrap();
        for _ in 0..3 {
            gb.step();
        }
        assert_eq!(gb.r.a, 0x83);
        // LD A,0x0F; INC A -> half carry
        let mut gb = GameBoy::new(rom_with(&[0x3E, 0x0F, 0x3C])).unwrap();
        gb.step();
        gb.step();
        assert_eq!((gb.r.a, gb.r.f & 0xE0), (0x10, 0x20));
    }

    #[test]
    fn calls_returns_and_timing() {
        // CALL 0x0110 (6 M-cycles); at 0x110: RET (4).
        let mut code = vec![0xCD, 0x10, 0x01];
        code.resize(0x10, 0);
        code.push(0xC9);
        let mut gb = GameBoy::new(rom_with(&code)).unwrap();
        let c0 = gb.cycles;
        gb.step();
        assert_eq!((gb.r.pc, gb.cycles - c0), (0x110, 6));
        gb.step();
        assert_eq!((gb.r.pc, gb.cycles - c0), (0x103, 10));
    }

    #[test]
    fn serial_output_is_captured() {
        // LD A,'H'; LDH (01),A; LD A,0x81; LDH (02),A
        let mut gb =
            GameBoy::new(rom_with(&[0x3E, b'H', 0xE0, 0x01, 0x3E, 0x81, 0xE0, 0x02])).unwrap();
        for _ in 0..4 {
            gb.step();
        }
        assert_eq!(gb.serial_text(), "H");
    }

    #[test]
    fn interrupts_are_dispatched_after_ei_delay() {
        // EI; NOP; NOP with a timer interrupt pending and enabled.
        let mut gb = GameBoy::new(rom_with(&[0xFB, 0x00, 0x00])).unwrap();
        gb.ie = IF_TIMER;
        gb.iflag = IF_TIMER;
        gb.step(); // EI
        assert_eq!(gb.r.pc, 0x101);
        gb.step(); // NOP runs before the interrupt
        assert_eq!(gb.r.pc, 0x102);
        gb.step(); // dispatch
        assert_eq!(gb.r.pc, 0x50);
        assert!(!gb.ime);
    }
}

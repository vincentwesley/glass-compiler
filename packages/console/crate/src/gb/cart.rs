//! Cartridges: the ROM, its RAM, and the memory bank controller that maps them
//! (none, MBC1, MBC2, MBC3 and its real-time clock, MBC5).

/// The MBC3's real-time clock: seconds, minutes, hours, the day's low byte,
/// and a control register (bit 0 the day's bit 8, bit 6 halt, bit 7 the day
/// counter's overflow). It runs on emulated time, from a 32768 Hz crystal,
/// so a run is the same every time.
#[derive(Clone, Default)]
pub struct Rtc {
    pub regs: [u8; 5],
    pub latched: [u8; 5],
    /// Clocks (at 4194304 Hz) since the last tick.
    sub: u32,
    /// The last value written to 6000–7FFF: latching takes a 0 then a 1.
    latch_last: u8,
}

/// The bits each clock register holds; the others read 0.
const RTC_MASK: [u8; 5] = [0x3F, 0x3F, 0x1F, 0xFF, 0xC1];
/// Clocks per second.
const SECOND: u32 = 4_194_304;

impl Rtc {
    /// Advances the clock by `clocks` (at 4194304 Hz, whatever the CPU's speed).
    pub fn run(&mut self, clocks: u32) {
        if self.regs[4] & 0x40 != 0 {
            return; // halted: the sub-second counter stops too
        }
        self.sub += clocks;
        while self.sub >= SECOND {
            self.sub -= SECOND;
            self.tick();
        }
    }

    /// One second. Each counter wraps at the top of its bits without carrying
    /// (63 seconds becomes 0, the minute unchanged); only 59, 59 and 23 carry.
    fn tick(&mut self) {
        let r = &mut self.regs;
        let s = r[0];
        r[0] = (s + 1) & 0x3F;
        if s != 59 {
            return;
        }
        r[0] = 0;
        let m = r[1];
        r[1] = (m + 1) & 0x3F;
        if m != 59 {
            return;
        }
        r[1] = 0;
        let h = r[2];
        r[2] = (h + 1) & 0x1F;
        if h != 23 {
            return;
        }
        r[2] = 0;
        let day = (((r[4] & 1) as u16) << 8 | r[3] as u16) + 1;
        r[3] = day as u8;
        r[4] = (r[4] & 0xFE) | ((day >> 8) & 1) as u8;
        if day > 0x1FF {
            r[4] |= 0x80;
        }
    }

    fn write(&mut self, reg: usize, v: u8) {
        if reg == 0 {
            self.sub = 0; // writing the seconds restarts the second
        }
        self.regs[reg] = v & RTC_MASK[reg];
    }

    fn latch(&mut self, v: u8) {
        if self.latch_last == 0 && v == 1 {
            self.latched = self.regs;
        }
        self.latch_last = v;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mbc {
    None,
    Mbc1,
    Mbc2,
    Mbc3,
    Mbc5,
}

#[derive(Clone)]
pub struct Cart {
    /// Shared, so snapshots of the machine don't copy the ROM.
    pub rom: std::rc::Rc<[u8]>,
    pub ram: Vec<u8>,
    pub mbc: Mbc,
    pub title: String,
    ram_on: bool,
    rom_bank: usize,
    ram_bank: usize,
    /// MBC1 banking mode (0: simple, 1: advanced).
    mode: u8,
    /// An MBC1 multicart (MBC1M): several games on one 8 Mbit ROM, wired so
    /// the upper bank bits sit one place lower (bit 4) and bank bit 4 is not
    /// connected. Found the way emulators find it: a second Nintendo logo at
    /// bank 0x10, where the second game's header is.
    multicart: bool,
    /// The MBC3's clock, on cartridges that have one (types 0x0F and 0x10).
    pub rtc: Option<Rtc>,
    /// MBC3: the clock register mapped at A000–BFFF (08–0C written to 4000–5FFF), if any.
    rtc_sel: Option<usize>,
}

impl Cart {
    pub fn new(rom: Vec<u8>) -> Result<Cart, String> {
        if rom.len() < 0x150 {
            return Err(format!(
                "{} bytes is too small for a Game Boy cartridge (it needs a header at 0x100–0x14F)",
                rom.len()
            ));
        }
        let mbc = match rom[0x147] {
            0x00 | 0x08 | 0x09 => Mbc::None,
            0x01..=0x03 => Mbc::Mbc1,
            0x05 | 0x06 => Mbc::Mbc2,
            0x0F..=0x13 => Mbc::Mbc3,
            0x19..=0x1E => Mbc::Mbc5,
            t => return Err(format!("cartridge type 0x{t:02X} is not supported (Glass Console handles no MBC, MBC1, MBC2, MBC3 and MBC5)")),
        };
        let ram_size = match (mbc, rom[0x149]) {
            (Mbc::Mbc2, _) => 512,
            (_, 0x02) => 8 << 10,
            (_, 0x03) => 32 << 10,
            (_, 0x04) => 128 << 10,
            (_, 0x05) => 64 << 10,
            _ => 0,
        };
        let title: String = rom[0x134..0x144]
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| {
                if b.is_ascii_graphic() || b == b' ' {
                    b as char
                } else {
                    '?'
                }
            })
            .collect();
        // Pad to a power-of-two number of 16 KiB banks so bank masks work.
        let multicart =
            mbc == Mbc::Mbc1 && rom.len() == 1 << 20 && rom[0x104..0x134] == rom[0x40104..0x40134];
        let has_rtc = matches!(rom[0x147], 0x0F | 0x10);
        let mut rom = rom;
        let banks = rom.len().div_ceil(0x4000).next_power_of_two().max(2);
        rom.resize(banks * 0x4000, 0xFF);
        Ok(Cart {
            rom: rom.into(),
            ram: vec![0; ram_size],
            mbc,
            title,
            ram_on: false,
            rom_bank: 1,
            ram_bank: 0,
            mode: 0,
            multicart,
            rtc: has_rtc.then(Rtc::default),
            rtc_sel: None,
        })
    }

    fn rom_banks(&self) -> usize {
        self.rom.len() / 0x4000
    }

    /// Where MBC1's two upper bank bits go: bit 5, or bit 4 on a multicart.
    fn upper_shift(&self) -> usize {
        if self.multicart {
            4
        } else {
            5
        }
    }

    pub fn read(&self, addr: u16) -> u8 {
        let a = addr as usize;
        match addr {
            0x0000..=0x3FFF => {
                let bank = if self.mbc == Mbc::Mbc1 && self.mode == 1 {
                    (self.ram_bank << self.upper_shift()) % self.rom_banks()
                } else {
                    0
                };
                self.rom[bank * 0x4000 + a]
            }
            0x4000..=0x7FFF => {
                let mut bank = self.rom_bank;
                if self.mbc == Mbc::Mbc1 {
                    if self.multicart {
                        bank &= 0x0F;
                    }
                    bank |= self.ram_bank << self.upper_shift();
                }
                self.rom[(bank % self.rom_banks()) * 0x4000 + (a - 0x4000)]
            }
            0xA000..=0xBFFF => {
                if let (Some(rtc), Some(reg)) = (&self.rtc, self.rtc_sel) {
                    return if self.ram_on { rtc.latched[reg] } else { 0xFF };
                }
                if !self.ram_on || self.ram.is_empty() {
                    return 0xFF;
                }
                match self.mbc {
                    Mbc::Mbc2 => 0xF0 | self.ram[(a - 0xA000) & 0x1FF],
                    _ => {
                        let bank = if self.mbc == Mbc::Mbc1 && self.mode == 0 {
                            0
                        } else {
                            self.ram_bank
                        };
                        let i = (bank * 0x2000 + (a - 0xA000)) % self.ram.len();
                        self.ram[i]
                    }
                }
            }
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, addr: u16, v: u8) {
        let a = addr as usize;
        match (self.mbc, addr) {
            (Mbc::None, 0xA000..=0xBFFF) => {
                if !self.ram.is_empty() {
                    let len = self.ram.len();
                    self.ram[(a - 0xA000) % len] = v;
                }
            }
            (Mbc::None, _) => {}
            (Mbc::Mbc2, 0x0000..=0x3FFF) => {
                if addr & 0x100 == 0 {
                    self.ram_on = v & 0xF == 0xA;
                } else {
                    self.rom_bank = ((v & 0xF) as usize).max(1);
                }
            }
            (_, 0x0000..=0x1FFF) => self.ram_on = v & 0xF == 0xA,
            (Mbc::Mbc1, 0x2000..=0x3FFF) => self.rom_bank = ((v & 0x1F) as usize).max(1),
            // An MBC30 (on ROMs over 2 MiB) has an eighth bank bit.
            (Mbc::Mbc3, 0x2000..=0x3FFF) => {
                let mask = if self.rom_banks() > 128 { 0xFF } else { 0x7F };
                self.rom_bank = ((v & mask) as usize).max(1)
            }
            (Mbc::Mbc5, 0x2000..=0x2FFF) => self.rom_bank = (self.rom_bank & 0x100) | v as usize,
            (Mbc::Mbc5, 0x3000..=0x3FFF) => {
                self.rom_bank = (self.rom_bank & 0xFF) | (((v & 1) as usize) << 8)
            }
            (Mbc::Mbc1, 0x4000..=0x5FFF) => self.ram_bank = (v & 3) as usize,
            (Mbc::Mbc3, 0x4000..=0x5FFF) => {
                if self.rtc.is_some() && (0x08..=0x0C).contains(&v) {
                    self.rtc_sel = Some(v as usize - 8);
                } else {
                    self.rtc_sel = None;
                    self.ram_bank = (v & 3) as usize;
                }
            }
            (Mbc::Mbc3, 0x6000..=0x7FFF) => {
                if let Some(rtc) = &mut self.rtc {
                    rtc.latch(v);
                }
            }
            (Mbc::Mbc5, 0x4000..=0x5FFF) => self.ram_bank = (v & 0xF) as usize,
            (Mbc::Mbc1, 0x6000..=0x7FFF) => self.mode = v & 1,
            (_, 0xA000..=0xBFFF) => {
                if let (Some(rtc), Some(reg)) = (&mut self.rtc, self.rtc_sel) {
                    if self.ram_on {
                        rtc.write(reg, v);
                    }
                    return;
                }
                if !self.ram_on || self.ram.is_empty() {
                    return;
                }
                if self.mbc == Mbc::Mbc2 {
                    self.ram[(a - 0xA000) & 0x1FF] = v & 0xF;
                } else {
                    let bank = if self.mbc == Mbc::Mbc1 && self.mode == 0 {
                        0
                    } else {
                        self.ram_bank
                    };
                    let len = self.ram.len();
                    self.ram[(bank * 0x2000 + (a - 0xA000)) % len] = v;
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(regs: [u8; 5]) -> Rtc {
        Rtc {
            regs,
            ..Default::default()
        }
    }

    #[test]
    fn rtc_carries_only_from_valid_values() {
        let mut r = clock([59, 59, 23, 0xFF, 0]);
        r.run(SECOND);
        assert_eq!(r.regs, [0, 0, 0, 0, 1]); // day 255 -> 256
        let mut r = clock([59, 59, 23, 0xFF, 1]);
        r.run(SECOND);
        assert_eq!(r.regs, [0, 0, 0, 0, 0x80]); // day 511 -> 0, overflow set
        let mut r = clock([63, 63, 31, 5, 0]);
        r.run(SECOND);
        assert_eq!(r.regs, [0, 63, 31, 5, 0]); // 63 wraps without a carry
        let mut r = clock([59, 61, 3, 0, 0]);
        r.run(SECOND);
        assert_eq!(r.regs, [0, 62, 3, 0, 0]); // a high minute still counts
    }

    #[test]
    fn rtc_halts_and_seconds_write_restarts_the_second() {
        let mut r = clock([0, 0, 0, 0, 0x40]);
        r.run(SECOND * 3);
        assert_eq!(r.regs[0], 0);
        r.regs[4] = 0;
        r.run(SECOND / 2);
        r.write(0, 10);
        r.run(SECOND - 1);
        assert_eq!(r.regs[0], 10);
        r.run(1);
        assert_eq!(r.regs[0], 11);
        r.write(1, 0xFF);
        assert_eq!(r.regs[1], 0x3F); // only the valid bits are kept
    }
}

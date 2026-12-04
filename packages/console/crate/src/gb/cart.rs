//! Cartridges: the ROM, its RAM, and the memory bank controller that maps them
//! (none, MBC1, MBC2, MBC3 without its clock, MBC5).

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
            (Mbc::Mbc3, 0x2000..=0x3FFF) => self.rom_bank = ((v & 0x7F) as usize).max(1),
            (Mbc::Mbc5, 0x2000..=0x2FFF) => self.rom_bank = (self.rom_bank & 0x100) | v as usize,
            (Mbc::Mbc5, 0x3000..=0x3FFF) => {
                self.rom_bank = (self.rom_bank & 0xFF) | (((v & 1) as usize) << 8)
            }
            (Mbc::Mbc1, 0x4000..=0x5FFF) => self.ram_bank = (v & 3) as usize,
            (Mbc::Mbc3, 0x4000..=0x5FFF) => self.ram_bank = (v & 3) as usize,
            (Mbc::Mbc5, 0x4000..=0x5FFF) => self.ram_bank = (v & 0xF) as usize,
            (Mbc::Mbc1, 0x6000..=0x7FFF) => self.mode = v & 1,
            (_, 0xA000..=0xBFFF) => {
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

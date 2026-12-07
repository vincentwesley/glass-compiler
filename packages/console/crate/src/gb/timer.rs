//! The timer: a 16-bit counter whose top byte is DIV, and TIMA, which counts
//! up when the bit TAC selects falls from 1 to 0 (so writing DIV or TAC can
//! tick it too, as on hardware). An overflow reloads TMA one cycle later.
//! An overflow caused by a write lands early in its M-cycle, so its reload
//! (and the interrupt) completes within that same M-cycle: the next
//! instruction already sees it (Mooneye's rapid_toggle).

#[derive(Clone, Default)]
pub struct Timer {
    pub counter: u16,
    pub tima: u8,
    pub tma: u8,
    pub tac: u8,
    /// TIMA overflowed this M-cycle: TMA is loaded (and the interrupt raised) next cycle.
    overflow: bool,
    /// TMA was loaded this M-cycle: writes to TIMA are ignored.
    reloading: bool,
    /// The reload happened during a write: `reloading` lasts into the next M-cycle.
    hold: bool,
    pub irq: bool,
    /// DIV's reset is still held: the next M-cycle does not count.
    pub held: bool,
}

impl Timer {
    fn bit(&self) -> bool {
        let mask = match self.tac & 3 {
            0 => 1 << 9,
            1 => 1 << 3,
            2 => 1 << 5,
            _ => 1 << 7,
        };
        self.tac & 4 != 0 && self.counter & mask != 0
    }

    fn inc(&mut self) {
        let (v, o) = self.tima.overflowing_add(1);
        self.tima = v;
        if o {
            self.overflow = true;
        }
    }

    /// An increment caused by writing DIV or TAC: an overflow reloads at once.
    fn inc_by_write(&mut self) {
        self.inc();
        if self.overflow {
            self.overflow = false;
            self.tima = self.tma;
            self.irq = true;
            self.reloading = true;
            self.hold = true;
        }
    }

    /// One M-cycle (4 clocks).
    pub fn step(&mut self) {
        self.reloading = self.hold;
        self.hold = false;
        if self.overflow {
            self.overflow = false;
            self.tima = self.tma;
            self.irq = true;
            self.reloading = true;
        }
        if self.held {
            self.held = false;
            return;
        }
        let before = self.bit();
        self.counter = self.counter.wrapping_add(4);
        if before && !self.bit() {
            self.inc();
        }
    }

    pub fn read(&self, addr: u16) -> u8 {
        match addr {
            0xFF04 => (self.counter >> 8) as u8,
            0xFF05 => self.tima,
            0xFF06 => self.tma,
            _ => 0xF8 | self.tac,
        }
    }

    pub fn write(&mut self, addr: u16, v: u8) {
        match addr {
            0xFF04 => {
                let before = self.bit();
                self.counter = 0;
                if before {
                    self.inc_by_write();
                }
            }
            0xFF05 => {
                if !self.reloading {
                    self.tima = v;
                    self.overflow = false; // a write in the overflow cycle cancels the reload
                }
            }
            0xFF06 => {
                self.tma = v;
                if self.reloading {
                    self.tima = v;
                }
            }
            _ => {
                let before = self.bit();
                self.tac = v & 7;
                if before && !self.bit() {
                    self.inc_by_write();
                }
            }
        }
    }
}

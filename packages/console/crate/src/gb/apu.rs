//! The audio processing unit: two square-wave channels (the first with a
//! frequency sweep), a 32-sample wave channel and a noise channel, mixed to
//! stereo. A frame sequencer at 512 Hz clocks lengths, envelopes and the sweep.
//! The page shows each channel's level and can mute any of them.

pub const SAMPLE_RATE: u32 = 48_000;
const CPU_HZ: u64 = 4_194_304;

const DUTY: [[u8; 8]; 4] = [
    [0, 0, 0, 0, 0, 0, 0, 1],
    [1, 0, 0, 0, 0, 0, 0, 1],
    [1, 0, 0, 0, 0, 1, 1, 1],
    [0, 1, 1, 1, 1, 1, 1, 0],
];

/// Bits that read back as 1 in each register (NR10 to NR52), as on hardware.
const READ_MASK: [u8; 23] = [
    0x80, 0x3F, 0x00, 0xFF, 0xBF, // NR10-14
    0xFF, 0x3F, 0x00, 0xFF, 0xBF, // NR20-24
    0x7F, 0xFF, 0x9F, 0xFF, 0xBF, // NR30-34
    0xFF, 0xFF, 0x00, 0x00, 0xBF, // NR40-44
    0x00, 0x00, 0x70, // NR50-52
];

#[derive(Clone, Default)]
struct Envelope {
    initial: u8,
    up: bool,
    period: u8,
    volume: u8,
    timer: u8,
}

impl Envelope {
    fn set(&mut self, v: u8) {
        self.initial = v >> 4;
        self.up = v & 8 != 0;
        self.period = v & 7;
    }
    fn trigger(&mut self) {
        self.volume = self.initial;
        self.timer = if self.period == 0 { 8 } else { self.period };
    }
    fn clock(&mut self) {
        if self.period == 0 {
            return;
        }
        self.timer -= 1;
        if self.timer == 0 {
            self.timer = self.period;
            if self.up && self.volume < 15 {
                self.volume += 1;
            } else if !self.up && self.volume > 0 {
                self.volume -= 1;
            }
        }
    }
    fn dac_on(&self) -> bool {
        self.initial != 0 || self.up
    }
}

#[derive(Clone, Default)]
struct Square {
    on: bool,
    duty: u8,
    pos: u8,
    freq: u16,
    timer: u32,
    length: u16,
    length_on: bool,
    env: Envelope,
    // Sweep (channel 1 only).
    sweep_period: u8,
    sweep_down: bool,
    sweep_shift: u8,
    sweep_timer: u8,
    sweep_on: bool,
    shadow: u16,
    /// A sweep calculation used negate mode since the last trigger.
    negated: bool,
}

impl Square {
    fn output(&self) -> u8 {
        if self.on && self.env.dac_on() {
            DUTY[self.duty as usize][self.pos as usize] * self.env.volume
        } else {
            0
        }
    }
    fn step(&mut self, cycles: u32) {
        let mut c = cycles;
        while c > 0 {
            if self.timer > c {
                self.timer -= c;
                return;
            }
            c -= self.timer;
            self.timer = (2048 - self.freq as u32) * 4;
            self.pos = (self.pos + 1) & 7;
        }
    }
    fn sweep_calc(&mut self) -> u16 {
        let d = self.shadow >> self.sweep_shift;
        if self.sweep_down {
            self.negated = true;
        }
        let f = if self.sweep_down {
            self.shadow.wrapping_sub(d)
        } else {
            self.shadow + d
        };
        if f > 2047 {
            self.on = false;
        }
        f
    }
    fn clock_sweep(&mut self) {
        if self.sweep_timer > 0 {
            self.sweep_timer -= 1;
        }
        if self.sweep_timer == 0 {
            self.sweep_timer = if self.sweep_period == 0 {
                8
            } else {
                self.sweep_period
            };
            if self.sweep_on && self.sweep_period != 0 {
                let f = self.sweep_calc();
                if f <= 2047 && self.sweep_shift != 0 {
                    self.shadow = f;
                    self.freq = f;
                    self.sweep_calc();
                }
            }
        }
    }
}

#[derive(Clone, Default)]
struct Wave {
    on: bool,
    dac: bool,
    level: u8,
    freq: u16,
    /// Units of 2 clocks until the next sample is fetched, less one.
    countdown: u16,
    pos: u8,
    /// The byte of wave RAM fetched last, which the channel plays.
    sample: u8,
    /// Whether that fetch happened in the last 2-clock unit: only then can a
    /// DMG's CPU reach wave RAM while the channel plays.
    just_read: bool,
    length: u16,
    length_on: bool,
}

#[derive(Clone, Default)]
struct Noise {
    on: bool,
    env: Envelope,
    shift: u8,
    width7: bool,
    divisor: u8,
    lfsr: u16,
    timer: u32,
    length: u16,
    length_on: bool,
}

impl Noise {
    fn period(&self) -> u32 {
        let d = if self.divisor == 0 {
            8
        } else {
            self.divisor as u32 * 16
        };
        d << self.shift
    }
}

#[derive(Clone)]
pub struct Apu {
    regs: [u8; 0x30],
    pub wave_ram: [u8; 16],
    power: bool,
    ch1: Square,
    ch2: Square,
    ch3: Wave,
    ch4: Noise,
    seq_step: u8,
    seq_timer: u32,
    sample_acc: u64,
    /// Interleaved stereo samples waiting for the page (−1 to 1).
    pub samples: Vec<f32>,
    /// Channels the page has muted (bit n = channel n+1).
    pub muted: u8,
    /// Each channel's current output level, 0–15.
    pub levels: [u8; 4],
    /// Game Boy Color: power off clears the length counters too, and they can't be written while off.
    pub cgb: bool,
    /// For Gambatte's audio tests: the mixed output last seen, and whether it
    /// changed since `watch` was reset.
    pub watch: Option<(u32, u32)>,
    pub varied: bool,
}

impl Default for Apu {
    fn default() -> Self {
        let mut a = Apu {
            regs: [0; 0x30],
            wave_ram: [0; 16],
            power: true,
            ch1: Square::default(),
            ch2: Square::default(),
            ch3: Wave::default(),
            ch4: Noise::default(),
            seq_step: 0,
            seq_timer: 8192,
            sample_acc: 0,
            samples: Vec::new(),
            muted: 0,
            levels: [0; 4],
            cgb: false,
            watch: None,
            varied: false,
        };
        // The state the boot ROM leaves.
        for (r, v) in [
            (0xFF10u16, 0x80u8),
            (0xFF11, 0xBF),
            (0xFF12, 0xF3),
            (0xFF14, 0xBF),
            (0xFF16, 0x3F),
            (0xFF19, 0xBF),
            (0xFF1A, 0x7F),
            (0xFF1B, 0xFF),
            (0xFF1C, 0x9F),
            (0xFF1E, 0xBF),
            (0xFF20, 0xFF),
            (0xFF23, 0xBF),
            (0xFF24, 0x77),
            (0xFF25, 0xF3),
            (0xFF26, 0xF1),
        ] {
            a.write(r, v);
        }
        // The boot chime leaves channel 1 on (NR52 reads F1), its envelope faded to silence.
        a.ch1.on = true;
        a.ch1.env.volume = 0;
        a
    }
}

impl Apu {
    pub fn read(&self, addr: u16) -> u8 {
        match addr {
            0xFF30..=0xFF3F => match self.wave_index(addr) {
                Some(i) => self.wave_ram[i],
                None => 0xFF,
            },
            0xFF26 => {
                0x70 | ((self.power as u8) << 7)
                    | (self.ch1.on as u8)
                    | ((self.ch2.on as u8) << 1)
                    | ((self.ch3.on as u8) << 2)
                    | ((self.ch4.on as u8) << 3)
            }
            0xFF10..=0xFF25 => {
                self.regs[(addr - 0xFF10) as usize] | READ_MASK[(addr - 0xFF10) as usize]
            }
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, addr: u16, v: u8) {
        if let 0xFF30..=0xFF3F = addr {
            if let Some(i) = self.wave_index(addr) {
                self.wave_ram[i] = v;
            }
            return;
        }
        if addr == 0xFF26 {
            let on = v & 0x80 != 0;
            if self.power && !on {
                // Powering off clears every register, but on the DMG not the length counters.
                let keep = !self.cgb;
                let lengths = [
                    self.ch1.length,
                    self.ch2.length,
                    self.ch3.length,
                    self.ch4.length,
                ];
                self.regs[..0x16].fill(0);
                self.ch1 = Square::default();
                self.ch2 = Square::default();
                self.ch3 = Wave::default();
                self.ch4 = Noise::default();
                if keep {
                    [
                        self.ch1.length,
                        self.ch2.length,
                        self.ch3.length,
                        self.ch4.length,
                    ] = lengths;
                }
            }
            if !self.power && on {
                self.seq_step = 0;
            }
            self.power = on;
            return;
        }
        if !(0xFF10..=0xFF25).contains(&addr) {
            return;
        }
        if !self.power {
            // While off only the length counters can be written (DMG).
            if self.cgb {
                return;
            }
            match addr {
                0xFF11 => self.ch1.length = 64 - (v & 63) as u16,
                0xFF16 => self.ch2.length = 64 - (v & 63) as u16,
                0xFF1B => self.ch3.length = 256 - v as u16,
                0xFF20 => self.ch4.length = 64 - (v & 63) as u16,
                _ => {}
            }
            return;
        }
        self.regs[(addr - 0xFF10) as usize] = v;
        match addr {
            0xFF10 => {
                self.ch1.sweep_period = (v >> 4) & 7;
                // Leaving negate mode after a calculation used it turns the channel off.
                if self.ch1.sweep_down && v & 8 == 0 && self.ch1.negated {
                    self.ch1.on = false;
                }
                self.ch1.sweep_down = v & 8 != 0;
                self.ch1.sweep_shift = v & 7;
            }
            0xFF11 | 0xFF16 => {
                let ch = if addr == 0xFF11 {
                    &mut self.ch1
                } else {
                    &mut self.ch2
                };
                ch.duty = v >> 6;
                ch.length = 64 - (v & 63) as u16;
            }
            0xFF12 | 0xFF17 => {
                let ch = if addr == 0xFF12 {
                    &mut self.ch1
                } else {
                    &mut self.ch2
                };
                ch.env.set(v);
                if !ch.env.dac_on() {
                    ch.on = false;
                }
            }
            0xFF13 | 0xFF18 => {
                let ch = if addr == 0xFF13 {
                    &mut self.ch1
                } else {
                    &mut self.ch2
                };
                ch.freq = (ch.freq & 0x700) | v as u16;
            }
            0xFF14 | 0xFF19 => {
                let extra = self.seq_step & 1 == 1;
                let first = addr == 0xFF14;
                let ch = if first { &mut self.ch1 } else { &mut self.ch2 };
                ch.freq = (ch.freq & 0xFF) | (((v & 7) as u16) << 8);
                let was = ch.length_on;
                ch.length_on = v & 0x40 != 0;
                // Enabling length in the half of the period that doesn't clock it clocks it once now.
                if extra && !was && ch.length_on && ch.length > 0 {
                    ch.length -= 1;
                    if ch.length == 0 && v & 0x80 == 0 {
                        ch.on = false;
                    }
                }
                if v & 0x80 != 0 {
                    ch.on = ch.env.dac_on();
                    if ch.length == 0 {
                        ch.length = if ch.length_on && extra { 63 } else { 64 };
                    }
                    ch.negated = false;
                    ch.timer = (2048 - ch.freq as u32) * 4;
                    ch.env.trigger();
                    if first {
                        ch.shadow = ch.freq;
                        ch.sweep_timer = if ch.sweep_period == 0 {
                            8
                        } else {
                            ch.sweep_period
                        };
                        ch.sweep_on = ch.sweep_period != 0 || ch.sweep_shift != 0;
                        if ch.sweep_shift != 0 {
                            ch.sweep_calc();
                        }
                    }
                }
            }
            0xFF1A => {
                self.ch3.dac = v & 0x80 != 0;
                if !self.ch3.dac {
                    self.ch3.on = false;
                }
            }
            0xFF1B => self.ch3.length = 256 - v as u16,
            0xFF1C => self.ch3.level = (v >> 5) & 3,
            0xFF1D => self.ch3.freq = (self.ch3.freq & 0x700) | v as u16,
            0xFF1E => {
                self.ch3.freq = (self.ch3.freq & 0xFF) | (((v & 7) as u16) << 8);
                let extra = self.seq_step & 1 == 1;
                let was = self.ch3.length_on;
                self.ch3.length_on = v & 0x40 != 0;
                if extra && !was && self.ch3.length_on && self.ch3.length > 0 {
                    self.ch3.length -= 1;
                    if self.ch3.length == 0 && v & 0x80 == 0 {
                        self.ch3.on = false;
                    }
                }
                if v & 0x80 != 0 {
                    // DMG: a trigger as the playing channel fetches a byte
                    // corrupts the first bytes of wave RAM with the ones it fetches.
                    if !self.cgb && self.ch3.on && self.ch3.countdown == 0 {
                        let i = (((self.ch3.pos + 1) >> 1) & 15) as usize;
                        if i < 4 {
                            self.wave_ram[0] = self.wave_ram[i];
                        } else {
                            let b = i & !3;
                            self.wave_ram.copy_within(b..b + 4, 0);
                        }
                    }
                    self.ch3.on = self.ch3.dac;
                    if self.ch3.length == 0 {
                        self.ch3.length = if self.ch3.length_on && extra {
                            255
                        } else {
                            256
                        };
                    }
                    // The first fetch comes 3 units (6 clocks) later than a period.
                    self.ch3.countdown = (2047 - self.ch3.freq) + 3;
                    self.ch3.pos = 0;
                }
            }
            0xFF20 => self.ch4.length = 64 - (v & 63) as u16,
            0xFF21 => {
                self.ch4.env.set(v);
                if !self.ch4.env.dac_on() {
                    self.ch4.on = false;
                }
            }
            0xFF22 => {
                self.ch4.shift = v >> 4;
                self.ch4.width7 = v & 8 != 0;
                self.ch4.divisor = v & 7;
            }
            0xFF23 => {
                let extra = self.seq_step & 1 == 1;
                let was = self.ch4.length_on;
                self.ch4.length_on = v & 0x40 != 0;
                if extra && !was && self.ch4.length_on && self.ch4.length > 0 {
                    self.ch4.length -= 1;
                    if self.ch4.length == 0 && v & 0x80 == 0 {
                        self.ch4.on = false;
                    }
                }
                if v & 0x80 != 0 {
                    self.ch4.on = self.ch4.env.dac_on();
                    if self.ch4.length == 0 {
                        self.ch4.length = if self.ch4.length_on && extra { 63 } else { 64 };
                    }
                    self.ch4.timer = self.ch4.period();
                    self.ch4.lfsr = 0x7FFF;
                    self.ch4.env.trigger();
                }
            }
            _ => {}
        }
    }

    fn clock_lengths(&mut self) {
        let len = |on: &mut bool, length: &mut u16, enabled: bool| {
            if enabled && *length > 0 {
                *length -= 1;
                if *length == 0 {
                    *on = false;
                }
            }
        };
        len(&mut self.ch1.on, &mut self.ch1.length, self.ch1.length_on);
        len(&mut self.ch2.on, &mut self.ch2.length, self.ch2.length_on);
        len(&mut self.ch3.on, &mut self.ch3.length, self.ch3.length_on);
        len(&mut self.ch4.on, &mut self.ch4.length, self.ch4.length_on);
    }

    /// The wave RAM byte the CPU reaches at `addr`. While the channel plays it
    /// is the byte the channel is on, and on a DMG only in the unit it fetches it.
    fn wave_index(&self, addr: u16) -> Option<usize> {
        if !self.ch3.on {
            Some((addr - 0xFF30) as usize)
        } else if self.cgb || self.ch3.just_read {
            Some((self.ch3.pos / 2) as usize)
        } else {
            None
        }
    }

    /// Advances one M-cycle (4 clocks).
    pub fn step(&mut self) {
        if !self.power {
            self.push_sample(4);
            return;
        }
        self.seq_timer -= 4;
        if self.seq_timer == 0 {
            self.seq_timer = 8192;
            match self.seq_step {
                0 | 4 => self.clock_lengths(),
                2 | 6 => {
                    self.clock_lengths();
                    self.ch1.clock_sweep();
                }
                7 => {
                    self.ch1.env.clock();
                    self.ch2.env.clock();
                    self.ch4.env.clock();
                }
                _ => {}
            }
            self.seq_step = (self.seq_step + 1) & 7;
        }
        self.ch1.step(4);
        self.ch2.step(4);
        // Wave: two units of 2 clocks; a fetch takes the next sample's byte.
        if self.ch3.on {
            let ch = &mut self.ch3;
            let mut units = 2;
            ch.just_read = false;
            while units > ch.countdown {
                units -= ch.countdown + 1;
                ch.countdown = 2047 - ch.freq;
                ch.pos = (ch.pos + 1) & 31;
                ch.sample = self.wave_ram[(ch.pos / 2) as usize];
                ch.just_read = true;
            }
            if units > 0 {
                ch.countdown -= units;
                ch.just_read = false;
            }
        }
        // Noise.
        let mut c = 4;
        while c > 0 {
            if self.ch4.timer > c {
                self.ch4.timer -= c;
                break;
            }
            c -= self.ch4.timer.max(1);
            self.ch4.timer = self.ch4.period();
            let bit = (self.ch4.lfsr ^ (self.ch4.lfsr >> 1)) & 1;
            self.ch4.lfsr = (self.ch4.lfsr >> 1) | (bit << 14);
            if self.ch4.width7 {
                self.ch4.lfsr = (self.ch4.lfsr & !0x40) | (bit << 6);
            }
        }
        self.observe();
        self.push_sample(4);
    }

    /// The mix before scaling (each side's sum of routed levels times its
    /// volume + 1), noting whether it changes.
    fn observe(&mut self) {
        let lv = self.channel_levels();
        let (nr50, nr51) = (self.regs[0x14] as u32, self.regs[0x15] as u32);
        let side = |shift: u32, vol: u32| -> u32 {
            (0..4)
                .filter(|i| nr51 & (1 << (i + shift)) != 0)
                .map(|i| lv[i as usize] as u32)
                .sum::<u32>()
                * (vol + 1)
        };
        let now = (side(4, (nr50 >> 4) & 7), side(0, nr50 & 7));
        if let Some(prev) = self.watch {
            if prev != now && prev.0 != u32::MAX {
                self.varied = true;
            }
        }
        self.watch = Some(now);
    }

    fn channel_levels(&self) -> [u8; 4] {
        let wave = if self.ch3.on && self.ch3.dac && self.ch3.level != 0 {
            let b = self.ch3.sample;
            let s = if self.ch3.pos & 1 == 0 {
                b >> 4
            } else {
                b & 0xF
            };
            s >> (self.ch3.level - 1)
        } else {
            0
        };
        let noise = if self.ch4.on && self.ch4.env.dac_on() && self.ch4.lfsr & 1 == 0 {
            self.ch4.env.volume
        } else {
            0
        };
        [self.ch1.output(), self.ch2.output(), wave, noise]
    }

    fn push_sample(&mut self, cycles: u64) {
        self.sample_acc += cycles * SAMPLE_RATE as u64;
        if self.sample_acc < CPU_HZ {
            return;
        }
        self.sample_acc -= CPU_HZ;
        let lv = self.channel_levels();
        self.levels = lv;
        let nr50 = self.regs[0x14];
        let nr51 = self.regs[0x15];
        let mut l = 0.0f32;
        let mut r = 0.0f32;
        for (i, &v) in lv.iter().enumerate() {
            if self.muted & (1 << i) != 0 {
                continue;
            }
            let s = v as f32 / 15.0;
            if nr51 & (1 << (i + 4)) != 0 {
                l += s;
            }
            if nr51 & (1 << i) != 0 {
                r += s;
            }
        }
        let lvol = (((nr50 >> 4) & 7) + 1) as f32 / 8.0;
        let rvol = ((nr50 & 7) + 1) as f32 / 8.0;
        // Keep at most a second of audio if the page isn't reading it.
        if self.samples.len() < SAMPLE_RATE as usize * 2 {
            self.samples.push(l * lvol / 4.0);
            self.samples.push(r * rvol / 4.0);
        }
    }
}

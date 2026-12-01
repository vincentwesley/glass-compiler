//! A CHIP-8 machine: 4 KiB of memory, sixteen 8-bit registers, a 64×32
//! one-bit display, a sixteen-key keypad and two 60 Hz timers.
//!
//! It behaves like the original COSMAC VIP interpreter by default (the
//! "quirks" Timendus's test suite checks), and every quirk can be switched.
//! Every step is recorded enough to explain itself: which instruction last
//! drew each pixel, and a history of whole-machine snapshots for rewinding.

use std::collections::VecDeque;

pub const W: usize = 64;
pub const H: usize = 32;
pub const MEM: usize = 4096;
pub const START: u16 = 0x200;
pub const FONT_AT: u16 = 0x050;
/// How many frames of history the machine keeps for stepping backwards (10 s).
pub const HISTORY: usize = 600;

/// The built-in hexadecimal font: 4×5 pixels for 0–F, five bytes each.
pub const FONT: [u8; 80] = [
    0xF0, 0x90, 0x90, 0x90, 0xF0, 0x20, 0x60, 0x20, 0x20, 0x70, 0xF0, 0x10, 0xF0, 0x80, 0xF0, 0xF0,
    0x10, 0xF0, 0x10, 0xF0, 0x90, 0x90, 0xF0, 0x10, 0x10, 0xF0, 0x80, 0xF0, 0x10, 0xF0, 0xF0, 0x80,
    0xF0, 0x90, 0xF0, 0xF0, 0x10, 0x20, 0x40, 0x40, 0xF0, 0x90, 0xF0, 0x90, 0xF0, 0xF0, 0x90, 0xF0,
    0x10, 0xF0, 0xF0, 0x90, 0xF0, 0x90, 0x90, 0xE0, 0x90, 0xE0, 0x90, 0xE0, 0xF0, 0x80, 0x80, 0x80,
    0xF0, 0xE0, 0x90, 0x90, 0x90, 0xE0, 0xF0, 0x80, 0xF0, 0x80, 0xF0, 0xF0, 0x80, 0xF0, 0x80, 0x80,
];

/// Behaviours that differ between CHIP-8 interpreters. The defaults are the COSMAC VIP's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quirks {
    /// 8xy1, 8xy2, 8xy3 reset VF to 0.
    pub vf_reset: bool,
    /// Fx55 and Fx65 leave I pointing after the last register.
    pub memory_increment: bool,
    /// Dxyn waits for the next frame (one sprite per frame).
    pub display_wait: bool,
    /// Sprites are cut off at the screen's edges instead of wrapping.
    pub clipping: bool,
    /// 8xy6 and 8xyE shift VY into VX (rather than shifting VX in place).
    pub shift_uses_vy: bool,
    /// Bnnn jumps to nnn + V0 (rather than xnn + VX).
    pub jump_v0: bool,
}

impl Default for Quirks {
    fn default() -> Self {
        Quirks {
            vf_reset: true,
            memory_increment: true,
            display_wait: true,
            clipping: true,
            shift_uses_vy: true,
            jump_v0: true,
        }
    }
}

impl Quirks {
    pub fn to_bits(self) -> u32 {
        [
            self.vf_reset,
            self.memory_increment,
            self.display_wait,
            self.clipping,
            self.shift_uses_vy,
            self.jump_v0,
        ]
        .iter()
        .enumerate()
        .map(|(i, &b)| (b as u32) << i)
        .sum()
    }
    pub fn from_bits(b: u32) -> Self {
        let on = |i: u32| b & (1 << i) != 0;
        Quirks {
            vf_reset: on(0),
            memory_increment: on(1),
            display_wait: on(2),
            clipping: on(3),
            shift_uses_vy: on(4),
            jump_v0: on(5),
        }
    }
}

/// Which instruction last changed a pixel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drawn {
    /// Step number (instructions executed since the start), 0 = never drawn.
    pub step: u64,
    pub frame: u64,
    pub pc: u16,
    pub opcode: u16,
    /// The sprite's address (I) and the row of it that covers this pixel.
    pub sprite: u16,
    pub row: u8,
}

#[derive(Clone)]
pub struct Chip8 {
    pub mem: [u8; MEM],
    pub v: [u8; 16],
    pub i: u16,
    pub pc: u16,
    pub stack: Vec<u16>,
    pub delay: u8,
    pub sound: u8,
    pub display: [u8; W * H],
    pub keys: [bool; 16],
    pub quirks: Quirks,
    /// Instructions run per 60 Hz frame.
    pub ipf: u32,
    pub frame: u64,
    pub steps: u64,
    /// Fx0A: the key pressed while waiting (the VIP waits for its release).
    key_down: Option<u8>,
    /// Display wait: a sprite was drawn this frame.
    drew: bool,
    rng: u32,
    pub drawn: Vec<Drawn>,
    /// Set when the program does something CHIP-8 cannot (the machine stops).
    pub error: Option<String>,
    /// The last memory bytes read or written (address, length, write).
    pub last_mem: Option<(u16, u16, bool)>,
}

impl Default for Chip8 {
    fn default() -> Self {
        Self::new(Quirks::default())
    }
}

impl Chip8 {
    pub fn new(quirks: Quirks) -> Self {
        let mut mem = [0u8; MEM];
        mem[FONT_AT as usize..FONT_AT as usize + FONT.len()].copy_from_slice(&FONT);
        Chip8 {
            mem,
            v: [0; 16],
            i: 0,
            pc: START,
            stack: Vec::with_capacity(16),
            delay: 0,
            sound: 0,
            display: [0; W * H],
            keys: [false; 16],
            quirks,
            ipf: 15,
            frame: 0,
            steps: 0,
            key_down: None,
            drew: false,
            rng: 0x2545_f491,
            drawn: vec![Drawn::default(); W * H],
            error: None,
            last_mem: None,
        }
    }

    /// Loads a program at 0x200. Fails if it doesn't fit.
    pub fn load(&mut self, rom: &[u8]) -> Result<(), String> {
        let room = MEM - START as usize;
        if rom.len() > room {
            return Err(format!(
                "the program is {} bytes, but only {room} fit after 0x200",
                rom.len()
            ));
        }
        self.mem[START as usize..START as usize + rom.len()].copy_from_slice(rom);
        Ok(())
    }

    fn random(&mut self) -> u8 {
        // xorshift32: deterministic, so a run replays exactly.
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 24) as u8
    }

    pub fn opcode_at(&self, addr: u16) -> u16 {
        let a = addr as usize % MEM;
        ((self.mem[a] as u16) << 8) | self.mem[(a + 1) % MEM] as u16
    }

    fn fail(&mut self, msg: String) {
        self.error = Some(msg);
    }

    /// Runs one instruction. Returns false if the machine has stopped (error),
    /// or if it is waiting for the next frame (display wait) or a key.
    pub fn step(&mut self) -> bool {
        if self.error.is_some() {
            return false;
        }
        if self.pc as usize >= MEM - 1 {
            self.fail(format!(
                "the program counter ran off the end of memory (0x{:03X})",
                self.pc
            ));
            return false;
        }
        let pc = self.pc;
        let op = self.opcode_at(pc);
        self.pc = pc + 2;
        self.last_mem = None;
        let x = ((op >> 8) & 0xF) as usize;
        let y = ((op >> 4) & 0xF) as usize;
        let n = (op & 0xF) as u8;
        let nn = (op & 0xFF) as u8;
        let nnn = op & 0xFFF;
        let mut waiting = false;
        match op >> 12 {
            0x0 => match op {
                0x00E0 => {
                    self.display = [0; W * H];
                }
                0x00EE => match self.stack.pop() {
                    Some(r) => self.pc = r,
                    None => self.fail(format!("00EE at 0x{pc:03X}: return with an empty stack")),
                },
                _ => self.fail(format!(
                    "0{nnn:03X} at 0x{pc:03X}: machine-code calls (0nnn) are not supported"
                )),
            },
            0x1 => {
                self.pc = nnn;
            }
            0x2 => {
                if self.stack.len() == 16 {
                    self.fail(format!(
                        "2{nnn:03X} at 0x{pc:03X}: the stack is full (16 calls deep)"
                    ));
                } else {
                    self.stack.push(self.pc);
                    self.pc = nnn;
                }
            }
            0x3 => {
                if self.v[x] == nn {
                    self.pc += 2;
                }
            }
            0x4 => {
                if self.v[x] != nn {
                    self.pc += 2;
                }
            }
            0x5 if n == 0 => {
                if self.v[x] == self.v[y] {
                    self.pc += 2;
                }
            }
            0x6 => self.v[x] = nn,
            0x7 => self.v[x] = self.v[x].wrapping_add(nn),
            0x8 => self.alu(x, y, n, pc, op),
            0x9 if n == 0 => {
                if self.v[x] != self.v[y] {
                    self.pc += 2;
                }
            }
            0xA => self.i = nnn,
            0xB => {
                let base = if self.quirks.jump_v0 {
                    self.v[0]
                } else {
                    self.v[x]
                };
                self.pc = (nnn + base as u16) & 0xFFF;
            }
            0xC => self.v[x] = self.random() & nn,
            0xD => {
                if self.quirks.display_wait && self.drew {
                    // One sprite per frame: run this instruction again next frame.
                    self.pc = pc;
                    return false;
                }
                self.draw(x, y, n, pc, op);
                self.drew = true;
                waiting = self.quirks.display_wait;
            }
            0xE if nn == 0x9E => {
                if self.keys[(self.v[x] & 0xF) as usize] {
                    self.pc += 2;
                }
            }
            0xE if nn == 0xA1 => {
                if !self.keys[(self.v[x] & 0xF) as usize] {
                    self.pc += 2;
                }
            }
            0xF => {
                match nn {
                    0x07 => self.v[x] = self.delay,
                    0x0A => {
                        // Wait for a key to be pressed and released (as the VIP does).
                        match self.key_down {
                            None => {
                                if let Some(k) = self.keys.iter().position(|&d| d) {
                                    self.key_down = Some(k as u8);
                                }
                                self.pc = pc;
                                waiting = true;
                            }
                            Some(k) if self.keys[k as usize] => {
                                self.pc = pc;
                                waiting = true;
                            }
                            Some(k) => {
                                self.v[x] = k;
                                self.key_down = None;
                            }
                        }
                    }
                    0x15 => self.delay = self.v[x],
                    0x18 => self.sound = self.v[x],
                    0x1E => self.i = (self.i + self.v[x] as u16) & 0xFFF,
                    0x29 => self.i = FONT_AT + (self.v[x] & 0xF) as u16 * 5,
                    0x33 => {
                        let v = self.v[x];
                        let i = self.i as usize;
                        if i + 2 >= MEM {
                            self.fail(format!("F{x:X}33 at 0x{pc:03X}: I (0x{i:03X}) points past the end of memory"));
                        } else {
                            self.mem[i] = v / 100;
                            self.mem[i + 1] = v / 10 % 10;
                            self.mem[i + 2] = v % 10;
                            self.last_mem = Some((self.i, 3, true));
                        }
                    }
                    0x55 | 0x65 => {
                        let i = self.i as usize;
                        if i + x >= MEM {
                            self.fail(format!("{op:04X} at 0x{pc:03X}: I (0x{i:03X}) points past the end of memory"));
                        } else {
                            for r in 0..=x {
                                if nn == 0x55 {
                                    self.mem[i + r] = self.v[r];
                                } else {
                                    self.v[r] = self.mem[i + r];
                                }
                            }
                            self.last_mem = Some((self.i, x as u16 + 1, nn == 0x55));
                            if self.quirks.memory_increment {
                                self.i = (self.i + x as u16 + 1) & 0xFFF;
                            }
                        }
                    }
                    _ => self.fail(format!(
                        "{op:04X} at 0x{pc:03X} is not a CHIP-8 instruction"
                    )),
                }
            }
            _ => self.fail(format!(
                "{op:04X} at 0x{pc:03X} is not a CHIP-8 instruction"
            )),
        }
        if self.error.is_some() {
            self.pc = pc;
            return false;
        }
        if !waiting || op >> 12 == 0xD {
            self.steps += 1;
        }
        !waiting
    }

    fn alu(&mut self, x: usize, y: usize, n: u8, pc: u16, op: u16) {
        let (vx, vy) = (self.v[x], self.v[y]);
        let flag: Option<u8>;
        match n {
            0x0 => {
                self.v[x] = vy;
                flag = None;
            }
            0x1..=0x3 => {
                self.v[x] = match n {
                    1 => vx | vy,
                    2 => vx & vy,
                    _ => vx ^ vy,
                };
                flag = if self.quirks.vf_reset { Some(0) } else { None };
            }
            0x4 => {
                let (r, c) = vx.overflowing_add(vy);
                self.v[x] = r;
                flag = Some(c as u8);
            }
            0x5 => {
                self.v[x] = vx.wrapping_sub(vy);
                flag = Some((vx >= vy) as u8);
            }
            0x7 => {
                self.v[x] = vy.wrapping_sub(vx);
                flag = Some((vy >= vx) as u8);
            }
            0x6 => {
                let s = if self.quirks.shift_uses_vy { vy } else { vx };
                self.v[x] = s >> 1;
                flag = Some(s & 1);
            }
            0xE => {
                let s = if self.quirks.shift_uses_vy { vy } else { vx };
                self.v[x] = s << 1;
                flag = Some(s >> 7);
            }
            _ => {
                self.fail(format!(
                    "{op:04X} at 0x{pc:03X} is not a CHIP-8 instruction"
                ));
                return;
            }
        }
        // VF is written last, so it wins when x is F.
        if let Some(f) = flag {
            self.v[0xF] = f;
        }
    }

    fn draw(&mut self, x: usize, y: usize, n: u8, pc: u16, op: u16) {
        // The start position wraps; the sprite itself is clipped (or wraps without the quirk).
        let x0 = self.v[x] as usize % W;
        let y0 = self.v[y] as usize % H;
        self.v[0xF] = 0;
        let i = self.i as usize;
        self.last_mem = Some((self.i, n as u16, false));
        for row in 0..n as usize {
            let mut py = y0 + row;
            if py >= H {
                if self.quirks.clipping {
                    break;
                }
                py %= H;
            }
            let bits = self.mem[(i + row) % MEM];
            for col in 0..8 {
                if bits & (0x80 >> col) == 0 {
                    continue;
                }
                let mut px = x0 + col;
                if px >= W {
                    if self.quirks.clipping {
                        break;
                    }
                    px %= W;
                }
                let at = py * W + px;
                if self.display[at] == 1 {
                    self.v[0xF] = 1;
                }
                self.display[at] ^= 1;
                self.drawn[at] = Drawn {
                    step: self.steps + 1,
                    frame: self.frame,
                    pc,
                    opcode: op,
                    sprite: self.i,
                    row: row as u8,
                };
            }
        }
    }

    /// Runs one 60 Hz frame: the timers tick, then up to `ipf` instructions run.
    pub fn run_frame(&mut self) {
        if self.error.is_some() {
            return;
        }
        self.frame += 1;
        self.drew = false;
        self.delay = self.delay.saturating_sub(1);
        self.sound = self.sound.saturating_sub(1);
        for _ in 0..self.ipf {
            if !self.step() {
                break;
            }
        }
    }

    /// The display as text: '#' for lit pixels (for tests and the CLI).
    pub fn screen_text(&self) -> String {
        let mut s = String::with_capacity((W + 1) * H);
        for y in 0..H {
            for x in 0..W {
                s.push(if self.display[y * W + x] == 1 {
                    '#'
                } else {
                    '.'
                });
            }
            s.push('\n');
        }
        s
    }
}

/// A machine with its history, for stepping forwards and backwards.
pub struct Session {
    pub m: Chip8,
    pub rom: Vec<u8>,
    history: VecDeque<Chip8>,
}

impl Session {
    pub fn new(rom: &[u8], quirks: Quirks) -> Result<Session, String> {
        let mut m = Chip8::new(quirks);
        m.load(rom)?;
        Ok(Session {
            m,
            rom: rom.to_vec(),
            history: VecDeque::new(),
        })
    }

    fn remember(&mut self) {
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(self.m.clone());
    }

    pub fn frames(&mut self, n: u32) {
        for _ in 0..n {
            if self.m.error.is_some() {
                break;
            }
            self.remember();
            self.m.run_frame();
        }
    }

    /// One instruction, starting a new frame first if this one's budget is used.
    pub fn step(&mut self) {
        if self.m.error.is_some() {
            return;
        }
        self.remember();
        let before = self.m.steps;
        if !self.m.step() && self.m.error.is_none() && self.m.steps == before {
            // Waiting (display wait or a key): move to the next frame.
            self.m.frame += 1;
            self.m.drew = false;
            self.m.delay = self.m.delay.saturating_sub(1);
            self.m.sound = self.m.sound.saturating_sub(1);
        }
    }

    /// Goes back `n` remembered states (frames or single steps).
    pub fn back(&mut self, n: usize) -> usize {
        let mut gone = 0;
        while gone < n {
            match self.history.pop_back() {
                Some(prev) => {
                    let keys = self.m.keys;
                    self.m = prev;
                    self.m.keys = keys;
                    gone += 1;
                }
                None => break,
            }
        }
        gone
    }

    pub fn can_go_back(&self) -> usize {
        self.history.len()
    }

    pub fn reset(&mut self) {
        let q = self.m.quirks;
        let ipf = self.m.ipf;
        let mut m = Chip8::new(q);
        m.ipf = ipf;
        m.load(&self.rom).expect("it loaded before");
        self.m = m;
        self.history.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(prog: &[u16], steps: usize) -> Chip8 {
        let rom: Vec<u8> = prog.iter().flat_map(|w| w.to_be_bytes()).collect();
        let mut m = Chip8::default();
        m.load(&rom).unwrap();
        m.quirks.display_wait = false;
        for _ in 0..steps {
            m.step();
        }
        m
    }

    #[test]
    fn arithmetic_and_flags() {
        // V0 = 200, V1 = 100, V0 += V1 (carry), V2 = 5, V2 -= V3 (borrow).
        let m = run(&[0x60C8, 0x6164, 0x8014, 0x6205, 0x6307, 0x8235], 6);
        assert_eq!(m.v[0], 44);
        assert_eq!(m.v[2], 254);
        assert_eq!(m.v[0xF], 0);
        let m = run(&[0x60C8, 0x6164, 0x8014], 3);
        assert_eq!(m.v[0xF], 1);
    }

    #[test]
    fn flag_register_as_operand_ends_with_the_flag() {
        // VF = 255, VF += 1: the result is lost to the carry flag.
        let m = run(&[0x6FFF, 0x6101, 0x8F14], 3);
        assert_eq!(m.v[0xF], 1);
    }

    #[test]
    fn quirks_follow_the_vip() {
        // 8xy6 shifts VY into VX; 8xy1 clears VF.
        let m = run(&[0x6003, 0x6105, 0x8016], 3);
        assert_eq!((m.v[0], m.v[0xF]), (2, 1));
        let m = run(&[0x6F05, 0x6001, 0x8011], 3);
        assert_eq!(m.v[0xF], 0);
        // Fx55 moves I past the registers.
        let m = run(&[0xA300, 0x6201, 0xF255], 3);
        assert_eq!(m.i, 0x303);
    }

    #[test]
    fn draws_with_collision_and_clipping() {
        // Draw the font's 0 at (62, 0): clipped at the right edge; draw again: erased, VF = 1.
        let mut m = run(&[0x603E, 0x6100, 0xF029, 0xD015, 0xD015], 4);
        assert_eq!(m.display[62], 1);
        assert_eq!(m.display[63], 1);
        assert_eq!(m.drawn[62].pc, 0x206);
        m.step();
        assert_eq!(m.display[62], 0);
        assert_eq!(m.v[0xF], 1);
    }

    #[test]
    fn calls_returns_and_errors() {
        let m = run(&[0x2206, 0x0000, 0x0000, 0x6007, 0x00EE], 3);
        assert_eq!((m.pc, m.v[0]), (0x202, 7));
        let m = run(&[0x00EE], 1);
        assert!(m.error.as_deref().unwrap().contains("empty stack"));
        let m = run(&[0x5121], 1);
        assert!(m
            .error
            .as_deref()
            .unwrap()
            .contains("is not a CHIP-8 instruction"));
    }

    #[test]
    fn waits_for_a_key_press_and_release() {
        let mut m = run(&[0xF30A, 0x1202], 3);
        assert_eq!(m.pc, 0x200);
        m.keys[7] = true;
        m.step();
        m.step();
        assert_eq!(m.pc, 0x200, "still held");
        m.keys[7] = false;
        m.step();
        assert_eq!((m.pc, m.v[3]), (0x202, 7));
    }

    #[test]
    fn sessions_rewind_exactly() {
        let rom: Vec<u8> = [0x7001u16, 0x1200]
            .iter()
            .flat_map(|w| w.to_be_bytes())
            .collect();
        let mut s = Session::new(&rom, Quirks::default()).unwrap();
        s.frames(10);
        let v = s.m.v[0];
        s.frames(5);
        assert_eq!(s.back(5), 5);
        assert_eq!(s.m.v[0], v);
    }
}

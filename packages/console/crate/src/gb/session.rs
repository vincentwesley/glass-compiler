//! A Game Boy with its history, for stepping forwards and backwards.
//!
//! A snapshot is taken at the start of every frame (the ROM is shared, so it
//! costs about 50 KiB). Going back one instruction restores the frame's
//! snapshot and replays the instructions before it: the machine is
//! deterministic, so the replay is exact.

use std::collections::VecDeque;

use super::GameBoy;

/// Five seconds of frames.
pub const HISTORY: usize = 300;

pub struct Session {
    pub gb: GameBoy,
    rom: Vec<u8>,
    /// (snapshot at the start of a frame, instructions executed by then).
    history: VecDeque<GameBoy>,
    /// Where each recent step started (instructions executed, M-cycles), so
    /// going back returns to exactly that place, mid-HALT too.
    undo: Vec<(u64, u64)>,
}

impl Session {
    pub fn new(rom: Vec<u8>) -> Result<Session, String> {
        Ok(Session {
            gb: GameBoy::new(rom.clone())?,
            rom,
            history: VecDeque::new(),
            undo: Vec::new(),
        })
    }

    fn snapshot(&self) -> GameBoy {
        let mut s = self.gb.clone();
        // Where each pixel came from is only kept for the live machine.
        s.ppu.origin = Vec::new();
        s.apu.samples = Vec::new();
        s
    }

    fn restore(&mut self, snap: GameBoy) {
        let buttons = self.gb.buttons;
        let muted = self.gb.apu.muted;
        let origin = std::mem::take(&mut self.gb.ppu.origin);
        self.gb = snap;
        self.gb.ppu.origin = origin;
        self.gb.ppu.origin.fill(super::ppu::Origin {
            layer: 4,
            ..Default::default()
        });
        self.gb.buttons = buttons;
        self.gb.apu.muted = muted;
    }

    pub fn frames(&mut self, n: u32) {
        for _ in 0..n {
            if self.history.len() == HISTORY {
                self.history.pop_front();
            }
            self.history.push_back(self.snapshot());
            self.undo.clear();
            self.gb.run_frame();
        }
    }

    pub fn step(&mut self) {
        // A step that starts a new frame records it, so going back can find it.
        let frame = self.gb.ppu.frames;
        if self.history.back().is_none_or(|h| h.ppu.frames != frame) {
            if self.history.len() == HISTORY {
                self.history.pop_front();
            }
            self.history.push_back(self.snapshot());
        }
        // One instruction: the cycles of HALT and of taking an interrupt
        // before it run too (a frame's worth at most).
        let (steps, cycles) = (self.gb.steps, self.gb.cycles);
        if self.undo.len() == 1000 {
            self.undo.remove(0);
        }
        self.undo.push((steps, cycles));
        while self.gb.steps == steps && self.gb.locked.is_none() && self.gb.cycles - cycles < 17_556
        {
            self.gb.step();
        }
    }

    /// Goes back one instruction (replaying from the frame's snapshot). False if there is no history.
    pub fn back_step(&mut self) -> bool {
        // Back to where the last step started, or else to just after the
        // instruction before the last.
        let (target, at) = self
            .undo
            .pop()
            .unwrap_or((self.gb.steps.saturating_sub(1), 0));
        while let Some(snap) = self.history.back() {
            if snap.steps <= target && (at == 0 || snap.cycles <= at) {
                let snap = snap.clone();
                self.restore(snap);
                while self.gb.steps < target || (self.gb.steps == target && self.gb.cycles < at) {
                    self.gb.step();
                }
                return true;
            }
            self.history.pop_back();
        }
        false
    }

    /// Goes back `n` frames; returns how many it went.
    pub fn back_frames(&mut self, n: usize) -> usize {
        self.undo.clear();
        let mut gone = 0;
        while gone < n {
            match self.history.pop_back() {
                Some(snap) => {
                    self.restore(snap);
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
        let buttons = self.gb.buttons;
        self.gb = GameBoy::new(self.rom.clone()).expect("it loaded before");
        self.gb.buttons = buttons;
        self.history.clear();
        self.undo.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_back_exactly() {
        // A loop: INC A; JR -3.
        let mut rom = vec![0u8; 0x8000];
        rom[0x100..0x103].copy_from_slice(&[0x3C, 0x18, 0xFD]);
        let mut s = Session::new(rom).unwrap();
        s.frames(3);
        for _ in 0..5 {
            s.step();
        }
        let (a, pc, steps, cycles) = (s.gb.r.a, s.gb.r.pc, s.gb.steps, s.gb.cycles);
        s.step();
        assert!(s.back_step());
        assert_eq!(
            (s.gb.r.a, s.gb.r.pc, s.gb.steps, s.gb.cycles),
            (a, pc, steps, cycles)
        );
        assert_eq!(s.back_frames(2), 2);
    }

    #[test]
    fn a_step_runs_one_instruction_through_halt_and_back() {
        // EI; HALT; JR back to HALT, woken each frame by V-blank (RETI at 0x40).
        let mut rom = vec![0u8; 0x8000];
        rom[0x40] = 0xD9;
        rom[0x100..0x108].copy_from_slice(&[0x3E, 0x01, 0xE0, 0xFF, 0xFB, 0x76, 0x18, 0xFD]);
        let mut s = Session::new(rom).unwrap();
        s.frames(2);
        for _ in 0..3 {
            let before = (s.gb.r.pc, s.gb.steps, s.gb.cycles);
            s.step();
            assert_eq!(s.gb.steps, before.1 + 1);
            assert!(s.back_step());
            assert_eq!((s.gb.r.pc, s.gb.steps, s.gb.cycles), before);
            s.step();
        }
    }
}

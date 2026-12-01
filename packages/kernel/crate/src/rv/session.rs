//! A machine with its history, for the page: stepping forwards and backwards,
//! breakpoints, keyboard input and a log of every trap.
//!
//! A snapshot of the whole machine is kept every `EVERY` ticks (with 1 MiB of
//! RAM, 32 of them cost 32 MiB). Going back
//! restores the snapshot before the target and replays from there, feeding
//! keyboard input at the ticks it first arrived: the machine is deterministic,
//! so the replay is exact.

use std::collections::VecDeque;

use super::{Machine, TrapInfo};
use crate::elf::Elf;

pub const EVERY: u64 = 20_000;
pub const SNAPSHOTS: usize = 32;
pub const TRAP_LOG: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stop {
    /// Ran every step asked for.
    Done,
    /// Reached a breakpoint (before running the instruction there).
    Breakpoint,
    /// The program switched the machine off, or wrote its result to riscv-tests' `tohost`.
    Off,
    /// Waiting for an interrupt that can never come (no timer set): it needs input.
    Idle,
}

pub struct Session {
    pub m: Machine,
    boot: Machine,
    history: VecDeque<Machine>,
    /// Every key typed, with the tick it arrived at.
    input: Vec<(u64, u8)>,
    pub traps: VecDeque<TrapInfo>,
    pub breakpoints: Vec<u32>,
}

impl Session {
    pub fn new(elf: &[u8], ram: usize) -> Result<Session, String> {
        let e = Elf::parse(elf)?;
        let mut m = Machine::new(ram);
        m.load_elf(&e)?;
        Ok(Session {
            boot: m.clone(),
            m,
            history: VecDeque::new(),
            input: Vec::new(),
            traps: VecDeque::new(),
            breakpoints: Vec::new(),
        })
    }

    fn tick(&mut self) {
        if self.m.ticks.is_multiple_of(EVERY)
            && self.history.back().is_none_or(|h| h.ticks != self.m.ticks)
        {
            if self.history.len() == SNAPSHOTS {
                self.history.pop_front();
            }
            self.history.push_back(self.m.clone());
        }
        let before = self.m.last_trap.as_ref().map(|t| t.tick);
        self.m.step();
        if let Some(t) = &self.m.last_trap {
            if Some(t.tick) != before {
                if self.traps.len() == TRAP_LOG {
                    self.traps.pop_front();
                }
                self.traps.push_back(t.clone());
            }
        }
    }

    pub fn finished(&self) -> bool {
        self.m.powered_off.is_some() || self.m.tohost != 0
    }

    /// Runs up to `n` steps, stopping at a breakpoint (unless it is the very
    /// first instruction), when the machine is off, or when it waits forever.
    pub fn run(&mut self, n: u32) -> Stop {
        for k in 0..n {
            if self.finished() {
                return Stop::Off;
            }
            if k > 0 && !self.m.wfi && self.breakpoints.contains(&self.m.pc) {
                return Stop::Breakpoint;
            }
            if self.m.wfi
                && self.m.mtimecmp == u64::MAX
                && self.m.uart_in.is_empty()
                && self.m.mip() & self.m.mie == 0
            {
                return Stop::Idle;
            }
            self.tick();
        }
        if self.finished() {
            Stop::Off
        } else {
            Stop::Done
        }
    }

    /// Types a byte on the UART.
    pub fn key(&mut self, b: u8) {
        self.input.push((self.m.ticks, b));
        self.m.uart_in.push_back(b);
        self.m.wfi = false;
    }

    /// Goes back to tick `target` (replaying from the last snapshot before it).
    fn rewind_to(&mut self, target: u64) -> bool {
        while self.history.back().is_some_and(|s| s.ticks > target) {
            self.history.pop_back();
        }
        self.m = match self.history.back() {
            Some(s) => s.clone(),
            None if self.boot.ticks <= target => self.boot.clone(),
            None => return false,
        };
        // Replay, feeding the keys typed in this stretch at the ticks they arrived.
        while self.m.ticks < target && !self.finished() {
            let t = self.m.ticks;
            for &(_, b) in self.input.iter().filter(|(at, _)| *at == t) {
                self.m.uart_in.push_back(b);
                self.m.wfi = false;
            }
            self.m.step();
        }
        self.input.retain(|(at, _)| *at < target);
        self.traps.retain(|t| t.tick <= target);
        true
    }

    /// Goes back `n` ticks; false if there is no history that far.
    pub fn back(&mut self, n: u64) -> bool {
        if self.m.ticks == 0 {
            return false;
        }
        self.rewind_to(self.m.ticks.saturating_sub(n))
    }

    /// The earliest tick the session can go back to.
    pub fn oldest(&self) -> u64 {
        if self.history.len() < SNAPSHOTS {
            self.boot.ticks
        } else {
            self.history.front().map_or(self.boot.ticks, |s| s.ticks)
        }
    }

    pub fn reset(&mut self) {
        self.m = self.boot.clone();
        self.history.clear();
        self.input.clear();
        self.traps.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(words: &[u32]) -> Session {
        let e = crate::elf::tests::elf_with(
            0x8000_0000,
            &words
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .collect::<Vec<_>>(),
        );
        Session::new(&e, 1 << 16).unwrap()
    }

    #[test]
    fn goes_back_exactly_across_snapshots() {
        // addi x1, x1, 1; j -4
        let mut s = program(&[0x00108093, 0xFFDFF06F]);
        assert_eq!(s.run(50_122), Stop::Done);
        let before = (s.m.x[1], s.m.pc);
        s.run(1);
        let x1 = s.m.x[1];
        s.run(30_000);
        assert!(s.back(30_000));
        assert_eq!((s.m.ticks, s.m.x[1]), (50_123, x1));
        assert!(s.back(1));
        assert_eq!((s.m.x[1], s.m.pc), before);
    }

    #[test]
    fn breakpoints_stop_before_the_instruction() {
        let mut s = program(&[0x00108093, 0x00108093, 0xFF9FF06F]);
        s.breakpoints = vec![0x8000_0004];
        assert_eq!(s.run(100), Stop::Breakpoint);
        assert_eq!((s.m.pc, s.m.x[1]), (0x8000_0004, 1));
    }
}

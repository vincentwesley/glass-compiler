//! Glass OS, headless: boots the kernel with its disk and talks to its shell
//! through the UART, as a person at the page would. The known-answer tests and
//! the CLI's `os` command use it.

use crate::elf::Elf;
use crate::rv::Machine;

/// RAM for Glass OS (the kernel's memlayout.h says the same).
pub const RAM: usize = 16 << 20;

pub struct Os {
    pub m: Machine,
    /// Where the output not yet returned by `until` starts.
    seen: usize,
}

impl Os {
    pub fn boot(kernel: &[u8], disk: Vec<u8>) -> Result<Os, String> {
        let mut m = Machine::new(RAM);
        m.load_elf(&Elf::parse(kernel)?)?;
        m.set_disk(crate::mkfs::expand(disk)?);
        Ok(Os { m, seen: 0 })
    }

    /// Runs until the output since the last call ends with `end`, the machine
    /// powers off, or `max` steps pass; returns that output.
    pub fn until(&mut self, end: &str, max: u64) -> Result<String, String> {
        let mut n = 0;
        while n < max && self.m.powered_off.is_none() {
            // Check every so often, not every step.
            for _ in 0..1000 {
                self.m.step();
            }
            n += 1000;
            if self.m.uart_out[self.seen..].ends_with(end.as_bytes()) {
                break;
            }
        }
        let out = String::from_utf8_lossy(&self.m.uart_out[self.seen..]).into_owned();
        self.seen = self.m.uart_out.len();
        if out.ends_with(end) || self.m.powered_off.is_some() {
            Ok(out)
        } else {
            Err(format!(
                "no {end:?} after {max} steps; the output was:\n{out}"
            ))
        }
    }

    /// Types a line at the shell and returns what it printed before the next prompt
    /// (without the echoed line and the prompt).
    pub fn command(&mut self, line: &str, max: u64) -> Result<String, String> {
        self.m.uart_in.extend(line.bytes().chain(*b"\n"));
        let out = self.until("$ ", max)?;
        let out = out.strip_prefix(&format!("{line}\n")).unwrap_or(&out);
        Ok(out.strip_suffix("$ ").unwrap_or(out).to_string())
    }
}

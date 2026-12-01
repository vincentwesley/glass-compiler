//! `glass-kernel run <elf> [--max N]`: runs a RISC-V program on the Glass
//! Kernel machine until it writes `tohost` (riscv-tests), switches the machine
//! off, or reaches the step limit, and reports the result as one line of JSON.
//! Set GLASS_KERNEL_TRACE to print every trap.

use glass_kernel::{elf::Elf, json, rv::Machine};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 || args[1] != "run" {
        eprintln!("usage: glass-kernel run <elf> [--max STEPS]");
        std::process::exit(2);
    }
    let max: u64 = args
        .iter()
        .position(|a| a == "--max")
        .and_then(|k| args.get(k + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(10_000_000);
    let bytes = std::fs::read(&args[2]).unwrap_or_else(|e| {
        eprintln!("{}: {e}", args[2]);
        std::process::exit(2);
    });
    let elf = Elf::parse(&bytes).unwrap_or_else(|e| {
        eprintln!("{}: {e}", args[2]);
        std::process::exit(2);
    });
    let mut m = Machine::new(32 << 20);
    if let Err(e) = m.load_elf(&elf) {
        eprintln!("{e}");
        std::process::exit(2);
    }
    let mut n = 0u64;
    let trace = std::env::var_os("GLASS_KERNEL_TRACE").is_some();
    let mut last = None;
    while n < max && m.tohost == 0 && m.powered_off.is_none() {
        m.step();
        n += 1;
        if trace && m.last_trap != last {
            last = m.last_trap.clone();
            if let Some(t) = &last {
                eprintln!(
                    "trap cause={:#x} tval={:#010x} pc={:#010x} {}->{} tick={}",
                    t.cause, t.tval, t.pc, t.from, t.to, t.tick
                );
            }
        }
    }
    let status = match m.tohost {
        0 => match m.powered_off {
            Some(0) => "off".to_string(),
            Some(code) => format!("off {code}"),
            None => "timeout".to_string(),
        },
        1 => "pass".to_string(),
        t => format!("fail {}", t >> 1),
    };
    println!(
        "{{\"status\":{},\"steps\":{},\"instret\":{},\"uart\":{}}}",
        json::string(&status),
        n,
        m.steps,
        json::string(&m.uart_text())
    );
    std::process::exit(if m.tohost == 1 || m.powered_off == Some(0) {
        0
    } else {
        1
    });
}

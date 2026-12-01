//! `glass-kernel run <elf> [--max N]`: runs a RISC-V program on the Glass
//! Kernel machine until it writes `tohost` (riscv-tests), switches the machine
//! off, or reaches the step limit, and reports the result as one line of JSON.
//! Set GLASS_KERNEL_TRACE to print every trap.
//!
//! `glass-kernel mkfs <image> <file>...`: builds a Glass OS disk image.
//! `glass-kernel os <kernel> <image> [command]...`: boots Glass OS, types each
//! command at its shell and prints the whole console.

use glass_kernel::{elf::Elf, json, mkfs, os::Os, rv::Machine};

fn die(msg: impl std::fmt::Display) -> ! {
    eprintln!("{msg}");
    std::process::exit(2);
}

fn read(path: &str) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|e| die(format!("{path}: {e}")))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("mkfs") if args.len() >= 3 => {
            let files: Vec<(String, Vec<u8>)> = args[3..]
                .iter()
                .map(|p| {
                    let name = std::path::Path::new(p).file_name().unwrap().to_string_lossy().into_owned();
                    (name, read(p))
                })
                .collect();
            let img = mkfs::mkfs(&files, 2048).unwrap_or_else(|e| die(e));
            std::fs::write(&args[2], img).unwrap_or_else(|e| die(e));
            return;
        }
        Some("os") if args.len() >= 4 => {
            let mut os = Os::boot(&read(&args[2]), read(&args[3])).unwrap_or_else(|e| die(e));
            let mut out = os.until("$ ", 50_000_000).unwrap_or_else(|e| die(e));
            for c in &args[4..] {
                out += c;
                out += "\n";
                out += &os.command(c, 2_000_000_000).unwrap_or_else(|e| die(e));
                if os.m.powered_off.is_some() {
                    break;
                }
                out += "$ ";
            }
            print!("{out}");
            eprintln!("({} steps)", os.m.steps);
            return;
        }
        Some("run") if args.len() >= 3 => {}
        _ => die("usage: glass-kernel run <elf> [--max STEPS] | mkfs <image> <file>... | os <kernel> <image> [command]..."),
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

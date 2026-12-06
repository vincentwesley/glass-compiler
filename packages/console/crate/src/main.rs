//! `glass-console chip8 <rom.ch8> [--frames N] [--poke ADDR=VALUE]… [--press KEY@FRAME-FRAME]… [--quirks BITS]`
//!
//! Runs a CHIP-8 program headless and prints the screen as text ('#' lit), then
//! a status line and the buzzer frame by frame. Used to grade the machine with Timendus's test suite
//! (packages/console/scripts/grade-chip8.mjs).

use std::process::ExitCode;

use glass_console::chip8::{Quirks, Session};

fn num(s: &str) -> Option<u32> {
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("gb") && args.len() >= 2 {
        return gb_main(&args);
    }
    if args.first().map(String::as_str) != Some("chip8") || args.len() < 2 {
        eprintln!("usage: glass-console chip8 <rom.ch8> [--frames N] [--poke ADDR=VALUE] [--press KEY@FROM-TO] [--quirks BITS]");
        return ExitCode::from(2);
    }
    let rom = match std::fs::read(&args[1]) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}: {e}", args[1]);
            return ExitCode::from(2);
        }
    };
    let mut frames = 600u32;
    let mut pokes: Vec<(usize, u8)> = vec![];
    let mut presses: Vec<(usize, u32, u32)> = vec![];
    let mut quirks = Quirks::default();
    let mut it = args[2..].iter();
    while let Some(a) = it.next() {
        let val = it.next().map(String::as_str).unwrap_or("");
        match a.as_str() {
            "--frames" => frames = num(val).unwrap_or(frames),
            "--quirks" => quirks = Quirks::from_bits(num(val).unwrap_or(0)),
            "--poke" => {
                if let Some((addr, v)) = val.split_once('=') {
                    pokes.push((num(addr).unwrap_or(0) as usize, num(v).unwrap_or(0) as u8));
                }
            }
            "--press" => {
                // KEY@FROM-TO: key held from frame FROM up to (not including) TO.
                if let Some((k, range)) = val.split_once('@') {
                    if let Some((a, b)) = range.split_once('-') {
                        presses.push((
                            num(k).unwrap_or(0) as usize & 0xF,
                            num(a).unwrap_or(0),
                            num(b).unwrap_or(0),
                        ));
                    }
                }
            }
            _ => {
                eprintln!("unknown option {a}");
                return ExitCode::from(2);
            }
        }
    }
    let mut s = match Session::new(&rom, quirks) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    for (addr, v) in pokes {
        s.m.mem[addr % 4096] = v;
    }
    let mut sounded = 0u32;
    let mut trace = String::with_capacity(frames as usize);
    for f in 0..frames {
        for &(k, a, b) in &presses {
            s.m.keys[k] = f >= a && f < b;
        }
        s.m.run_frame();
        if s.m.sound > 0 {
            sounded += 1;
        }
        trace.push(if s.m.sound > 0 { '1' } else { '0' });
    }
    print!("{}", s.m.screen_text());
    println!(
        "frames={} steps={} pc=0x{:03X} sound_frames={} error={}",
        s.m.frame,
        s.m.steps,
        s.m.pc,
        sounded,
        s.m.error.as_deref().unwrap_or("none")
    );
    // The buzzer, frame by frame ('1' sounding).
    println!("sound={trace}");
    ExitCode::SUCCESS
}

/// `glass-console gb <rom.gb> [--frames N] [--screen | --rgb] [--mooneye] [--dmg | --cgb]`: runs a
/// Game Boy ROM headless until it reports through the serial port (Blargg), hits LD B,B (Mooneye)
/// or runs N frames. Prints the serial output, the registers and the screen: with --screen as
/// shades 0-3 (on the Game Boy Color, colour indices), with --rgb as 15-bit colours in hex.
/// The model is the one the cartridge asks for unless --dmg or --cgb chooses.
fn gb_main(args: &[String]) -> ExitCode {
    use glass_console::gb::{ppu, GameBoy, Model};
    let rom = match std::fs::read(&args[1]) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}: {e}", args[1]);
            return ExitCode::from(2);
        }
    };
    let frames = args
        .iter()
        .position(|a| a == "--frames")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| num(v))
        .unwrap_or(3600);
    let screen = args.iter().any(|a| a == "--screen");
    let rgb = args.iter().any(|a| a == "--rgb");
    let model = if args.iter().any(|a| a == "--dmg") {
        Some(Model::Dmg)
    } else if args.iter().any(|a| a == "--cgb") {
        Some(Model::Cgb)
    } else {
        None
    };
    // Mooneye's tests end with LD B,B; Blargg's print "Passed" or "Failed" (and use LD B,B themselves).
    let mooneye = args.iter().any(|a| a == "--mooneye");
    let made = match model {
        Some(m) => GameBoy::with_model(rom, m),
        None => GameBoy::new(rom),
    };
    let mut gb = match made {
        Ok(g) => g,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    // --press BUTTON@FROM-TO (repeatable): a button held from frame FROM up to TO.
    let names = ["right", "left", "up", "down", "a", "b", "select", "start"];
    let presses: Vec<(u8, u32, u32)> = args
        .windows(2)
        .filter(|w| w[0] == "--press")
        .filter_map(|w| {
            let (k, range) = w[1].split_once('@')?;
            let (a, b) = range.split_once('-')?;
            let bit = names.iter().position(|n| *n == k)?;
            Some((1u8 << bit, num(a)?, num(b)?))
        })
        .collect();
    // --clocks N: run exactly N clocks from power-on (Gambatte's tests stop
    // after 15 frames' time, 1053360 clocks) and report whether the sound
    // changed in the last frame's worth.
    if let Some(end) = args
        .iter()
        .position(|a| a == "--clocks")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| num(v))
    {
        let end = end as u64;
        while gb.clocks < end {
            if gb.clocks + 70_224 >= end && gb.apu.watch.is_none() {
                gb.apu.watch = Some((u32::MAX, u32::MAX));
                gb.apu.varied = false;
            }
            gb.step();
        }
    }
    let frames = if args.iter().any(|a| a == "--clocks") {
        0
    } else {
        frames
    };
    let mut ran = 0;
    for f in 0..frames {
        gb.set_buttons(
            presses
                .iter()
                .filter(|p| (p.1..p.2).contains(&f))
                .fold(0, |b, p| b | p.0),
        );
        gb.run_frame();
        ran += 1;
        let text = gb.serial_text();
        // Blargg's newer tests report in cartridge RAM: DE B0 61 at A001, status at A000 (0x80 while running).
        let ram = &gb.cart.ram;
        let ram_done = ram.len() > 4 && ram[1..4] == [0xDE, 0xB0, 0x61] && ram[0] != 0x80;
        if (mooneye && gb.ld_b_b)
            || text.contains("Passed")
            || text.contains("Failed")
            || ram_done
            || gb.locked.is_some()
        {
            // Let a few more frames draw the final screen.
            for _ in 0..10 {
                gb.run_frame();
            }
            break;
        }
    }
    if screen {
        for y in 0..ppu::LCD_H {
            let row: String = (0..ppu::LCD_W)
                .map(|x| char::from(b'0' + gb.ppu.frame[y * ppu::LCD_W + x]))
                .collect();
            println!("{row}");
        }
    }
    if rgb {
        for y in 0..ppu::LCD_H {
            let row: Vec<String> = (0..ppu::LCD_W)
                .map(|x| format!("{:04x}", gb.ppu.rgb[y * ppu::LCD_W + x]))
                .collect();
            println!("{}", row.join(" "));
        }
    }
    println!(
        "serial={:?} audio_varied={}",
        gb.serial_text(),
        gb.apu.varied
    );
    let ram = &gb.cart.ram;
    if ram.len() > 4 && ram[1..4] == [0xDE, 0xB0, 0x61] {
        let text: String = ram[4..]
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| b as char)
            .collect();
        println!("ram_status={:02X} ram_text={text:?}", ram[0]);
    }
    println!(
        "frames={ran} ld_b_b={} regs={:02X} {:02X} {:02X} {:02X} {:02X} {:02X} pc={:04X} locked={}",
        gb.ld_b_b,
        gb.r.b,
        gb.r.c,
        gb.r.d,
        gb.r.e,
        gb.r.h,
        gb.r.l,
        gb.r.pc,
        gb.locked.as_deref().unwrap_or("no")
    );
    // --peek ADDR: one byte of memory at the end (GBMicrotest reports its result at FF82).
    if let Some(addr) = args
        .iter()
        .position(|a| a == "--peek")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| num(v))
    {
        println!("peek={:02X}", gb.peek_raw(addr as u16));
    }
    ExitCode::SUCCESS
}

//! The browser API: plain C-ABI functions over linear memory (no bindgen), as
//! in Glass Wasm. The page reads the display and memory directly through
//! pointers, and everything else as JSON from one output buffer.

use std::cell::RefCell;

use crate::chip8::{self, Quirks, Session};
use crate::json;

thread_local! {
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

fn set_out(bytes: Vec<u8>) -> usize {
    let n = bytes.len();
    OUT.with(|o| *o.borrow_mut() = bytes);
    n
}

fn with<R>(f: impl FnOnce(&mut Session) -> R) -> Option<R> {
    SESSION.with(|s| s.borrow_mut().as_mut().map(f))
}

#[no_mangle]
pub extern "C" fn gc_alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len.max(1));
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// # Safety
/// `ptr` and `len` must come from one `gc_alloc` call.
#[no_mangle]
pub unsafe extern "C" fn gc_free(ptr: *mut u8, len: usize) {
    // SAFETY: rebuilds the Vec gc_alloc leaked, with its original capacity.
    unsafe { drop(Vec::from_raw_parts(ptr, 0, len.max(1))) };
}

#[no_mangle]
pub extern "C" fn gc_out_ptr() -> *const u8 {
    OUT.with(|o| o.borrow().as_ptr())
}

#[no_mangle]
pub extern "C" fn gc_out_len() -> usize {
    OUT.with(|o| o.borrow().len())
}

/// Loads a CHIP-8 program. Returns 0, or 1 with an error message in the output.
///
/// # Safety
/// `ptr`/`len` must describe bytes the page wrote into memory from `gc_alloc`.
#[no_mangle]
pub unsafe extern "C" fn gc_load(ptr: *const u8, len: usize, quirks: u32, ipf: u32) -> u32 {
    let rom = if len == 0 {
        &[][..]
    } else {
        // SAFETY: the page wrote `len` bytes at `ptr`.
        unsafe { std::slice::from_raw_parts(ptr, len) }
    };
    match Session::new(rom, Quirks::from_bits(quirks)) {
        Ok(mut s) => {
            s.m.ipf = ipf.clamp(1, 10_000);
            SESSION.with(|x| *x.borrow_mut() = Some(s));
            0
        }
        Err(e) => {
            set_out(e.into_bytes());
            1
        }
    }
}

#[no_mangle]
pub extern "C" fn gc_set(quirks: u32, ipf: u32) {
    with(|s| {
        s.m.quirks = Quirks::from_bits(quirks);
        s.m.ipf = ipf.clamp(1, 10_000);
    });
}

#[no_mangle]
pub extern "C" fn gc_key(key: u32, down: u32) {
    with(|s| s.m.keys[(key & 0xF) as usize] = down != 0);
}

/// Runs `n` frames.
#[no_mangle]
pub extern "C" fn gc_frames(n: u32) {
    with(|s| s.frames(n));
}

/// Runs one instruction.
#[no_mangle]
pub extern "C" fn gc_step() {
    with(|s| s.step());
}

/// Goes back `n` remembered states; returns how many it went back.
#[no_mangle]
pub extern "C" fn gc_back(n: u32) -> u32 {
    with(|s| s.back(n as usize) as u32).unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn gc_reset() {
    with(|s| s.reset());
}

/// The 64×32 display, one byte per pixel (0 or 1).
#[no_mangle]
pub extern "C" fn gc_display() -> *const u8 {
    SESSION.with(|s| {
        s.borrow()
            .as_ref()
            .map(|s| s.m.display.as_ptr())
            .unwrap_or(std::ptr::null())
    })
}

/// The 4 KiB of memory.
#[no_mangle]
pub extern "C" fn gc_memory() -> *const u8 {
    SESSION.with(|s| {
        s.borrow()
            .as_ref()
            .map(|s| s.m.mem.as_ptr())
            .unwrap_or(std::ptr::null())
    })
}

/// The machine's registers and status as JSON.
#[no_mangle]
pub extern "C" fn gc_state() -> usize {
    let j = with(|s| {
        let m = &s.m;
        let v: Vec<String> = m.v.iter().map(|x| x.to_string()).collect();
        let stack: Vec<String> = m.stack.iter().map(|x| x.to_string()).collect();
        let keys: Vec<String> = m.keys.iter().map(|&k| (k as u8).to_string()).collect();
        let last = match m.last_mem {
            Some((a, l, w)) => format!("{{\"addr\":{a},\"len\":{l},\"write\":{w}}}"),
            None => "null".into(),
        };
        format!(
            "{{\"pc\":{},\"i\":{},\"v\":[{}],\"stack\":[{}],\"delay\":{},\"sound\":{},\"frame\":{},\"steps\":{},\"ipf\":{},\"quirks\":{},\"keys\":[{}],\"lastMem\":{last},\"back\":{},\"error\":{}}}",
            m.pc,
            m.i,
            v.join(","),
            stack.join(","),
            m.delay,
            m.sound,
            m.frame,
            m.steps,
            m.ipf,
            m.quirks.to_bits(),
            keys.join(","),
            s.can_go_back(),
            m.error.as_deref().map(json::string).unwrap_or_else(|| "null".into())
        )
    })
    .unwrap_or_else(|| "null".into());
    set_out(j.into_bytes())
}

/// Which instruction last drew pixel (x, y), as JSON (or null if none has).
#[no_mangle]
pub extern "C" fn gc_pixel(x: u32, y: u32) -> usize {
    let j = with(|s| {
        let d = s.m.drawn[(y as usize % chip8::H) * chip8::W + (x as usize % chip8::W)];
        if d.step == 0 {
            "null".to_string()
        } else {
            format!(
                "{{\"step\":{},\"frame\":{},\"pc\":{},\"opcode\":{},\"sprite\":{},\"row\":{}}}",
                d.step, d.frame, d.pc, d.opcode, d.sprite, d.row
            )
        }
    })
    .unwrap_or_else(|| "null".into());
    set_out(j.into_bytes())
}

// ---------------------------------------------------------------- the Game Boy

use crate::gb::session::Session as GbSession;

thread_local! {
    static GB: RefCell<Option<GbSession>> = const { RefCell::new(None) };
}

fn with_gb<R>(f: impl FnOnce(&mut GbSession) -> R) -> Option<R> {
    GB.with(|s| s.borrow_mut().as_mut().map(f))
}

/// Loads a Game Boy cartridge. Returns 0, or 1 with an error message in the output.
///
/// # Safety
/// `ptr`/`len` must describe bytes the page wrote into memory from `gc_alloc`.
#[no_mangle]
pub unsafe extern "C" fn gb_load(ptr: *const u8, len: usize) -> u32 {
    let rom = if len == 0 {
        Vec::new()
    } else {
        // SAFETY: the page wrote `len` bytes at `ptr`.
        unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec()
    };
    match GbSession::new(rom) {
        Ok(s) => {
            GB.with(|x| *x.borrow_mut() = Some(s));
            0
        }
        Err(e) => {
            set_out(e.into_bytes());
            1
        }
    }
}

#[no_mangle]
pub extern "C" fn gb_frames(n: u32) {
    with_gb(|s| s.frames(n));
}

#[no_mangle]
pub extern "C" fn gb_step() {
    with_gb(|s| s.step());
}

/// Goes back one instruction (`frames == 0`) or `frames` frames. Returns 1 if it could.
#[no_mangle]
pub extern "C" fn gb_back(frames: u32) -> u32 {
    with_gb(|s| {
        if frames == 0 {
            s.back_step() as u32
        } else {
            (s.back_frames(frames as usize) > 0) as u32
        }
    })
    .unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn gb_reset() {
    with_gb(|s| s.reset());
}

/// Buttons held: right, left, up, down, A, B, Select, Start as bits 0–7.
#[no_mangle]
pub extern "C" fn gb_buttons(mask: u32) {
    with_gb(|s| s.gb.set_buttons(mask as u8));
}

/// Mutes sound channels (bit n = channel n+1).
#[no_mangle]
pub extern "C" fn gb_mute(mask: u32) {
    with_gb(|s| s.gb.apu.muted = mask as u8);
}

/// The 160×144 screen, one byte per pixel: shade 0 (lightest) to 3.
#[no_mangle]
pub extern "C" fn gb_screen() -> *const u8 {
    GB.with(|s| {
        s.borrow()
            .as_ref()
            .map(|s| s.gb.ppu.frame.as_ptr())
            .unwrap_or(std::ptr::null())
    })
}

/// The screen's colours: 160×144 15-bit values (bits 0–4 red, 5–9 green, 10–14 blue).
#[no_mangle]
pub extern "C" fn gb_rgb() -> *const u16 {
    GB.with(|s| {
        s.borrow()
            .as_ref()
            .map(|s| s.gb.ppu.rgb.as_ptr())
            .unwrap_or(std::ptr::null())
    })
}

/// Video RAM (8 KiB, bank 0; the Game Boy Color's bank 1 follows it) and OAM (160 bytes).
#[no_mangle]
pub extern "C" fn gb_vram() -> *const u8 {
    GB.with(|s| {
        s.borrow()
            .as_ref()
            .map(|s| s.gb.ppu.vram.as_ptr())
            .unwrap_or(std::ptr::null())
    })
}

#[no_mangle]
pub extern "C" fn gb_oam() -> *const u8 {
    GB.with(|s| {
        s.borrow()
            .as_ref()
            .map(|s| s.gb.ppu.oam.as_ptr())
            .unwrap_or(std::ptr::null())
    })
}

/// Copies `len` bytes of the address space from `addr` (as the CPU would read them) to the output.
#[no_mangle]
pub extern "C" fn gb_memory(addr: u32, len: u32) -> usize {
    let bytes = with_gb(|s| {
        (0..len)
            .map(|i| s.gb.peek_raw((addr + i) as u16))
            .collect::<Vec<u8>>()
    })
    .unwrap_or_default();
    set_out(bytes)
}

/// Takes the audio produced so far: interleaved stereo f32 samples at 48 kHz.
#[no_mangle]
pub extern "C" fn gb_audio() -> usize {
    let bytes = with_gb(|s| {
        std::mem::take(&mut s.gb.apu.samples)
            .iter()
            .flat_map(|f| f.to_le_bytes())
            .collect::<Vec<u8>>()
    })
    .unwrap_or_default();
    set_out(bytes)
}

/// The CPU, timer, PPU and sound state as JSON.
#[no_mangle]
pub extern "C" fn gb_state() -> usize {
    let j = with_gb(|s| {
        let g = &s.gb;
        let p = &g.ppu;
        let t = &g.timer;
        let last = match g.last_access {
            Some((a, v, w)) => format!("{{\"addr\":{a},\"value\":{v},\"write\":{w}}}"),
            None => "null".into(),
        };
        format!(
            concat!(
                "{{\"a\":{},\"f\":{},\"b\":{},\"c\":{},\"d\":{},\"e\":{},\"h\":{},\"l\":{},\"sp\":{},\"pc\":{},",
                "\"ime\":{},\"halted\":{},\"ie\":{},\"if\":{},\"cycles\":{},\"steps\":{},\"frame\":{},",
                "\"lcdc\":{},\"stat\":{},\"ly\":{},\"lyc\":{},\"scx\":{},\"scy\":{},\"wx\":{},\"wy\":{},\"bgp\":{},\"obp0\":{},\"obp1\":{},\"mode\":{},",
                "\"div\":{},\"tima\":{},\"tma\":{},\"tac\":{},\"levels\":[{},{},{},{}],\"buttons\":{},",
                "\"title\":{},\"mbc\":\"{:?}\",\"back\":{},\"last\":{},\"error\":{},",
                "\"cgb\":{},\"doubleSpeed\":{},\"vbk\":{},\"bgPal\":[{}],\"obPal\":[{}],\"rtc\":{}}}"
            ),
            g.r.a,
            g.r.f,
            g.r.b,
            g.r.c,
            g.r.d,
            g.r.e,
            g.r.h,
            g.r.l,
            g.r.sp,
            g.r.pc,
            g.ime,
            g.halted,
            g.ie,
            g.iflag,
            g.cycles,
            g.steps,
            p.frames,
            p.lcdc,
            p.read(0xFF41),
            p.ly,
            p.lyc,
            p.scx,
            p.scy,
            p.wx,
            p.wy,
            p.bgp,
            p.obp0,
            p.obp1,
            p.mode,
            t.read(0xFF04),
            t.tima,
            t.tma,
            t.read(0xFF07),
            g.apu.levels[0],
            g.apu.levels[1],
            g.apu.levels[2],
            g.apu.levels[3],
            g.buttons,
            json::string(&g.cart.title),
            g.cart.mbc,
            s.can_go_back(),
            last,
            g.locked.as_deref().map(json::string).unwrap_or_else(|| "null".into()),
            g.cgb(),
            g.double_speed,
            p.vbk,
            colours(&p.bg_pal),
            colours(&p.ob_pal),
            g.cart
                .rtc
                .as_ref()
                .map(|r| format!("[{}]", r.regs.map(|v| v.to_string()).join(",")))
                .unwrap_or_else(|| "null".into())
        )
    })
    .unwrap_or_else(|| "null".into());
    set_out(j.into_bytes())
}

/// A palette memory's 32 colours as a JSON list of 15-bit numbers.
fn colours(pal: &[u8; 64]) -> String {
    (0..32)
        .map(|i| crate::gb::ppu::Ppu::color(pal, (i / 4) as u8, (i % 4) as u8).to_string())
        .collect::<Vec<_>>()
        .join(",")
}

/// Where pixel (x, y) of the screen came from, as JSON.
#[no_mangle]
pub extern "C" fn gb_pixel(x: u32, y: u32) -> usize {
    let j = with_gb(|s| {
        let i = (y as usize).min(143) * 160 + (x as usize).min(159);
        let shade = s.gb.ppu.frame[i];
        let rgb = s.gb.ppu.rgb[i];
        match s.gb.ppu.origin.get(i) {
            Some(o) => format!(
                "{{\"layer\":{},\"tile\":{},\"tileAddr\":{},\"row\":{},\"col\":{},\"sprite\":{},\"color\":{},\"palette\":{},\"bank\":{},\"shade\":{shade},\"rgb\":{rgb}}}",
                o.layer, o.tile, o.tile_addr, o.row, o.col, o.sprite, o.color, o.palette, o.bank
            ),
            None => format!("{{\"layer\":4,\"shade\":{shade},\"rgb\":{rgb}}}"),
        }
    })
    .unwrap_or_else(|| "null".into());
    set_out(j.into_bytes())
}

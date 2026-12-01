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

//! The browser API: plain C-ABI functions over linear memory (no bindgen), as
//! in Glass Wasm and Glass Console. Bytes go through one output buffer; the
//! machine's state is read as JSON.

use std::cell::RefCell;
use std::fmt::Write;

use crate::elf::Elf;
use crate::json;
use crate::rv::session::{Session, Stop};
use crate::rv::{disasm, Access, TrapInfo, Walk};

/// The page's machine has 1 MiB of RAM for a program on its own, and Glass
/// OS's 16 MiB (`os::RAM`) when it boots the kernel with its disk.
pub const RAM: usize = 1 << 20;

thread_local! {
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
    static SYMBOLS: RefCell<Vec<(String, u32)>> = const { RefCell::new(Vec::new()) };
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
pub extern "C" fn gk_alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len.max(1));
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// # Safety
/// `ptr` and `len` must come from one `gk_alloc` call.
#[no_mangle]
pub unsafe extern "C" fn gk_free(ptr: *mut u8, len: usize) {
    // SAFETY: rebuilds the Vec gk_alloc leaked, with its original capacity.
    unsafe { drop(Vec::from_raw_parts(ptr, 0, len.max(1))) };
}

#[no_mangle]
pub extern "C" fn gk_out_ptr() -> *const u8 {
    OUT.with(|o| o.borrow().as_ptr())
}

#[no_mangle]
pub extern "C" fn gk_out_len() -> usize {
    OUT.with(|o| o.borrow().len())
}

/// # Safety
/// `ptr`/`len` must describe bytes the page wrote into memory from `gk_alloc`.
unsafe fn bytes<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        &[]
    } else {
        // SAFETY: the page wrote `len` bytes at `ptr`.
        unsafe { std::slice::from_raw_parts(ptr, len) }
    }
}

/// Loads a RISC-V ELF program. Returns 0, or 1 with an error message in the output.
///
/// # Safety
/// `ptr`/`len` must describe bytes the page wrote into memory from `gk_alloc`.
#[no_mangle]
pub unsafe extern "C" fn gk_load(ptr: *const u8, len: usize) -> u32 {
    // SAFETY: as the caller promises.
    let elf = unsafe { bytes(ptr, len) };
    start(elf, Session::new(elf, RAM))
}

/// Boots Glass OS: its kernel (an ELF file) with its disk image (as mkfs wrote
/// it). Returns 0, or 1 with an error message in the output.
///
/// # Safety
/// Both pointer/length pairs must describe bytes the page wrote from `gk_alloc`.
#[no_mangle]
pub unsafe extern "C" fn gk_load_os(
    ptr: *const u8,
    len: usize,
    dptr: *const u8,
    dlen: usize,
) -> u32 {
    // SAFETY: as the caller promises.
    let (elf, disk) = unsafe { (bytes(ptr, len), bytes(dptr, dlen)) };
    let s =
        crate::mkfs::expand(disk.to_vec()).and_then(|d| Session::with_disk(elf, crate::os::RAM, d));
    start(elf, s)
}

fn start(elf: &[u8], s: Result<Session, String>) -> u32 {
    match s {
        Ok(s) => {
            let mut syms = Elf::parse(elf).map(|e| e.symbols).unwrap_or_default();
            // Labels only: no local assembler symbols ($x, .L…), sorted by address.
            syms.retain(|(n, _)| !n.starts_with('$') && !n.starts_with(".L"));
            syms.sort_by_key(|(_, a)| *a);
            SYMBOLS.with(|x| *x.borrow_mut() = syms);
            SESSION.with(|x| *x.borrow_mut() = Some(s));
            0
        }
        Err(e) => {
            set_out(e.into_bytes());
            1
        }
    }
}

/// Runs up to `n` steps. Returns 0 (ran them all), 1 (breakpoint), 2 (the machine is off) or 3 (waiting for input).
#[no_mangle]
pub extern "C" fn gk_run(n: u32) -> u32 {
    with(|s| match s.run(n) {
        Stop::Done => 0,
        Stop::Breakpoint => 1,
        Stop::Off => 2,
        Stop::Idle => 3,
    })
    .unwrap_or(2)
}

/// Goes back `n` steps. Returns 1, or 0 if there is no history that far.
#[no_mangle]
pub extern "C" fn gk_back(n: u32) -> u32 {
    with(|s| s.back(n as u64) as u32).unwrap_or(0)
}

#[no_mangle]
pub extern "C" fn gk_reset() {
    with(|s| s.reset());
}

/// Types one byte on the UART.
#[no_mangle]
pub extern "C" fn gk_key(b: u32) {
    with(|s| s.key(b as u8));
}

/// Sets the breakpoints: `n` addresses as 32-bit little-endian words.
///
/// # Safety
/// `ptr` must point at `n * 4` bytes the page wrote from `gk_alloc`.
#[no_mangle]
pub unsafe extern "C" fn gk_breaks(ptr: *const u8, n: usize) {
    // SAFETY: as the caller promises.
    let b = unsafe { bytes(ptr, n * 4) };
    let list = b
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
        .collect();
    with(|s| s.breakpoints = list);
}

fn trap_json(t: &TrapInfo) -> String {
    format!(
        "{{\"cause\":{},\"tval\":{},\"pc\":{},\"from\":{},\"to\":{},\"tick\":{}}}",
        t.cause, t.tval, t.pc, t.from, t.to, t.tick
    )
}

fn walk_json(w: &Walk) -> String {
    let ptes: Vec<String> = w
        .ptes
        .iter()
        .map(|(l, a, p)| format!("[{l},{a},{p}]"))
        .collect();
    let pa = w.paddr.map_or("null".into(), |p| p.to_string());
    format!(
        "{{\"vaddr\":{},\"ptes\":[{}],\"paddr\":{}}}",
        w.vaddr,
        ptes.join(","),
        pa
    )
}

fn opt64(v: u64) -> String {
    if v == u64::MAX {
        "null".into()
    } else {
        v.to_string()
    }
}

#[no_mangle]
pub extern "C" fn gk_state() -> usize {
    let j = with(|s| {
        let m = &s.m;
        let x: Vec<String> = m.x.iter().map(|v| v.to_string()).collect();
        let traps: Vec<String> = s.traps.iter().rev().take(64).map(trap_json).collect();
        let last = match m.last_access {
            Some((a, v, w)) => format!("{{\"addr\":{a},\"value\":{v},\"write\":{w}}}"),
            None => "null".into(),
        };
        let mut j = String::new();
        let _ = write!(
            j,
            concat!(
                "{{\"x\":[{}],\"pc\":{},\"prv\":{},\"wfi\":{},\"ticks\":{},\"steps\":{},\"mtime\":{},\"mtimecmp\":{},",
                "\"mstatus\":{},\"misa\":{},\"medeleg\":{},\"mideleg\":{},\"mie\":{},\"mip\":{},\"mtvec\":{},\"mscratch\":{},\"mepc\":{},\"mcause\":{},\"mtval\":{},",
                "\"stvec\":{},\"sscratch\":{},\"sepc\":{},\"scause\":{},\"stval\":{},\"satp\":{},",
                "\"off\":{},\"tohost\":{},\"uart\":{},\"oldest\":{},\"traps\":[{}],\"walk\":{},\"last\":{}}}"
            ),
            x.join(","),
            m.pc,
            m.prv,
            m.wfi,
            m.ticks,
            m.steps,
            m.mtime,
            opt64(m.mtimecmp),
            m.mstatus,
            crate::rv::MISA,
            m.medeleg,
            m.mideleg,
            m.mie,
            m.mip(),
            m.mtvec,
            m.mscratch,
            m.mepc,
            m.mcause,
            m.mtval,
            m.stvec,
            m.sscratch,
            m.sepc,
            m.scause,
            m.stval,
            m.satp,
            m.powered_off.map_or("null".into(), |c| c.to_string()),
            m.tohost,
            m.uart_out.len(),
            s.oldest(),
            traps.join(","),
            m.last_walk.as_ref().map_or("null".into(), walk_json),
            last,
        );
        j
    });
    set_out(j.unwrap_or_else(|| "null".into()).into_bytes())
}

/// UART output from byte `from` on.
#[no_mangle]
pub extern "C" fn gk_uart(from: usize) -> usize {
    let b = with(|s| {
        s.m.uart_out
            .get(from..)
            .map(<[u8]>::to_vec)
            .unwrap_or_default()
    })
    .unwrap_or_default();
    set_out(b)
}

/// `count` instructions from `addr`, as the hart would fetch them now:
/// JSON [{"a": address, "w": word or null if unmapped, "t": text}].
#[no_mangle]
pub extern "C" fn gk_code(addr: u32, count: u32) -> usize {
    let j = with(|s| {
        let items: Vec<String> = (0..count.min(256))
            .map(|k| {
                let a = addr.wrapping_add(4 * k);
                match s.m.peek_insn(a) {
                    Some(w) => format!(
                        "{{\"a\":{a},\"w\":{w},\"t\":{}}}",
                        json::string(&disasm::disasm(w, a))
                    ),
                    None => format!("{{\"a\":{a},\"w\":null,\"t\":\"\"}}"),
                }
            })
            .collect();
        format!("[{}]", items.join(","))
    });
    set_out(j.unwrap_or_else(|| "[]".into()).into_bytes())
}

/// `len` bytes from `addr`, read through the page table now (`virt` = 1) or
/// physically: two output bytes per byte, the value and 1 if it is RAM (0 if not).
#[no_mangle]
pub extern "C" fn gk_memory(addr: u32, len: u32, virt: u32) -> usize {
    let b = with(|s| {
        let mut out = Vec::with_capacity(len as usize * 2);
        for k in 0..len.min(4096) {
            let a = addr.wrapping_add(k);
            let v = if virt == 1 {
                s.m.peek(a, Access::Load)
            } else {
                a.checked_sub(crate::rv::RAM_BASE)
                    .and_then(|o| s.m.ram.bytes.get(o as usize).copied())
            };
            out.push(v.unwrap_or(0));
            out.push(v.is_some() as u8);
        }
        out
    });
    set_out(b.unwrap_or_default())
}

/// How the hart would translate `va` now for an access of kind `kind` (0
/// fetch, 1 load, 2 store) in its current mode: JSON {"ok", "fault", "walk"}.
#[no_mangle]
pub extern "C" fn gk_walk(va: u32, kind: u32) -> usize {
    let j = with(|s| {
        let a = match kind {
            0 => Access::Fetch,
            1 => Access::Load,
            _ => Access::Store,
        };
        let (r, w, _) = s.m.walk(va, a, s.m.prv);
        let fault = r.err().map_or("null".into(), |c| c.to_string());
        format!(
            "{{\"ok\":{},\"fault\":{},\"walk\":{}}}",
            r.is_ok(),
            fault,
            walk_json(&w)
        )
    });
    set_out(j.unwrap_or_else(|| "null".into()).into_bytes())
}

/// One 4 KiB block of the disk, as it is now (empty if there is no such block).
#[no_mangle]
pub extern "C" fn gk_disk(block: u32) -> usize {
    let b = with(|s| {
        let at = block as usize * crate::mkfs::BSIZE;
        s.m.disk
            .bytes
            .get(at..at + crate::mkfs::BSIZE)
            .map(<[u8]>::to_vec)
    });
    set_out(b.flatten().unwrap_or_default())
}

/// The program's labels: JSON [[name, address], ...] sorted by address.
#[no_mangle]
pub extern "C" fn gk_symbols() -> usize {
    let j = SYMBOLS.with(|s| {
        let items: Vec<String> = s
            .borrow()
            .iter()
            .map(|(n, a)| format!("[{},{a}]", json::string(n)))
            .collect();
        format!("[{}]", items.join(","))
    });
    set_out(j.into_bytes())
}

//! `wasm file.wasm`: runs a WebAssembly program on Glass OS with Glass Wasm's
//! interpreter. Programs compiled by Glass Compiler (Pane) import the `pane`
//! host and start at `main`; programs compiled by Small C import the `c` host
//! and start at `_start`. What they print goes to standard output as they run.
//!
//! So a Pane program on this page runs on four machines at once: Pane compiled
//! to WebAssembly, interpreted by Glass Wasm, compiled to RISC-V, on the Glass
//! Kernel machine, itself compiled to WebAssembly in your browser.

#![no_std]
#![no_main]

extern crate alloc;

mod heap;
mod sys;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use glass_wasm::runtime::{Exports, ExternVal, InstantiateError, Store};
use glass_wasm::{binary, c_host, pane_host, validate};

#[global_allocator]
static HEAP: heap::Heap = heap::Heap::new();

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    sys::write(2, format!("wasm: {}\n", info.message()).as_bytes());
    sys::exit(101)
}

fn echo(bytes: &[u8]) {
    sys::write(1, bytes);
}

fn fail(msg: &str) -> ! {
    sys::write(2, format!("wasm: {msg}\n").as_bytes());
    sys::exit(1)
}

/// main's argv as byte strings.
unsafe fn args(argc: i32, argv: *const *const u8) -> Vec<&'static [u8]> {
    (0..argc as usize)
        .map(|i| {
            let p = *argv.add(i);
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1;
            }
            core::slice::from_raw_parts(p, n)
        })
        .collect()
}

/// The program's entry point, where exec starts it.
///
/// # Safety
///
/// Called once by the kernel with `argc` valid C strings at `argv`.
#[no_mangle]
#[link_section = ".text.start"]
pub unsafe extern "C" fn _start(argc: i32, argv: *const *const u8) -> ! {
    let args = args(argc, argv);
    let Some(path) = args.get(1) else {
        fail("usage: wasm program.wasm")
    };
    let name = String::from_utf8_lossy(path);
    let Some(bytes) = sys::read_file(path) else {
        fail(&format!("can't open {name}"))
    };
    let module = binary::decode(&bytes).unwrap_or_else(|e| fail(&format!("{name}: {}", e.message)));
    drop(bytes);
    validate::validate(&module)
        .unwrap_or_else(|e| fail(&format!("{name}: invalid: {}", e.message)));

    let mut store = Store {
        echo: Some(echo),
        ..Store::default()
    };
    let hosts: [(&str, Option<Exports>); 2] = [
        (
            pane_host::MODULE,
            pane_host::exports(&mut store, &module).unwrap_or_else(|e| fail(&e)),
        ),
        (c_host::MODULE, c_host::exports(&mut store, &module)),
    ];
    let mut imports = Vec::new();
    for imp in &module.imports {
        let found = hosts
            .iter()
            .find(|(m, _)| *m == imp.module)
            .and_then(|(_, e)| e.as_ref())
            .and_then(|e| e.get(&imp.name).copied());
        match found {
            Some(v) => imports.push(v),
            None => fail(&format!(
                "{name} imports {}.{}, which this host doesn't have",
                imp.module, imp.name
            )),
        }
    }
    let inst = match store.instantiate(&module, &imports) {
        Ok(i) => i,
        Err(InstantiateError::Unlinkable(s)) => fail(&format!("can't link {name}: {s}")),
        Err(InstantiateError::Trap(t)) => fail(&format!("trap while starting: {}", t.0)),
    };
    let entry = ["_start", "main"]
        .iter()
        .find_map(|n| match inst.exports.get(*n) {
            Some(ExternVal::Func(f)) => Some(*f),
            _ => None,
        });
    let Some(entry) = entry else {
        fail(&format!("{name} exports no _start or main"))
    };
    drop(module);
    match store.invoke(entry, &[]) {
        Ok(_) => sys::exit(0),
        Err(_) if store.exit_code.is_some() => sys::exit(store.exit_code.unwrap()),
        Err(t) => fail(&format!("trap: {}", t.0)),
    }
}

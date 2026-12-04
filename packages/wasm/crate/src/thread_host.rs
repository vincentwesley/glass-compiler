//! The `thread` host module: how a program in the debugger starts threads
//! (DECISIONS S40). WebAssembly has no instruction that creates a thread; an
//! engine's embedder does it (a Web Worker in browsers, `wasi-threads` in
//! WASI). This host is the debugger's embedder.
//!
//! | import | type | what it does |
//! | --- | --- | --- |
//! | `spawn` | (funcref f, i32 arg) -> i32 | starts a thread running `f(arg)` in the same instance, and returns its id (1, 2, …) |
//!
//! The thread starts once the current instruction is done; the debugger then
//! runs every thread in turn. They share the instance's globals, tables and
//! memory, so they meet through a shared memory and its atomics.

#[allow(unused_imports)]
use crate::prelude::*;
use alloc::rc::Rc;

use crate::module::*;
use crate::runtime::{Exports, ExternVal, Store, Trap};

pub const MODULE: &str = "thread";

/// The `thread` host's functions, added to `store`, if `module` imports from it.
pub fn exports(store: &mut Store, module: &Module) -> Option<Exports> {
    if !module.imports.iter().any(|i| i.module == MODULE) {
        return None;
    }
    let mut exports = Exports::new();
    let spawn = store.add_host_func(
        "thread.spawn",
        FuncType {
            params: vec![ValType::FUNCREF, ValType::I32],
            results: vec![ValType::I32],
        },
        Rc::new(|s: &mut Store, a: &[Value]| {
            let (Value::FuncRef(f), arg) = (a[0], a[1]) else {
                unreachable!()
            };
            let f = f.ok_or_else(|| Trap::new("thread.spawn: null function reference"))?;
            let ty = s.funcs[f as usize].ty();
            if ty.params != [ValType::I32] || !ty.results.is_empty() {
                return Err(Trap::new(
                    "thread.spawn: the function must take one i32 and return nothing",
                ));
            }
            s.spawned.push((f, arg));
            s.threads_started += 1;
            Ok(vec![Value::I32(s.threads_started as i32)])
        }),
    );
    exports.insert("spawn".to_string(), ExternVal::Func(spawn));
    Some(exports)
}

/// Registers the `thread` host if `module` imports from it.
#[cfg(feature = "std")]
pub fn install(runner: &mut crate::spec::Runner, module: &Module) {
    if let Some(exports) = exports(&mut runner.store, module) {
        runner.register_host(MODULE, exports);
    }
}

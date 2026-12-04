//! Glass Wasm: a WebAssembly 2.0 virtual machine written from scratch to be
//! looked through. Text and binary front ends, a validator, and an interpreter
//! whose every step can be inspected.

#![cfg_attr(not(feature = "std"), no_std)]
// Without the `std` feature the VM core (decoder, validator, interpreter and the
// `c` and `pane` hosts) builds on `core` and `alloc` alone, so it can run as a
// program on Glass Kernel's RISC-V machine (packages/kernel/os).

extern crate alloc;

/// What the std prelude would give the core modules, from `alloc`.
mod prelude {
    #[allow(unused_imports)]
    pub use alloc::{
        borrow::ToOwned,
        boxed::Box,
        format,
        string::{String, ToString},
        vec,
        vec::Vec,
    };
}

pub mod atomic;
#[cfg(feature = "std")]
pub mod bench;
pub mod binary;
pub mod c_host;
#[cfg(feature = "std")]
pub mod debug;
#[cfg(feature = "std")]
pub mod disasm;
pub mod exec;
pub mod float;
pub mod fmath;
#[cfg(all(feature = "jit", target_arch = "x86_64", target_os = "linux"))]
pub mod jit;
pub mod jsnum;
#[cfg(feature = "std")]
pub mod json;
pub mod module;
pub mod opcodes;
pub mod pane_host;
pub mod runtime;
pub mod simd;
#[cfg(feature = "std")]
pub mod spec;
#[cfg(feature = "std")]
pub mod text;
pub mod thread_host;
pub mod validate;

#[cfg(all(feature = "std", target_arch = "wasm32"))]
pub mod web;

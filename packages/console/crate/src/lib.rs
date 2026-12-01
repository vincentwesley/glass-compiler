//! Glass Console: small machines written from scratch to be looked through.
//! The CHIP-8 machine comes first (the COSMAC VIP interpreter's behaviour,
//! graded by Timendus's CHIP-8 test suite); a Game Boy follows.

pub mod chip8;
pub mod gb;
pub mod json;

#[cfg(target_arch = "wasm32")]
pub mod web;

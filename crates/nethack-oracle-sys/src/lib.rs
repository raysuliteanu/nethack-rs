//! Test-only link to the patched NetHack 5.0.0 engine (`libnh.a`) built by
//! `scripts/build-shim-oracle.sh`. Only tests may depend on this crate: the
//! shipped binary must never link the C engine (ADR 0001).
//!
//! libnh keeps its state in C globals and cannot be re-initialized, so a test
//! that drives C must have its process to itself.

use std::ffi::{c_int, c_ulong};

/// A C RNG function, as `init_isaac64()` takes it to select a stream.
pub type RngFn = unsafe extern "C" fn(c_int) -> c_int;

// Declared by hand until the bindgen bindings exist (checklist 0.1.2).
unsafe extern "C" {
    /// Seeds the stream that `rng` draws from (`rn2` or `rn2_on_display_rng`).
    pub fn init_isaac64(seed: c_ulong, rng: RngFn);
    /// The core RNG. A call from Rust bypasses the trace macro, so the RNG
    /// trace names the previous traced caller, or `?` if there was none.
    pub fn rn2(bound: c_int) -> c_int;
    pub fn rn2_on_display_rng(bound: c_int) -> c_int;
}

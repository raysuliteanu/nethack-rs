//! Test-only link to the patched NetHack 5.0.0 engine (`libnh.a`) built by
//! `scripts/build-shim-oracle.sh`. Only tests may depend on this crate: the
//! shipped binary must never link the C engine (ADR 0001).
//!
//! libnh keeps its state in C globals and cannot be re-initialized, so a test
//! that drives C must have its process to itself: it calls [`claim_process`]
//! first, and the tests run under `cargo nextest`, which gives each test its
//! own process (`just oracle-test`).
//!
//! The bindings cover every item declared in NetHack's `include/` headers,
//! generated with the `-D` flags libnh was compiled with, so their struct
//! layouts are libnh's. C names are kept as they are. C global variables
//! (`u`, `flags`, `svl`, ...) and `#define` constants (`COLNO`, ...) are in
//! [`globals`].
//!
//! A call from Rust to a traced RNG function (`rn2`, `rnd`, ...) bypasses the
//! trace macro, so the oracle RNG trace names the previous traced caller, or
//! `?` if there was none.

#![allow(
    non_camel_case_types,
    non_snake_case,
    non_upper_case_globals,
    clippy::all
)]

include!(concat!(env!("OUT_DIR"), "/bindings.rs"));

/// libnh's `dat/` directory, holding the `nhdat` archive that C reads Lua
/// files from.
pub const DAT_DIR: &str = env!("NHRS_LIBNH_DAT_DIR");

/// The generated source of the bindings and of [`globals`], which
/// `just gen-tables` reads the C enum and `#define` constants from.
pub const BINDINGS_SOURCE: &str = include_str!(concat!(env!("OUT_DIR"), "/bindings.rs"));
pub const GLOBALS_SOURCE: &str = include_str!(concat!(env!("OUT_DIR"), "/globals.rs"));

/// Claims the C engine for the calling test.
///
/// # Panics
///
/// If another test in this process has claimed it, as happens when several
/// oracle tests run as threads under `cargo test`: they would share and
/// corrupt one set of C globals.
pub fn claim_process() {
    use std::sync::atomic::{AtomicBool, Ordering};

    static CLAIMED: AtomicBool = AtomicBool::new(false);
    assert!(
        !CLAIMED.swap(true, Ordering::SeqCst),
        "two oracle tests share one process; run them with `just oracle-test` (cargo nextest)"
    );
}

/// C global variables and `#define` constants. They are kept apart from the
/// types and functions because generated struct helpers have parameters
/// named like some of them.
pub mod globals {
    use super::*;

    include!(concat!(env!("OUT_DIR"), "/globals.rs"));
}

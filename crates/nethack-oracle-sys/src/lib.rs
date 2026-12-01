//! Test-only link to the patched NetHack 5.0.0 engine (`libnh.a`) built by
//! `scripts/build-shim-oracle.sh`. Only tests may depend on this crate: the
//! shipped binary must never link the C engine (ADR 0001).
//!
//! libnh keeps its state in C globals and cannot be re-initialized, so a test
//! that drives C must have its process to itself.
//!
//! The bindings cover every item declared in NetHack's `include/` headers,
//! generated with the `-D` flags libnh was compiled with, so their struct
//! layouts are libnh's. C names are kept as they are. C global variables
//! (`u`, `flags`, `svl`, ...) are in [`globals`].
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

/// C global variables. They are kept apart from the types and functions
/// because generated struct helpers have parameters named like some globals.
pub mod globals {
    use super::*;

    include!(concat!(env!("OUT_DIR"), "/globals.rs"));
}

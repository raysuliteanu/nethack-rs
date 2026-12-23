// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from global.h. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2006.
// NetHack may be freely redistributed.  See license for details.

//! Compatibility-first building blocks for the NetHack 5.0.0 port.

pub mod action;
pub mod action_context;
mod combat;
mod command;
pub mod display;
pub mod dungeon;
pub mod end_of_game;
pub mod flags;
pub mod game;
mod game_loop;
pub mod hero;
pub mod interface;
pub mod level_generation;
pub mod lua;
pub mod monster;
pub mod object;
mod option_defaults;
mod options;
pub mod persistence;
pub mod program;
pub mod rng;
pub mod rumors;
mod shop;
pub mod support;
pub mod tables;
pub mod timer;
mod tributes;

/// A map coordinate or distance, `int16_t`.
/// C: coordxy
pub type Coordxy = i16;
/// A small signed value, `int8_t`. 5.0.0 replaced the old `xchar` with this
/// and `coordxy`.
/// C: xint8
#[expect(dead_code, reason = "C's type, not used yet")]
type XInt8 = i8;
/// A signed value, `int16_t`.
/// C: xint16
#[expect(dead_code, reason = "C's type, not used yet")]
type XInt16 = i16;

/// The pinned upstream `dat/` directory that `just reference` prepares.
pub const REFERENCE_DAT_DIR: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/reference/NetHack-5.0.0/dat");

/// The proptest settings for this crate's property tests. Miri runs them
/// about a thousand times slower and its isolation forbids the file access
/// that saves failing cases, so under Miri they run few cases and save none.
#[cfg(test)]
pub(crate) fn proptest_config() -> proptest::prelude::ProptestConfig {
    let default = proptest::prelude::ProptestConfig::default();
    if cfg!(miri) {
        proptest::prelude::ProptestConfig {
            cases: 2,
            failure_persistence: None,
            ..default
        }
    } else {
        default
    }
}

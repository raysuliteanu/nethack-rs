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
pub mod artifact;
pub mod artifact_invocation;
pub mod artifact_powers;
pub mod combat;
pub mod command;
pub mod container;
pub mod discoveries;
pub mod display;
pub mod drawbridge;
pub mod dungeon;
pub mod dungeon_init;
pub mod dungeon_overview;
pub mod elemental_planes;
pub mod end_of_game;
pub mod erosion;
pub mod flags;
pub mod game;
pub mod game_loop;
pub mod hero;
pub mod holding_traps;
pub mod ice;
pub mod interface;
pub mod inventory;
pub mod level;
pub mod level_change;
pub mod level_generation;
pub mod lua;
pub mod mines_and_boulders;
pub mod monster;
pub mod naming;
pub mod object;
pub mod object_creation;
pub mod object_names;
pub mod object_types;
mod option_defaults;
pub mod options;
pub mod persistence;
pub mod pickup;
pub mod program;
pub mod quest;
pub mod quest_text;
pub mod region;
pub mod rng;
pub mod rumors;
pub mod shop;
pub mod sounds;
pub mod statue_traps;
pub mod support;
pub mod tables;
pub mod teleport;
pub mod terrain_wishes;
pub mod timer;
pub mod trap;
pub mod tributes;
pub mod wishing;
pub mod worn;

/// A map coordinate or distance, `int16_t`.
/// C: coordxy
pub type Coordxy = i16;
/// A small signed value, `int8_t`. 5.0.0 replaced the old `xchar` with this
/// and `coordxy`.
/// C: xint8
pub type XInt8 = i8;
/// A signed value, `int16_t`.
/// C: xint16
pub type XInt16 = i16;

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

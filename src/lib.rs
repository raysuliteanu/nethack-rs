//! Compatibility-first building blocks for the NetHack 5.0.0 port.

pub mod corridor;
pub mod dungeon;
pub mod dungeon_init;
pub mod game;
pub mod level;
pub mod lua;
pub mod rng;
pub mod roomgen;
pub mod window;

/// The pinned upstream `dat/` directory that `just reference` prepares.
pub const REFERENCE_DAT_DIR: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/reference/NetHack-5.0.0/dat");

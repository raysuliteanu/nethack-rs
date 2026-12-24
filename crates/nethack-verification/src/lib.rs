//! Verification of the port against C, kept out of the game (ADR 0013). Its
//! programs drive the port for the comparisons with the C oracle: `replay`
//! plays a keystroke script and writes the traces the oracle writes,
//! `explore` is the bot that plays whole games, and `dump_level`,
//! `dump_levels` and `dump_dungeon` write levels and the dungeon in the
//! oracle's dump format. This library holds what they share with each
//! other and with the oracle tests: the C oracle's startup
//! ([`oracle_startup`]), the RNG trace ([`rng_trace`]), the level and
//! dungeon dumps ([`level_dump`], [`dungeon_dump`]) and the trees of objects
//! ([`object_trees`]).

pub mod dungeon_dump;
pub mod level_dump;
pub mod object_trees;
pub mod oracle_startup;
pub mod rng_trace;

/// The pinned upstream `dat/` directory that `just reference` prepares: the
/// data files the comparisons give the port.
pub const REFERENCE_DAT_DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../reference/NetHack-5.0.0/dat"
);

//! Verification of the port against C, kept out of the game (ADR 0013). Its
//! programs drive the port for the comparisons with the C oracle: `replay`
//! plays a keystroke script and writes the traces the oracle writes,
//! `explore` is the bot that plays whole games, and `dump_level`,
//! `dump_levels` and `dump_dungeon` write levels and the dungeon in the
//! oracle's dump format. This library holds what they share with each
//! other and with the oracle tests: the RNG trace ([`rng_trace`]).

pub mod rng_trace;

//! The plain data of the NetHack 5.0.1 port: the static tables and the types
//! they hold, the RNG, and helpers that know nothing of the game
//! ([ADR 0019](../../../docs/adr/0019-three-crates.md)).

pub mod rng;
pub mod support;
pub mod tables;

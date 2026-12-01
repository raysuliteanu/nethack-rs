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

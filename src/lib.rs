//! Compatibility-first building blocks for the NetHack 5.0.0 port.

pub mod allmain;
pub mod apply;
pub mod artifact;
pub mod attrib;
pub mod botl;
pub mod c_qsort;
pub mod calendar;
pub mod cmd;
pub mod container;
pub mod context;
pub mod corridor;
pub mod detect;
pub mod display;
pub mod do_c;
pub mod do_name;
pub mod do_wear;
pub mod dog;
pub mod dothrow;
pub mod dungeon;
pub mod dungeon_init;
pub mod eat;
pub mod engrave;
pub mod erode;
pub mod extralev;
pub mod flags;
pub mod game;
pub mod getpos;
pub mod hack;
pub mod hacklib;
pub mod iactions;
pub mod invent;
pub mod level;
pub mod levelchange;
pub mod light;
pub mod lock;
pub mod lua;
pub mod makemon;
pub mod mklev;
pub mod mkmap;
pub mod mkmaze;
pub mod mkobj;
pub mod mkroom;
pub mod mon;
pub mod mondata;
pub mod monst;
pub mod mplayer;
pub mod newcham;
pub mod obj;
pub mod objects;
pub mod objnam;
pub mod pager;
pub mod pickup;
pub mod pline;
pub mod potion;
pub mod questpgr;
pub mod read;
pub mod region;
pub mod rng;
pub mod role;
pub mod roomgen;
pub mod rumors;
pub mod save;
pub mod sounds;
pub mod sp_lev;
pub mod spell;
pub mod startup;
mod state_defaults;
pub mod strutil;
pub mod symbols;
pub mod tables;
pub mod teleport;
pub mod timeout;
pub mod trap;
pub mod u_init;
pub mod vision;
pub mod weapon;
pub mod wield;
pub mod window;
pub mod windows;
pub mod worm;
pub mod worn;
pub mod write;
pub mod zap;

/// C `coordxy` (`global.h`): a map coordinate or distance, `int16_t`.
pub type Coordxy = i16;
/// C `xint8` (`global.h`): a small signed value, `int8_t`. 5.0.0 replaced
/// the old `xchar` with this and `coordxy`.
pub type XInt8 = i8;
/// C `xint16` (`global.h`): a signed value, `int16_t`.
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

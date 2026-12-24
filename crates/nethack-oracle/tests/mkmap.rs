// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mkmap.c. The Git history records each
// change and its date.
//
// Copyright (c) J. C. Collet, M. Stephenson and D. Cohrs, 1992
// NetHack may be freely redistributed.  See license for details.

//! Random cave maps: C `mkmap()` against `Game::make_cave_map()`.

use std::ffi::{c_char, c_int, c_long};
use std::path::Path;

use nethack_oracle::{Oracle, assert_same_draws, assert_same_level};
use nethack_oracle_sys::boolean;
use nethack_rs::dungeon::LevelAddress;
use nethack_rs::dungeon::level::Terrain;
use nethack_rs::level_generation::caves::LevelInit;
use nethack_verification::oracle_startup::OracleOptions;
use nethack_verification::rng_trace;

/// C `lev_init` (`sp_lev.h`).
#[repr(C)]
struct CLevInit {
    init_style: i16,
    flags: c_long,
    filling: i8,
    init_present: boolean,
    padding: boolean,
    fg: c_char,
    bg: c_char,
    smoothed: boolean,
    joined: boolean,
    lit: i16,
    walled: i16,
    icedpools: boolean,
    corrwid: c_int,
    wallthick: c_int,
    rm_deadends: boolean,
}

unsafe extern "C" {
    /// C: mkmap.c:mkmap()
    fn mkmap(init_lev: *mut CLevInit);
}

/// The `des.level_init()` styles the level scripts ask for.
const MAPS: [(Terrain, Terrain, bool, bool, i16, bool); 6] = [
    (Terrain::Room, Terrain::Stone, true, true, -1, true),
    (Terrain::Room, Terrain::Room, true, true, 0, false),
    (Terrain::Room, Terrain::Stone, true, true, 0, true),
    (Terrain::Room, Terrain::Pool, false, true, 1, false),
    (Terrain::Room, Terrain::Tree, true, true, -1, true),
    (Terrain::Corridor, Terrain::Stone, false, false, 1, false),
];

#[test]
fn mkmap_matches_c() {
    let mut oracle = Oracle::new();
    for seed in 1..=100 {
        for (i, &(fg, bg, smoothed, joined, lit, walled)) in MAPS.iter().enumerate() {
            let context = format!("mkmap seed {seed} map {i}");
            let options = OracleOptions {
                seed,
                ..OracleOptions::default()
            };
            oracle.newgame(&options);
            let mut rust = options.game();
            rust.new_game_prelude(Path::new(nethack_verification::REFERENCE_DAT_DIR), false)
                .expect("initialize new game");
            // A Mines filler level.
            rust.hero.level = LevelAddress {
                dungeon: rust.topology.special_dungeons.mines,
                level: 2,
            };
            oracle.load_game(&rust);
            oracle.seed(seed, seed);
            rust.rng = nethack_data::rng::GameRng::new(seed, seed);
            let mut init = CLevInit {
                init_style: 0,
                flags: 0,
                filling: 0,
                init_present: 0,
                padding: 0,
                fg: fg as c_char,
                bg: bg as c_char,
                smoothed: smoothed.into(),
                joined: joined.into(),
                lit,
                walled: walled.into(),
                icedpools: 0,
                corrwid: 0,
                wallthick: 0,
                rm_deadends: 0,
            };
            // SAFETY: the oracle owns the C globals.
            let ((), c_draws) = oracle.call(|| unsafe { mkmap(&mut init) });
            rng_trace::start(&mut rust.rng);
            rust.make_cave_map(&LevelInit {
                foreground: fg,
                background: bg,
                smoothed,
                joined,
                lit,
                walled,
                iced_pools: false,
            });
            assert_same_draws(&c_draws, &rng_trace::take(&mut rust.rng), &context);
            assert_same_level(&oracle.game_level(&rust.level), &rust.level, &context);
        }
    }
}

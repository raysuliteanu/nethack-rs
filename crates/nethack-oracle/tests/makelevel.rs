//! Whole ordinary levels: C `makelevel()` and `level_finalize_topology()`
//! against the port's.

use std::path::Path;

use nethack_oracle::things::{
    c_exclusion_zones, c_lights, c_nmon_chain, c_obj_tree, c_regions, c_timers,
};
use nethack_oracle::{Oracle, assert_same_draws, assert_same_level, staticfn};
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_rs::dungeon::LevelAddress;
use nethack_rs::game::{Game, ObjectId};
use nethack_rs::mklev::LevelGenerationError;
use nethack_rs::obj::Obj;
use nethack_rs::startup::StartupOptions;

/// How a game ended.
enum Outcome {
    Matched,
    /// The level is not an ordinary one (a special level, maze, ...).
    NotOrdinary,
}

/// The objects of a C object list, with their contents.
fn c_object_list(mut object: *mut c::obj) -> Vec<Obj> {
    let mut objects = Vec::new();
    while !object.is_null() {
        // SAFETY: C object lists are well formed.
        objects.extend(c_obj_tree(unsafe { &*object }));
        object = unsafe { (*object).nobj };
    }
    objects
}

fn rust_object_list(rust: &Game, head: Option<ObjectId>) -> Vec<Obj> {
    rust.objs.nobj_trees(head)
}

/// Makes and finalizes Dungeons of Doom level `level` in both engines from the same
/// state and compares the RNG draws and everything the level holds.
/// `oracle` may have made earlier games; their cached theme Lua state is
/// dropped first, as a new C process would not have it.
fn assert_makelevel_matches_c(oracle: &mut Oracle, seed: u64, level: i16) -> Outcome {
    let context = format!("makelevel seed {seed} level {level}");
    let options = StartupOptions {
        seed,
        ..StartupOptions::default()
    };
    // SAFETY: the oracle owns the C globals; no Lua state is in use.
    unsafe { c::free_luathemes(c::lua_theme_group_all_themes) };
    oracle.newgame(&options);
    let mut rust = options.game();
    rust.newgame(Path::new(nethack_rs::REFERENCE_DAT_DIR), false)
        .expect("initialize new game");
    rust.hero.level = LevelAddress { dungeon: 0, level };
    rust.hero.ulevel = 1;
    rust.hero.ualign.type_ = 1;
    rust.in_mklev = true;
    // Distinct turns in every game: C's align_shift() caches the
    // special-level lookup by turn in statics that outlive a game (UB-008).
    rust.moves = 1 + seed as i64 * 100 + i64::from(level);
    oracle.load_game(&rust);
    // SAFETY: the oracle owns the C globals; mklev() sets in_mklev.
    unsafe {
        (*(&raw mut g::svm)).moves = rust.moves;
        (*(&raw mut g::gi)).in_mklev = 1;
    }
    oracle.seed(seed, seed);
    rust.rng = nethack_rs::rng::GameRng::new(seed, seed);

    // SAFETY: as above.
    let ((), c_draws) = oracle.call(|| unsafe {
        staticfn::makelevel();
        c::level_finalize_topology();
    });
    rust.rng.start_trace();
    match rust.makelevel(Path::new(nethack_rs::REFERENCE_DAT_DIR)) {
        Ok(()) => {}
        Err(LevelGenerationError::Unsupported(what)) if !what.contains("not ported") => {
            return Outcome::NotOrdinary;
        }
        Err(error) => panic!("{context}: {error}"),
    }
    rust.level_finalize_topology();
    assert_same_draws(&c_draws, &rust.rng.take_trace(), &context);
    assert_same_level(&oracle.game_level(&rust.level), &rust.level, &context);

    // SAFETY: the C level lists are well formed.
    let (c_floor, c_buried, c_monsters) = unsafe {
        let level = &(*(&raw const g::svl)).level;
        (
            c_object_list(level.objlist),
            c_object_list(level.buriedobjlist),
            c_nmon_chain(level.monlist),
        )
    };
    assert_eq!(
        c_floor,
        rust_object_list(&rust, rust.level.objlist),
        "{context}: floor objects"
    );
    assert_eq!(
        c_buried,
        rust_object_list(&rust, rust.level.buriedobjlist),
        "{context}: buried objects"
    );
    let rust_monsters = rust
        .monsts
        .nmon_chain(rust.level.monlist)
        .into_iter()
        .map(|id| rust.monsts.get(id).clone())
        .collect::<Vec<_>>();
    assert_eq!(c_monsters, rust_monsters, "{context}: monsters");
    let (c_timers, c_timer_id) = c_timers();
    assert_eq!(c_timers, rust.timers, "{context}: timers");
    assert_eq!(c_timer_id, rust.timer_id, "{context}: timer id");
    assert_eq!(c_lights(), rust.lights, "{context}: lights");
    assert_eq!(c_regions(), rust.level.regions, "{context}: regions");
    assert_eq!(
        c_exclusion_zones(),
        rust.level.exclusion_zones,
        "{context}: exclusion zones"
    );
    Outcome::Matched
}

/// Ordinary levels at several depths: deeper levels raise the level
/// difficulty, which unlocks themes, special rooms, traps and niches.
#[test]
fn makelevel_matches_c() {
    let mut oracle = Oracle::new();
    let (mut matched, mut not_ordinary) = (0, 0);
    for level in [1, 2, 4, 8, 12, 16, 18] {
        for seed in 1..=200 {
            match assert_makelevel_matches_c(&mut oracle, seed, level) {
                Outcome::Matched => matched += 1,
                Outcome::NotOrdinary => not_ordinary += 1,
            }
        }
    }
    eprintln!("{matched} levels matched, {not_ordinary} not ordinary");
    // The rest are special levels (Phase 4.3); fewer matches would mean
    // ordinary levels are being skipped.
    assert!(matched >= 1200, "only {matched} ordinary levels compared");
}

/// The levels between Medusa and the Castle: four in five are random
/// mazes, the rest ordinary levels.
#[test]
fn mazes_match_c() {
    let mut oracle = Oracle::new();
    let mut matched = 0;
    for seed in 1..=200 {
        let options = StartupOptions {
            seed,
            ..StartupOptions::default()
        };
        let mut game = options.game();
        game.newgame(Path::new(nethack_rs::REFERENCE_DAT_DIR), false)
            .expect("initialize new game");
        let level = |name| game.topology.named_levels[name].level;
        for level in level("medusa") + 1..level("castle") {
            match assert_makelevel_matches_c(&mut oracle, seed, level) {
                Outcome::Matched => matched += 1,
                Outcome::NotOrdinary => panic!("seed {seed} level {level} is special"),
            }
        }
    }
    eprintln!("{matched} levels matched");
    assert!(matched >= 200, "only {matched} levels compared");
}

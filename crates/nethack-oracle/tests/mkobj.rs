//! `Game::mksobj` and `Game::mkobj` match C: for every object type and
//! class, in a game set up as C's `newgame()` sets it up, the new object
//! and its contents, the RNG draws, the timers, the artifacts that exist
//! and the id counter all match after each call.

use std::path::Path;

use nethack_oracle::tables::c_artiexist;
use nethack_oracle::things::{c_obj_tree, c_timers};
use nethack_oracle::{Draw, Oracle, assert_same_draws};
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_rs::game::{Game, ObjectId};
use nethack_rs::obj::Obj;
use nethack_rs::startup::StartupOptions;
use nethack_rs::tables::OBJECTS;
use nethack_rs::tables::ids::{MAXOCLASSES, NUM_OBJECTS};

/// Starts the same game in C and Rust, with the hero on level 1 while it
/// is being made (so objects can start eroded).
fn start(oracle: &mut Oracle, options: &StartupOptions) -> Game {
    oracle.newgame(options);
    let mut game = options.game();
    game.newgame(Path::new(nethack_rs::REFERENCE_DAT_DIR), false)
        .expect("Rust newgame");
    game.init_artifacts();
    game.hero.level = nethack_rs::dungeon::LevelAddress {
        dungeon: 0,
        level: 1,
    };
    game.in_mklev = true;
    oracle.load_hero(&game.hero);
    // SAFETY: the oracle owns the C globals.
    unsafe { (*(&raw mut g::gi)).in_mklev = 1 };
    game
}

/// Compares the state an object creation leaves, C first.
fn assert_same_creation(
    game: &mut Game,
    c_obj: *mut c::obj,
    c_draws: &[Draw],
    rust_obj: ObjectId,
    context: &str,
) {
    assert_same_draws(c_draws, &game.rng.take_trace(), context);
    // SAFETY: mksobj() returns a live object.
    let c_tree: Vec<Obj> = c_obj_tree(unsafe { &*c_obj });
    assert_eq!(
        c_tree,
        game.objs.tree(rust_obj),
        "{context}: object (C left)"
    );
    let (c_timers, c_timer_id) = c_timers();
    assert_eq!(c_timers, game.timers, "{context}: timers");
    assert_eq!(c_timer_id, game.timer_id, "{context}: timer id");
    assert_eq!(c_artiexist(), game.artifacts.exist, "{context}: artiexist");
    // SAFETY: as above.
    let ident = unsafe { (*(&raw const g::svc)).context.ident };
    assert_eq!(ident, game.context.ident, "{context}: ident");
}

/// Makes every object type in turn, on both sides of one game per seed.
fn mksobj_every_type(role: &str) {
    let mut oracle = Oracle::new();
    for seed in 1..=8 {
        let options = StartupOptions {
            seed,
            role: role.to_owned(),
            ..StartupOptions::default()
        };
        let mut game = start(&mut oracle, &options);
        for otyp in MAXOCLASSES as i16..NUM_OBJECTS {
            for artif in [false, true] {
                let context = format!(
                    "{role} seed {seed}, mksobj({otyp} {:?}, artif {artif})",
                    OBJECTS[otyp as usize].name
                );
                // SAFETY: the game is set up as for level creation.
                let (c_obj, c_draws) =
                    oracle.call(|| unsafe { c::mksobj(otyp.into(), 1, artif.into()) });
                game.rng.start_trace();
                let rust_obj = game.mksobj(otyp, true, artif);
                assert_same_creation(&mut game, c_obj, &c_draws, rust_obj, &context);
            }
        }
    }
}

#[test]
fn mksobj_matches_c_for_every_type_archeologist() {
    mksobj_every_type("Arc");
}

#[test]
fn mksobj_matches_c_for_every_type_samurai() {
    // Samurai splint mail is erodeproof, and Samurai have a quest artifact.
    mksobj_every_type("Sam");
}

#[test]
fn mkobj_matches_c_for_every_class() {
    let mut oracle = Oracle::new();
    for seed in 1..=3 {
        let options = StartupOptions {
            seed,
            ..StartupOptions::default()
        };
        let mut game = start(&mut oracle, &options);
        for round in 0..20 {
            // RANDOM_CLASS, the classes with random objects, and
            // SPBOOK_no_NOVEL.
            let classes = std::iter::once(0)
                .chain(
                    (2..MAXOCLASSES).filter(|&c| game.objects.oclass_prob_totals[c as usize] > 0),
                )
                .chain(std::iter::once(nethack_rs::mkobj::SPBOOK_NO_NOVEL));
            for oclass in classes.collect::<Vec<_>>() {
                let context = format!("seed {seed} round {round}, mkobj({oclass})");
                // SAFETY: as above.
                let (c_obj, c_draws) = oracle.call(|| unsafe { c::mkobj(oclass.into(), 1) });
                game.rng.start_trace();
                let rust_obj = game.mkobj(oclass, true);
                assert_same_creation(&mut game, c_obj, &c_draws, rust_obj, &context);
            }
        }
    }
}

/// Random objects on special and deep levels, where the level's alignment,
/// Gehennom, the Rogue level, the quest and the elemental planes change
/// which monsters corpses, eggs, tins and figurines are made of.
#[test]
fn mkobj_matches_c_on_many_levels() {
    let mut oracle = Oracle::new();
    for seed in 1..=4 {
        let options = StartupOptions {
            seed,
            role: if seed % 2 == 0 { "Val" } else { "Pri" }.to_owned(),
            race: String::new(),
            gender: String::new(),
            align: String::new(),
            ..StartupOptions::default()
        };
        let mut game = start(&mut oracle, &options);
        let mut levels: Vec<_> = game.topology.named_levels.values().copied().collect();
        levels.sort_by_key(|l| (l.dungeon, l.level));
        for (index, dungeon) in game.topology.dungeons.iter().enumerate() {
            levels.push(nethack_rs::dungeon::LevelAddress {
                dungeon: index as i16,
                level: dungeon.num_levels,
            });
        }
        for (step, level) in levels.into_iter().enumerate() {
            game.hero.level = level;
            game.in_mklev = step % 2 == 0;
            // Distinct turns in every game: C's align_shift() caches the
            // special-level lookup by turn in statics that outlive a game.
            game.moves = 1 + seed as i64 * 100_000 + step as i64 * 37;
            oracle.load_hero(&game.hero);
            // SAFETY: the oracle owns the C globals.
            unsafe {
                (*(&raw mut g::gi)).in_mklev = game.in_mklev.into();
                (*(&raw mut g::svm)).moves = game.moves;
            }
            for round in 0..40 {
                let context = format!("seed {seed}, level {level:?}, round {round}");
                // SAFETY: as above.
                let (c_obj, c_draws) = oracle.call(|| unsafe { c::mkobj(0, 1) });
                game.rng.start_trace();
                let rust_obj = game.mkobj(0, true);
                assert_same_creation(&mut game, c_obj, &c_draws, rust_obj, &context);
            }
        }
    }
}

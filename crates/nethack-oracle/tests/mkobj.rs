//! `Game::make_object` and `Game::make_random_object` match C: for every object type and
//! class, in a game set up as C's `newgame()` sets it up, the new object
//! and its contents, the RNG draws, the timers, the artifacts that exist
//! and the id counter all match after each call.

use std::path::Path;

use nethack_data::tables::ids::{
    ARROW, CORPSE, DART, EGG, FOOD_RATION, GOLD_PIECE, MAXOCLASSES, NUM_OBJECTS, ROCK, STATUE,
};
use nethack_data::tables::{OBJECTS, ObjectTypeId, Species};
use nethack_oracle::tables::c_artiexist;
use nethack_oracle::things::{c_obj_tree, c_timers};
use nethack_oracle::{Draw, Oracle, assert_same_draws};
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_rs::game::{Game, ObjectId};
use nethack_rs::object::Object;
use nethack_verification::object_trees;
use nethack_verification::oracle_startup::OracleOptions;
use nethack_verification::rng_trace;

/// Starts the same game in C and Rust, with the hero on level 1 while it
/// is being made (so objects can start eroded).
fn start(oracle: &mut Oracle, options: &OracleOptions) -> Game {
    oracle.newgame(options);
    let mut game = options.game();
    game.new_game_prelude(Path::new(nethack_verification::REFERENCE_DAT_DIR), false)
        .expect("Rust newgame");
    game.init_artifacts();
    game.hero.level = nethack_rs::dungeon::LevelAddress {
        dungeon: 0,
        level: 1,
    };
    game.level_generation.making_level = true;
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
    assert_same_draws(c_draws, &rng_trace::take(&mut game.rng), context);
    // SAFETY: mksobj() returns a live object.
    let c_tree: Vec<Object> = c_obj_tree(unsafe { &*c_obj });
    assert_eq!(
        c_tree,
        object_trees::tree(&game.objects, rust_obj),
        "{context}: object (C left)"
    );
    let (c_timers, c_timer_id) = c_timers();
    assert_eq!(c_timers, game.level_extras.timers, "{context}: timers");
    assert_eq!(
        c_timer_id, game.level_extras.next_timer_id,
        "{context}: timer id"
    );
    assert_eq!(c_artiexist(), game.artifacts.states, "{context}: artiexist");
    // SAFETY: as above.
    let ident = unsafe { (*(&raw const g::svc)).context.ident };
    assert_eq!(
        ident, game.context.action_context.next_id,
        "{context}: ident"
    );
}

/// Makes every object type in turn, on both sides of one game per seed.
fn mksobj_every_type(role: &str) {
    let mut oracle = Oracle::new();
    for seed in 1..=8 {
        let options = OracleOptions {
            seed,
            role: role.to_owned(),
            ..OracleOptions::default()
        };
        let mut game = start(&mut oracle, &options);
        for object_type in (MAXOCLASSES as i16..NUM_OBJECTS).map(ObjectTypeId) {
            for artif in [false, true] {
                let context = format!(
                    "{role} seed {seed}, mksobj({} {:?}, artif {artif})",
                    object_type.0,
                    OBJECTS[object_type.index()].name
                );
                // SAFETY: the game is set up as for level creation.
                let (c_obj, c_draws) =
                    oracle.call(|| unsafe { c::mksobj(object_type.0.into(), 1, artif.into()) });
                rng_trace::start(&mut game.rng);
                let rust_obj = game.make_object(object_type, true, artif);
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
        let options = OracleOptions {
            seed,
            ..OracleOptions::default()
        };
        let mut game = start(&mut oracle, &options);
        for round in 0..20 {
            // RANDOM_CLASS, the classes with random objects, and
            // SPBOOK_no_NOVEL.
            let classes = std::iter::once(0)
                .chain(
                    (2..MAXOCLASSES)
                        .filter(|&c| game.object_types.class_probability_totals[c as usize] > 0),
                )
                .chain(std::iter::once(
                    nethack_rs::object::creation::SPBOOK_NO_NOVEL,
                ));
            for class in classes.collect::<Vec<_>>() {
                let context = format!("seed {seed} round {round}, mkobj({class})");
                // SAFETY: as above.
                let (c_obj, c_draws) = oracle.call(|| unsafe { c::mkobj(class.into(), 1) });
                rng_trace::start(&mut game.rng);
                let rust_obj = game.make_random_object(class, true);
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
        let options = OracleOptions {
            seed,
            role: if seed % 2 == 0 { "Val" } else { "Pri" }.to_owned(),
            race: String::new(),
            gender: String::new(),
            alignment: String::new(),
            ..OracleOptions::default()
        };
        let mut game = start(&mut oracle, &options);
        let mut levels: Vec<_> = game.topology.named_levels.values().copied().collect();
        levels.sort_by_key(|l| (l.dungeon, l.level));
        for (index, dungeon) in game.topology.dungeons.iter().enumerate() {
            levels.push(nethack_rs::dungeon::LevelAddress {
                dungeon: index as i16,
                level: dungeon.level_count,
            });
        }
        for (step, level) in levels.into_iter().enumerate() {
            game.hero.level = level;
            game.level_generation.making_level = step % 2 == 0;
            // Distinct turns in every game: C's align_shift() caches the
            // special-level lookup by turn in statics that outlive a game.
            game.clock.moves = 1 + seed as i64 * 100_000 + step as i64 * 37;
            oracle.load_hero(&game.hero);
            // SAFETY: the oracle owns the C globals.
            unsafe {
                (*(&raw mut g::gi)).in_mklev = game.level_generation.making_level.into();
                (*(&raw mut g::svm)).moves = game.clock.moves;
            }
            for round in 0..40 {
                let context = format!("seed {seed}, level {level:?}, round {round}");
                // SAFETY: as above.
                let (c_obj, c_draws) = oracle.call(|| unsafe { c::mkobj(0, 1) });
                rng_trace::start(&mut game.rng);
                let rust_obj = game.make_random_object(0, true);
                assert_same_creation(&mut game, c_obj, &c_draws, rust_obj, &context);
            }
        }
    }
}

/// The floor objects (C `fobj`) in list order, each followed by its
/// contents.
fn c_floor() -> Vec<Object> {
    // SAFETY: the oracle owns the C globals; fobj links live objects.
    unsafe { nethack_oracle::things::c_nobj_chain((*(&raw const g::svl)).level.objlist) }
}

#[test]
fn splitobj_matches_c() {
    let mut oracle = Oracle::new();
    for seed in 1..=4 {
        let options = OracleOptions {
            seed,
            ..OracleOptions::default()
        };
        let mut game = start(&mut oracle, &options);
        // Stacks of weapons, gems, food, potions (merged by C's own rules)
        // on the floor, split at random points.
        let mut stacks = Vec::new();
        for (i, object_type) in [ARROW, DART, ROCK, FOOD_RATION, GOLD_PIECE, CORPSE, EGG]
            .into_iter()
            .enumerate()
        {
            let (x, y) = (10 + i as i16, 5);
            let context = format!("seed {seed}, stack {}", object_type.0);
            // SAFETY: as above.
            let (c_obj, c_draws) = oracle.call(|| unsafe {
                let object = c::mksobj_at(object_type.0.into(), x, y, 1, 0);
                (*object).quan = 20;
                (*object).owt = c::weight(object) as u32;
                object
            });
            rng_trace::start(&mut game.rng);
            let object = game.make_object_at(object_type, x, y, true, false);
            game.objects.get_mut(object).quantity = 20;
            game.objects.get_mut(object).weight = game.weight(object) as u32;
            assert_same_creation(&mut game, c_obj, &c_draws, object, &context);
            stacks.push((c_obj, object));
        }
        for round in 0..3 {
            for &(c_obj, object) in &stacks {
                let context = format!("seed {seed}, round {round}, split {object:?}");
                let num = 1 + (round as i64 * 3) % 5;
                // SAFETY: as above.
                let ((), c_draws) = oracle.call(|| unsafe {
                    c::splitobj(c_obj, num);
                });
                rng_trace::start(&mut game.rng);
                game.split_object(object, num);
                assert_same_draws(&c_draws, &rng_trace::take(&mut game.rng), &context);
                assert_eq!(
                    c_floor(),
                    object_trees::trees(&game.objects, game.level.floor_objects),
                    "{context}: fobj"
                );
                let (c_timers, c_timer_id) = c_timers();
                assert_eq!(c_timers, game.level_extras.timers, "{context}: timers");
                assert_eq!(c_timer_id, game.level_extras.next_timer_id, "{context}");
                // SAFETY: as above.
                let ctx = unsafe { &(*(&raw const g::svc)).context };
                assert_eq!(
                    ctx.ident, game.context.action_context.next_id,
                    "{context}: ident"
                );
                assert_eq!(
                    (ctx.objsplit.parent_oid, ctx.objsplit.child_oid),
                    (
                        game.context.action_context.object_split.parent_id,
                        game.context.action_context.object_split.child_id
                    ),
                    "{context}: objsplit"
                );
            }
        }
    }
}

#[test]
fn mkcorpstat_matches_c_for_every_monster() {
    let mut oracle = Oracle::new();
    let options = OracleOptions::default();
    let mut game = start(&mut oracle, &options);
    let mons = (&raw mut g::mons).cast::<c::permonst>();
    for species in 0..nethack_data::tables::ids::NUMMONS {
        for (objtype, flags) in [
            (CORPSE, 0),
            (STATUE, 0),
            (CORPSE, 8 | 2),
            (STATUE, 8 | 4 | 1),
        ] {
            let context = format!("mkcorpstat({}, {species}, flags {flags})", objtype.0);

            // SAFETY: as above; mons has NUMMONS entries.
            let (c_obj, c_draws) = oracle.call(|| unsafe {
                c::mkcorpstat(
                    objtype.0.into(),
                    std::ptr::null_mut(),
                    mons.add(species as usize),
                    7,
                    7,
                    flags,
                )
            });
            rng_trace::start(&mut game.rng);
            let object =
                game.make_corpse_or_statue(objtype, Some(Species(species)), 7, 7, flags as i8);
            assert_same_creation(&mut game, c_obj, &c_draws, object, &context);
        }
    }
    assert_eq!(
        c_floor(),
        object_trees::trees(&game.objects, game.level.floor_objects),
        "fobj"
    );
}

//! `Game::make_monster` matches C `makemon()` for every monster type: the
//! monster list (with groups), each monster's inventory and worn armor,
//! the RNG draws, the timers, light sources, artifacts and counters.

use nethack_data::support::coord::Coord;
use std::path::Path;

use nethack_data::rng::GameRng;
use nethack_data::tables::ids::{NO_MM_FLAGS, NUMMONS, PM_LONG_WORM};
use nethack_data::tables::{MONSTERS, Species};
use nethack_oracle::tables::c_artiexist;
use nethack_oracle::things::{c_lights, c_nmon_chain, c_nobj_chain, c_timers};
use nethack_oracle::{Oracle, assert_same_draws};
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_rs::dungeon::level::Level;
use nethack_rs::game::Game;
use nethack_verification::object_trees;
use nethack_verification::oracle_startup::OracleOptions;
use nethack_verification::rng_trace;

/// Starts the same game in C and Rust, with the same level 1 made by the
/// ported room and corridor code, while that level is being made.
fn start(oracle: &mut Oracle, options: &OracleOptions, level_seed: u64) -> Game {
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
    // C's u_init_misc() sets the turn to 1 right after init_artifacts().
    game.clock.moves = 1;
    let mut rng = GameRng::new(level_seed, level_seed);
    let mut level = Level::default();
    level.make_rooms(&mut rng).expect("rooms");
    level.make_corridors(&mut rng);
    level.random_monster_generation = true;
    // Corridor boulders are not real objects in the Rust level yet
    // (Phase 4); leave them out of both.
    level.objects.clear();
    game.level = level;
    oracle.load_level(&game.level);
    oracle.load_hero(&game.hero);
    // SAFETY: the oracle owns the C globals.
    unsafe {
        (*(&raw mut g::gi)).in_mklev = 1;
        (*(&raw mut g::svl)).level.flags.set_rndmongen(1);
        (*(&raw mut g::svm)).moves = 1;
    }
    // Loading the level into C can draw; start both streams afresh.
    oracle.seed(level_seed, level_seed);
    game.rng = GameRng::new(level_seed, level_seed);
    game
}

/// Compares everything a monster creation leaves, C first.
fn assert_same_state(game: &mut Game, context: &str) {
    // SAFETY: the oracle owns the C globals.
    let c_mons = unsafe { c_nmon_chain((*(&raw const g::svl)).level.monlist) };
    let rust_mons: Vec<_> = game
        .monsters
        .monster_chain(game.level.monsters)
        .into_iter()
        .map(|id| game.monsters.get(id).clone())
        .collect();
    assert_eq!(c_mons.len(), rust_mons.len(), "{context}: monsters");
    for (c_mon, rust_mon) in c_mons.iter().zip(&rust_mons) {
        assert_eq!(c_mon, rust_mon, "{context}: monster {} (C left)", c_mon.id);
    }
    // SAFETY: as above; each monster's inventory is a live list.
    let mut c_lists = unsafe { c_nmon_chain((*(&raw const g::svl)).level.monlist) }
        .into_iter()
        .map(|m| m.id)
        .collect::<Vec<_>>()
        .into_iter();
    let mut cmon = unsafe { (*(&raw const g::svl)).level.monlist };
    while !cmon.is_null() {
        // SAFETY: as above.
        let (m_id, minvent, next) = unsafe { ((*cmon).m_id, (*cmon).minvent, (*cmon).nmon) };
        assert_eq!(c_lists.next(), Some(m_id));
        let rust_minvent = game
            .monsters
            .get(nethack_rs::game::MonsterId(m_id))
            .inventory;
        // SAFETY: as above.
        let c_inv = unsafe { c_nobj_chain(minvent) };
        assert_eq!(
            c_inv,
            object_trees::trees(&game.objects, rust_minvent),
            "{context}: inventory of {m_id}"
        );
        cmon = next;
    }
    // Every map position's monster, which shows where worm tails lie.
    for x in 0..nethack_rs::dungeon::level::COLNO {
        for y in 0..nethack_rs::dungeon::level::ROWNO {
            // SAFETY: as above.
            let c_at = unsafe { (*(&raw const g::svl)).level.monsters[x][y] };
            let c_id = (!c_at.is_null()).then(|| unsafe { (*c_at).m_id });
            let rust_id =
                game.level.monster_at[x * nethack_rs::dungeon::level::ROWNO + y].map(|m| m.0);
            assert_eq!(c_id, rust_id, "{context}: monster at ({x}, {y})");
        }
    }
    // SAFETY: as above.
    unsafe {
        let svd = &*(&raw const g::svd);
        assert_eq!(
            svd.disco[..],
            game.catalog
                .object_types
                .discoveries
                .iter()
                .map(|kind| kind.0)
                .collect::<Vec<_>>()[..],
            "{context}: discoveries"
        );
        let objects = &*(&raw const g::objects);
        for (i, o) in objects.iter().enumerate() {
            assert_eq!(
                o.oc_encountered() != 0,
                game.catalog.object_types.encountered[i],
                "{context}: encountered {i}"
            );
        }
    }
    let (c_timers, c_timer_id) = c_timers();
    assert_eq!(c_timers, game.level_extras.timers, "{context}: timers");
    assert_eq!(
        c_timer_id, game.level_extras.next_timer_id,
        "{context}: timer id"
    );
    assert_eq!(
        c_lights(),
        game.level_extras.lights,
        "{context}: light sources"
    );
    assert_eq!(
        c_artiexist(),
        game.catalog.artifacts.states,
        "{context}: artiexist"
    );
    // SAFETY: as above.
    unsafe {
        let svc = &(*(&raw const g::svc)).context;
        assert_eq!(svc.ident, game.context.action.next_id, "{context}: ident");
        assert_eq!(
            svc.no_of_wizards, game.context.action.wizard_count,
            "{context}: wizards"
        );
        let svm = &*(&raw const g::svm);
        for (i, v) in game.catalog.monster_vitals.iter().enumerate() {
            assert_eq!(
                (svm.mvitals[i].born, svm.mvitals[i].mvflags),
                (v.born, v.flags.bits()),
                "{context}: mvitals[{i}]"
            );
        }
        let q = &(*(&raw const g::svq)).quest_status;
        assert_eq!(
            q.leader_m_id, game.hero_extras.quest_status.leader_id,
            "{context}: leader"
        );
    }
}

/// Makes `types` at random places, starting a fresh game every 20 types;
/// returns how many monsters came with a saddle.
fn makemon_types(role: &str, types: &[i16]) -> usize {
    let mut saddled = 0;
    let mut oracle = Oracle::new();
    let mons = (&raw mut g::mons).cast::<c::permonst>();
    for (batch, chunk) in types.chunks(20).enumerate() {
        let options = OracleOptions {
            seed: 1 + batch as u64,
            role: role.to_owned(),
            ..OracleOptions::default()
        };
        let mut game = start(&mut oracle, &options, 100 + batch as u64);
        for &species in chunk {
            let context = format!(
                "{role} batch {batch}, makemon({species} {:?})",
                MONSTERS[species as usize].names[2]
            );
            // SAFETY: the level and hero are loaded as for level creation.
            let (_, c_draws) = oracle.call(|| unsafe {
                c::makemon(mons.add(species as usize), 0, 0, NO_MM_FLAGS.bits())
            });
            rng_trace::start(&mut game.rng);
            game.make_monster(Some(Species(species)), Coord { x: 0, y: 0 }, NO_MM_FLAGS);
            assert_same_draws(&c_draws, &rng_trace::take(&mut game.rng), &context);
            assert_same_state(&mut game, &context);
        }
        saddled += game
            .monsters
            .monster_chain(game.level.monsters)
            .into_iter()
            .filter(|&m| {
                game.monsters
                    .get(m)
                    .worn_mask
                    .contains(nethack_data::tables::ids::W_SADDLE)
            })
            .count();
    }
    saddled
}

/// The monster types `make_monster()` can make with what is ported so far.
fn ported_types() -> Vec<i16> {
    (0..NUMMONS)
        .filter(|&m| {
            let ptr = &MONSTERS[m as usize];
            !ptr.is_shapeshifter()
        })
        .collect()
}

#[test]
fn makemon_matches_c_for_every_type_archeologist() {
    makemon_types("Arc", &ported_types());
}

#[test]
fn makemon_matches_c_for_shapechangers() {
    let shapechangers: Vec<i16> = (0..NUMMONS)
        .filter(|&m| MONSTERS[m as usize].is_shapeshifter())
        .collect();
    // Each one several times, for its various first shapes.
    let types: Vec<i16> = shapechangers
        .iter()
        .cycle()
        .take(shapechangers.len() * 12)
        .copied()
        .collect();
    makemon_types("Arc", &types);
}

/// One game only: C keeps worm tails in file-local arrays that a second
/// game in the same process would inherit.
#[test]
fn makemon_matches_c_for_long_worms() {
    makemon_types("Arc", &[PM_LONG_WORM.0; 20]);
}

/// Random monsters for the level (C `makemon(NULL, ...)`), with groups, for
/// every role with random race and alignment, and a mix of flags.
#[test]
fn makemon_matches_c_for_random_monsters_every_role() {
    use nethack_data::tables::ids::{MM_ANGRY, MM_ASLEEP, MM_NOGRP, NO_MINVENT};

    let mut oracle = Oracle::new();
    let roles = [
        "Arc", "Bar", "Cav", "Hea", "Kni", "Mon", "Pri", "Rog", "Ran", "Sam", "Tou", "Val", "Wiz",
    ];
    let flag_sets = [NO_MM_FLAGS, MM_NOGRP, MM_ANGRY, MM_ASLEEP, NO_MINVENT];
    for (i, role) in roles.iter().enumerate() {
        let options = OracleOptions {
            seed: 40 + i as u64,
            role: (*role).to_owned(),
            race: String::new(),
            gender: String::new(),
            alignment: String::new(),
            ..OracleOptions::default()
        };
        let mut game = start(&mut oracle, &options, 300 + i as u64);
        for round in 0..15 {
            let flags = flag_sets[round % flag_sets.len()];
            let context = format!("{role} round {round}, makemon(random, flags {flags:#x})");
            // SAFETY: as above.
            let (_, c_draws) =
                oracle.call(|| unsafe { c::makemon(std::ptr::null_mut(), 0, 0, flags.bits()) });
            rng_trace::start(&mut game.rng);
            game.make_monster(None, Coord { x: 0, y: 0 }, flags);
            assert_same_draws(&c_draws, &rng_trace::take(&mut game.rng), &context);
            assert_same_state(&mut game, &context);
        }
    }
}

/// Domestic animals, which sometimes come saddled.
#[test]
fn makemon_matches_c_for_saddles() {
    use nethack_data::tables::ids::{PM_HORSE, PM_LITTLE_DOG, PM_PONY, PM_WARHORSE};

    let animals: Vec<i16> = [PM_PONY.0, PM_HORSE.0, PM_WARHORSE.0, PM_LITTLE_DOG.0]
        .iter()
        .cycle()
        .take(400)
        .copied()
        .collect();
    assert!(makemon_types("Arc", &animals) > 0, "no saddle was made");
}

/// Gnomes in the Gnomish Mines, which sometimes carry a candle, lit where
/// it is dark.
#[test]
fn makemon_matches_c_for_candles() {
    use nethack_data::tables::ids::PM_GNOME;

    let mut oracle = Oracle::new();
    let mons = (&raw mut g::mons).cast::<c::permonst>();
    let mut lit_candles = 0;
    for batch in 0..20 {
        let options = OracleOptions {
            seed: 60 + batch,
            ..OracleOptions::default()
        };
        let mut game = start(&mut oracle, &options, 500 + batch);
        game.hero.level = nethack_rs::dungeon::LevelAddress {
            dungeon: game.topology.special_dungeons.mines,
            level: 2,
        };
        oracle.load_hero(&game.hero);
        for round in 0..20 {
            let context = format!("batch {batch} round {round}, makemon(gnome) in the Mines");
            lit_candles += usize::from(
                game.level_extras
                    .timers
                    .iter()
                    .any(|t| t.function_index == nethack_rs::timer::BURN_OBJECT),
            );
            // SAFETY: as above.
            let (_, c_draws) = oracle.call(|| unsafe {
                c::makemon(mons.add(PM_GNOME.index()), 0, 0, NO_MM_FLAGS.bits())
            });
            rng_trace::start(&mut game.rng);
            game.make_monster(Some(PM_GNOME), Coord { x: 0, y: 0 }, NO_MM_FLAGS);
            assert_same_draws(&c_draws, &rng_trace::take(&mut game.rng), &context);
            assert_same_state(&mut game, &context);
        }
    }
    assert!(lit_candles > 0, "no candle was lit");
}

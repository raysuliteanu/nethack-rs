//! A new hero's hit points, energy, intrinsics and attributes match C:
//! `new_hit_points()`, `new_energy()`, `adjabil(0, 1)`, `init_attr(75)` and
//! `vary_initial_attributes()`, called in `u_init()`'s order, for every role with
//! random races, genders and alignments.

use std::path::Path;

use nethack_oracle::{Oracle, assert_same_draws};
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_verification::oracle_startup::OracleOptions;
use nethack_verification::rng_trace;

const ROLES: [&str; 13] = [
    "Arc", "Bar", "Cav", "Hea", "Kni", "Mon", "Pri", "Rog", "Ran", "Sam", "Tou", "Val", "Wiz",
];

/// What `set_hero_as_monster()` sets that `current_attribute()` reads: the hero's form.
///
/// # Safety
///
/// The caller owns the C globals.
unsafe fn youmonst_data(umonnum: i16) {
    // SAFETY: the caller owns the C globals; `current_species` indexes `mons[]`.
    unsafe {
        (*(&raw mut g::gy)).youmonst.data = (&raw mut g::mons)
            .cast::<c::permonst>()
            .add(umonnum as usize);
    }
}

#[test]
fn new_hero_attributes_match_c() {
    let mut oracle = Oracle::new();
    for role in ROLES {
        for seed in 1..=25 {
            let options = OracleOptions {
                seed,
                role: role.to_owned(),
                race: String::new(),
                gender: String::new(),
                alignment: String::new(),
                ..OracleOptions::default()
            };
            oracle.newgame(&options);
            let mut game = options.game();
            game.new_game_prelude(Path::new(nethack_verification::REFERENCE_DAT_DIR), false)
                .expect("Rust newgame");
            game.init_artifacts();
            game.clock.moves = 0;
            game.hero.current_species = game.hero_extras.role.species;
            game.hero.original_species = game.hero_extras.role.species;
            game.hero.form_speed = game.catalog.monster_types
                [game.hero_extras.role.species.index()]
            .speed
            .into();
            // u_init_misc() zeroes C's u, which an earlier game in this
            // process has changed.
            // SAFETY: the oracle owns the C globals; u is plain data.
            unsafe { *(&raw mut g::u) = std::mem::zeroed() };
            oracle.load_hero(&game.hero);
            // SAFETY: the oracle owns the C globals.
            unsafe {
                (*(&raw mut g::svm)).moves = 0;
                youmonst_data(game.hero.current_species.0);
            }
            // SAFETY: as above.
            let c_race = unsafe { (*(&raw const g::gu)).urace };
            let context = format!(
                "{role} seed {seed} (C race {} {:?}, Rust race {} {:?})",
                c_race.mnum,
                c_race.attrmax,
                game.hero_extras.race.species.0,
                game.hero_extras.race.attribute_max
            );

            // SAFETY: the hero is set up as u_init_misc() leaves it.
            let (c_hp, draws) = oracle.call(|| unsafe { c::newhp() });
            rng_trace::start(&mut game.rng);
            assert_eq!(c_hp, game.new_hit_points(), "{context}: newhp");
            assert_same_draws(&draws, &rng_trace::take(&mut game.rng), &context);
            // SAFETY: as above.
            let (c_en, draws) = oracle.call(|| unsafe { c::newpw() });
            rng_trace::start(&mut game.rng);
            assert_eq!(c_en, game.new_energy(), "{context}: newpw");
            assert_same_draws(&draws, &rng_trace::take(&mut game.rng), &context);
            // SAFETY: as above.
            let ((), draws) = oracle.call(|| unsafe {
                c::adjabil(0, 1);
                (*(&raw mut g::u)).ulevel = 1;
                c::init_attr(75);
                c::vary_init_attr();
            });
            rng_trace::start(&mut game.rng);
            game.adjust_abilities(0, 1);
            game.hero.experience_level = 1;
            game.init_attributes(75);
            game.vary_initial_attributes();
            assert_same_draws(&draws, &rng_trace::take(&mut game.rng), &context);
            assert_eq!(oracle.hero(), game.hero, "{context}: hero");
            for i in 0..nethack_data::tables::ids::A_MAX {
                // SAFETY: as above.
                let c_acurr = unsafe { c::acurr(i as i32) };
                assert_eq!(c_acurr, game.current_attribute(i), "{context}: acurr({i})");
            }
            // SAFETY: as above.
            assert_eq!(
                unsafe { c::acurrstr() },
                game.condensed_strength(),
                "{context}"
            );
        }
    }
}

#[test]
fn raising_and_lowering_attributes_matches_c() {
    let mut oracle = Oracle::new();
    for seed in 1..=10 {
        let options = OracleOptions {
            seed,
            role: "Tou".to_owned(),
            ..OracleOptions::default()
        };
        oracle.newgame(&options);
        let mut game = options.game();
        game.new_game_prelude(Path::new(nethack_verification::REFERENCE_DAT_DIR), false)
            .expect("Rust newgame");
        game.hero.current_species = game.hero_extras.role.species;
        game.hero.original_species = game.hero_extras.role.species;
        // SAFETY: as in new_hero_attributes_match_c.
        unsafe { *(&raw mut g::u) = std::mem::zeroed() };
        game.hero.form_speed = game.catalog.monster_types[game.hero.current_species.index()]
            .speed
            .into();
        oracle.load_hero(&game.hero);
        // SAFETY: the oracle owns the C globals.
        unsafe {
            youmonst_data(game.hero.current_species.0);
            oracle.call(|| c::init_attr(75));
        }
        game.init_attributes(75);
        for (ndx, incr) in [(0, 30), (0, -40), (1, -20), (4, 3), (5, -2), (3, 99)] {
            // SAFETY: the hero is set up.
            let (c_changed, draws) = oracle.call(|| unsafe { c::adjattrib(ndx, incr, 1) });
            rng_trace::start(&mut game.rng);
            let changed = game.adjust_attribute(ndx as usize, incr, 1);
            let context = format!("seed {seed}: adjattrib({ndx}, {incr})");
            assert_eq!(c_changed != 0, changed, "{context}");
            assert_same_draws(&draws, &rng_trace::take(&mut game.rng), &context);
            assert_eq!(oracle.hero(), game.hero, "{context}");
        }
    }
}

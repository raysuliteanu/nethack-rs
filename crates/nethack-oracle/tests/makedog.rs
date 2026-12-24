//! The starting pet matches C: a new game is run on both sides in
//! `new_game()`'s order (`hero_init_misc()`, `core_init()`, `make_level()`,
//! `hero_on_up_stairs()`), then a monster on the up stairs is moved aside and
//! `make_starting_pet()` makes the pet. The draws, the pet with its inventory (a
//! Knight's saddle), the monster records and the conduct must match, for
//! every role with random races, genders and alignments.

use std::path::Path;

use nethack_oracle::things::{c_monst, c_obj_tree};
use nethack_oracle::{Oracle, assert_same_draws};
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_rs::game::Game;
use nethack_verification::object_trees;
use nethack_verification::oracle_startup::OracleOptions;
use nethack_verification::rng_trace;

/// What a new process has and an earlier game in this one changed: no
/// inventory, equipment, spells or hero; the option defaults the new game
/// reads; no kept Lua states.
///
/// # Safety
///
/// The oracle owns the C globals.
unsafe fn reset_c_game(game: &Game) {
    // SAFETY: as the caller promises.
    unsafe {
        (*(&raw mut g::gi)).invent = std::ptr::null_mut();
        for p in [
            &raw mut g::uarm,
            &raw mut g::uarmc,
            &raw mut g::uarmh,
            &raw mut g::uarms,
            &raw mut g::uarmg,
            &raw mut g::uarmf,
            &raw mut g::uarmu,
            &raw mut g::uamul,
            &raw mut g::uleft,
            &raw mut g::uright,
            &raw mut g::ublindf,
            &raw mut g::uwep,
            &raw mut g::uswapwep,
            &raw mut g::uquiver,
            &raw mut g::uball,
            &raw mut g::uchain,
        ] {
            *p = std::ptr::null_mut();
        }
        (*(&raw mut g::svs)).spl_book = std::mem::zeroed();
        (*(&raw mut g::gy)).youmonst = std::mem::zeroed();
        (*(&raw mut g::svm)).moves = 0;
        (*(&raw mut g::gl)).lastinvnr = 51;
        (*(&raw mut g::gp)).petname_used = 0;
        *(&raw mut g::u) = std::mem::zeroed();
        let flags = &mut *(&raw mut g::flags);
        flags.invlet_constant = game.flags.invlet_constant.into();
        flags.pickup_thrown = game.flags.pickup_thrown.into();
        flags.weaponstatus = game.flags.weaponstatus.into();
        flags.armorstatus = game.flags.armorstatus.into();
        flags.bones = game.flags.bones.into();
        flags.verbose = game.flags.verbose.into();
        // The in-process oracle has no strong seed; the Rust side is told
        // the same (no reseeding in mklev()).
        g::has_strong_rngseed = 0;
        c::free_luathemes(c::lua_theme_group_all_themes);
        c::l_nhcore_done();
    }
}

fn makedog_matches(role: &str, seeds: std::ops::RangeInclusive<u64>) {
    let mut oracle = Oracle::new();
    let data_dir = Path::new(nethack_verification::REFERENCE_DAT_DIR);
    // C startup sets up the status line before newgame(); set_uasmon()
    // rechecks its fields.
    // SAFETY: the oracle owns the C globals.
    unsafe { c::status_initialize(0) };
    for seed in seeds {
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
        game.new_game_prelude(data_dir, false)
            .expect("Rust newgame");
        game.init_artifacts();
        // SAFETY: as above.
        unsafe { reset_c_game(&game) };
        let context = format!("{role} seed {seed}");

        // SAFETY: the game is set up as newgame() leaves it here.
        let ((), draws) = oracle.call(|| unsafe {
            c::u_init_misc();
            c::l_nhcore_init();
            c::mklev();
            c::u_on_upstairs();
        });
        rng_trace::start(&mut game.rng);
        game.hero_init_misc();
        game.core_init(data_dir).expect("Rust l_nhcore_init");
        game.make_level(data_dir, None).expect("Rust mklev");
        game.hero_on_up_stairs();
        assert_same_draws(
            &draws,
            &rng_trace::take(&mut game.rng),
            &format!("{context}: level"),
        );
        assert_eq!(oracle.hero(), game.hero, "{context}: hero on the stairs");

        // SAFETY: as above.
        let (c_pet, draws) = oracle.call(|| unsafe {
            let u = &*(&raw const g::u);
            let here = (*(&raw const g::svl)).level.monsters[u.ux as usize][u.uy as usize];
            if !here.is_null() {
                c::mnexto(here, g::RLOC_NOMSG);
            }
            c::makedog()
        });
        rng_trace::start(&mut game.rng);
        let (hero_x, hero_y) = (game.hero.position.x, game.hero.position.y);
        if let Some(here) = game.monster_at_position(hero_x, hero_y) {
            game.move_monster_next_to(here);
        }
        let pet = game.make_starting_pet();
        assert_same_draws(
            &draws,
            &rng_trace::take(&mut game.rng),
            &format!("{context}: makedog"),
        );

        let pet = pet.expect("Rust made a pet");
        assert!(!c_pet.is_null(), "{context}: C made a pet");
        // SAFETY: makedog() returned a live monster.
        let c_pet = unsafe { &*c_pet };
        assert_eq!(c_monst(c_pet), *game.monsters.get(pet), "{context}: pet");
        let c_minvent = if c_pet.minvent.is_null() {
            Vec::new()
        } else {
            // SAFETY: a live monster's inventory.
            c_obj_tree(unsafe { &*c_pet.minvent })
        };
        let rust_minvent = game
            .monsters
            .get(pet)
            .inventory
            .map(|o| object_trees::tree(&game.objects, o))
            .unwrap_or_default();
        assert_eq!(c_minvent, rust_minvent, "{context}: pet inventory");
        assert_eq!(oracle.hero(), game.hero, "{context}: hero");
        // SAFETY: as above.
        unsafe {
            let svc = &(*(&raw const g::svc)).context;
            assert_eq!(
                (svc.startingpet_mid, svc.startingpet_typ, svc.ident),
                (
                    game.context.action_context.starting_pet_id,
                    game.context.action_context.starting_pet_species,
                    game.context.action_context.next_id
                ),
                "{context}: starting pet records"
            );
            assert_eq!(
                (
                    svc.lifelist.total_seen_upclose,
                    svc.lifelist.total_photographed
                ),
                (
                    game.context.action_context.lifelist.total_seen_upclose,
                    game.context.action_context.lifelist.total_photographed
                ),
                "{context}: life list"
            );
            let svm = &*(&raw const g::svm);
            for (i, v) in game.monster_vitals.iter().enumerate() {
                let cv = &svm.mvitals[i];
                assert_eq!(
                    (
                        cv.born,
                        cv.died,
                        cv.mvflags,
                        cv.seen_close() != 0,
                        cv.photographed() != 0
                    ),
                    (
                        v.born,
                        v.died,
                        v.flags.bits(),
                        v.seen_up_close,
                        v.photographed
                    ),
                    "{context}: mvitals[{i}]"
                );
            }
            assert_eq!(
                (*(&raw const g::gp)).petname_used,
                game.pet_name_used,
                "{context}: petname_used"
            );
        }
    }
}

macro_rules! role_tests {
    ($($name:ident: $role:expr,)*) => {
        $(
            #[test]
            fn $name() {
                makedog_matches($role, 1..=200);
            }
        )*
    };
}

role_tests! {
    archeologist: "Arc",
    barbarian: "Bar",
    cave_dweller: "Cav",
    healer: "Hea",
    knight: "Kni",
    monk: "Mon",
    priest: "Pri",
    rogue: "Rog",
    ranger: "Ran",
    samurai: "Sam",
    tourist: "Tou",
    valkyrie: "Val",
    wizard: "Wiz",
}

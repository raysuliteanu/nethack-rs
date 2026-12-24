//! A new hero matches C: `hero_init_misc()`, `hero_init_inventory_attributes()` and
//! `hero_init_skills_discoveries()`, in `new_game()`'s order, for every role
//! with random races, genders and alignments. After each step the RNG
//! draws, the hero, the inventory, the hero's equipment, the spells, the
//! discoveries and the id counter must match.

use std::path::Path;

use nethack_oracle::things::c_obj;
use nethack_oracle::{Oracle, assert_same_draws};
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_rs::game::{Game, ObjectId};
use nethack_rs::object::Object;
use nethack_rs::object::worn::HeroWorn;
use nethack_verification::oracle_startup::OracleOptions;
use nethack_verification::rng_trace;

fn id(o: *mut c::obj) -> Option<ObjectId> {
    // SAFETY: a non-null pointer is one of the hero's live objects.
    (!o.is_null()).then(|| ObjectId(unsafe { (*o).o_id }))
}

/// C's inventory, in list order.
fn c_invent() -> Vec<Object> {
    let mut out = Vec::new();
    // SAFETY: the oracle owns the C globals; the list ends with null.
    unsafe {
        let mut o = (*(&raw const g::gi)).invent;
        while !o.is_null() {
            out.push(c_obj(&*o));
            o = (*o).nobj;
        }
    }
    out
}

fn rust_invent(game: &Game) -> Vec<Object> {
    let mut out = Vec::new();
    let mut o = game.hero_extras.inventory;
    while let Some(object) = o {
        out.push(game.objects.get(object).clone());
        o = game.objects.get(object).next;
    }
    out
}

fn c_worn() -> HeroWorn {
    // SAFETY: the oracle owns the C globals.
    unsafe {
        HeroWorn {
            body_armor: id(g::uarm),
            cloak: id(g::uarmc),
            helmet: id(g::uarmh),
            shield: id(g::uarms),
            gloves: id(g::uarmg),
            boots: id(g::uarmf),
            shirt: id(g::uarmu),
            amulet: id(g::uamul),
            left_ring: id(g::uleft),
            right_ring: id(g::uright),
            blindfold: id(g::ublindf),
            weapon: id(g::uwep),
            swap_weapon: id(g::uswapwep),
            quiver: id(g::uquiver),
            ball: id(g::uball),
            chain: id(g::uchain),
            skin: id(g::uskin),
        }
    }
}

fn assert_same_state(oracle: &Oracle, game: &Game, context: &str) {
    assert_eq!(oracle.hero(), game.hero, "{context}: hero (C left)");
    assert_eq!(c_invent(), rust_invent(game), "{context}: inventory");
    assert_eq!(c_worn(), game.hero_extras.worn, "{context}: equipment");
    // SAFETY: the oracle owns the C globals.
    unsafe {
        let svs = &*(&raw const g::svs);
        let spells: Vec<_> = svs
            .spl_book
            .iter()
            .map(|s| (s.sp_id, s.sp_lev, s.sp_know))
            .collect();
        let rust: Vec<_> = game
            .hero_extras
            .spellbook
            .iter()
            .map(|s| (s.id.0, s.level, s.retention))
            .collect();
        assert_eq!(spells, rust, "{context}: spells");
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
                (o.oc_name_known() != 0, o.oc_encountered() != 0),
                (
                    game.catalog.object_types.types[i].name_known,
                    game.catalog.object_types.encountered[i]
                ),
                "{context}: object type {i} known, encountered"
            );
        }
        let gl = &*(&raw const g::gl);
        assert_eq!(
            gl.lastinvnr, game.hero_extras.last_inventory_letter,
            "{context}: lastinvnr"
        );
        let ident = (*(&raw const g::svc)).context.ident;
        assert_eq!(ident, game.context.action.next_id, "{context}: ident");
        assert_eq!(
            (*(&raw const g::gm)).mrank_sz,
            game.hero_extras.max_rank_title_length,
            "{context}: mrank_sz"
        );
    }
}

fn u_init_matches(role: &str, seeds: std::ops::RangeInclusive<u64>) {
    let mut oracle = Oracle::new();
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
        game.new_game_prelude(Path::new(nethack_verification::REFERENCE_DAT_DIR), false)
            .expect("Rust newgame");
        game.init_artifacts();
        // SAFETY: the oracle owns the C globals. A new process has no
        // inventory, spells or discoveries; an earlier game here has.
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
            (*(&raw mut g::gl)).lastinvnr = 51;
            // The oracle process never ran C's option setup; these are the
            // option defaults the starting inventory reads.
            let flags = &mut *(&raw mut g::flags);
            flags.invlet_constant = game.flags.invlet_constant.into();
            flags.pickup_thrown = game.flags.pickup_thrown.into();
            flags.weaponstatus = game.flags.weaponstatus.into();
            flags.armorstatus = game.flags.armorstatus.into();
            (*(&raw mut g::gy)).youmonst = std::mem::zeroed();
            (*(&raw mut g::svm)).moves = 0;
            *(&raw mut g::u) = std::mem::zeroed();
        }
        game.clock.moves = 0;
        let context = format!("{role} seed {seed}");

        // SAFETY: the game is set up as newgame() leaves it here.
        let ((), draws) = oracle.call(|| unsafe { c::u_init_misc() });
        rng_trace::start(&mut game.rng);
        game.hero_init_misc();
        assert_same_draws(&draws, &rng_trace::take(&mut game.rng), &context);
        assert_same_state(&oracle, &game, &format!("{context}, u_init_misc"));

        // SAFETY: as above.
        let ((), draws) = oracle.call(|| unsafe { c::u_init_inventory_attrs() });
        rng_trace::start(&mut game.rng);
        game.hero_init_inventory_attributes();
        assert_same_draws(&draws, &rng_trace::take(&mut game.rng), &context);
        assert_same_state(&oracle, &game, &format!("{context}, inventory"));

        // SAFETY: as above.
        let ((), draws) = oracle.call(|| unsafe { c::u_init_skills_discoveries() });
        rng_trace::start(&mut game.rng);
        game.hero_init_skills_discoveries();
        assert_same_draws(&draws, &rng_trace::take(&mut game.rng), &context);
        assert_same_state(&oracle, &game, &format!("{context}, skills"));
        throwing_ranges_match(&mut game, &context);
    }
}

/// Each object of the starting inventory, thrown by heroes of a range of
/// strengths wielding each of the others, flies as far as
/// `calc_othrow_ranges()` says.
fn throwing_ranges_match(game: &mut Game, context: &str) {
    const A_STR: usize = 0;
    let mut objects = Vec::new();
    // SAFETY: the oracle owns the C globals; the list ends with null.
    unsafe {
        let mut o = (*(&raw const g::gi)).invent;
        while !o.is_null() {
            objects.push(o);
            o = (*o).nobj;
        }
    }
    let saved = game.hero.attributes.values[A_STR];
    // SAFETY: as above.
    let saved_weapon = unsafe { g::uwep };
    let wielded = objects.iter().copied();
    for (wielded, strength) in wielded.flat_map(|w| [3, 10, 16, 18, 68, 118, 125].map(|s| (w, s))) {
        // Only the pointers: what the ranges read.
        // SAFETY: as above.
        unsafe { g::uwep = wielded };
        game.hero_extras.worn.weapon = Some(ObjectId(unsafe { (*wielded).o_id }));
        game.hero.attributes.values[A_STR] = strength;
        // SAFETY: as above.
        unsafe { (*(&raw mut g::u)).acurr.a[A_STR] = strength };
        for &c_object in &objects {
            // SAFETY: the object is one of the hero's live objects.
            let (id, kind) = unsafe { ((*c_object).o_id, (*c_object).otyp) };
            let object = ObjectId(id);
            let toss = game.toss_kind(object);
            let toss_type = match format!("{toss:?}").as_str() {
                "HandTossedObject" => c::toss_types_hand_tossed_obj,
                "HandTossedAmmo" => c::toss_types_hand_tossed_ammo,
                _ => c::toss_types_launcher_fired_ammo,
            };
            // SAFETY: autoreturn_weapon() returns null or a static entry.
            let returning = unsafe { c::autoreturn_weapon(c_object) };
            let tether = (!returning.is_null()
                && unsafe { (*returning).tethered() } != 0
                && unsafe { g::uwep } == c_object)
                .then(|| unsafe { (*returning).range });
            let (mut range, mut recoil) = (0, 0);
            // SAFETY: the object is live; the results are written to locals.
            unsafe {
                c::calc_othrow_ranges(
                    c_object,
                    toss_type,
                    returning,
                    tether.is_some().into(),
                    &raw mut range,
                    &raw mut recoil,
                );
            }
            assert_eq!(
                (range, recoil),
                game.throwing_ranges(object, toss, tether),
                "{context}: otyp {kind} thrown with strength {strength}, wielding {}",
                unsafe { (*wielded).otyp }
            );
        }
    }
    game.hero.attributes.values[A_STR] = saved;
    // SAFETY: as above.
    unsafe { g::uwep = saved_weapon };
    game.hero_extras.worn.weapon = id(saved_weapon);
}

macro_rules! role_tests {
    ($($name:ident: $role:expr,)*) => {
        $(
            #[test]
            fn $name() {
                u_init_matches($role, 1..=200);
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

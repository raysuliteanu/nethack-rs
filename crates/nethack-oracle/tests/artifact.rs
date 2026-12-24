//! Artifact names, existence and discoveries match C: `artifact_name()`,
//! `artifact_name()`, `restrict_name()`, `has_special_ability()`,
//! `confers_luck()`, `found_artifact()`, `find_artifact()`,
//! `discover_artifact()` and `undiscovered_artifact()`, and
//! `init_artifacts()` forgetting what an earlier game made.

use std::ffi::{CStr, CString};
use std::path::Path;

use nethack_data::tables::ids::{
    AFTER_LAST_ARTIFACT, LUCKSTONE, MAXOCLASSES, NROFARTIFACTS, NUM_OBJECTS, SPFX_LUCK,
};
use nethack_data::tables::{ArtifactEffects, ArtifactNumber, ObjectTypeId};
use nethack_oracle::tables::{c_artidisco, c_artiexist};
use nethack_oracle::{Oracle, assert_same_draws};
use nethack_oracle_sys as c;
use nethack_rs::game::Game;
use nethack_rs::object::artifact::{artifact_name, find_artifact_by_name};
use nethack_verification::oracle_startup::OracleOptions;
use nethack_verification::rng_trace;

fn start(oracle: &mut Oracle, role: &str, seed: u64) -> Game {
    let options = OracleOptions {
        seed,
        role: role.to_owned(),
        ..OracleOptions::default()
    };
    oracle.newgame(&options);
    let mut game = options.game();
    game.new_game_prelude(Path::new(nethack_verification::REFERENCE_DAT_DIR), false)
        .expect("Rust newgame");
    game.init_artifacts();
    game
}

/// The port's `artidisco[]` as C holds it, an empty slot as 0.
fn discoveries(game: &Game) -> Vec<i16> {
    let numbers = game.catalog.artifacts.discovered.iter();
    numbers.map(|d| d.map_or(0, |a| a.0)).collect()
}

fn c_str(p: *const std::ffi::c_char) -> Option<String> {
    // SAFETY: C returns a null or a NUL-terminated static string.
    (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
}

#[test]
fn artifact_names_match_c() {
    let mut oracle = Oracle::new();
    let game = start(&mut oracle, "Kni", 1);
    let list = &game.catalog.artifacts.list;
    for m in -1..=i32::from(NROFARTIFACTS) + 1 {
        // SAFETY: artiname() checks its argument.
        let c_name = c_str(unsafe { c::artiname(m) }).expect("artiname");
        assert_eq!(c_name, artifact_name(list, m), "artiname({m})");
    }
    let mut queries: Vec<String> = Vec::new();
    for a in list[1..]
        .iter()
        .take_while(|a| a.object_type != ObjectTypeId(0))
    {
        let name = a.name.expect("artifacts have names");
        queries.push(name.to_owned());
        queries.push(name.to_uppercase());
        queries.push(format!("the {name}"));
        queries.push(name.replace(' ', ""));
        queries.push(name.replace(' ', "-"));
        queries.push(name.replace("The ", ""));
        queries.push(format!("{name}x"));
    }
    queries.extend(["", "the ", "excalibur", "Sting ", "long sword"].map(String::from));
    for q in &queries {
        for fuzzy in [false, true] {
            let cq = CString::new(q.as_str()).expect("no NUL");
            let mut object_type: std::ffi::c_short = 0;
            // SAFETY: a NUL-terminated query and a place for the type.
            let c_found =
                c_str(unsafe { c::artifact_name(cq.as_ptr(), &mut object_type, fuzzy.into()) });
            let rust = find_artifact_by_name(list, q.as_bytes(), fuzzy);
            assert_eq!(
                c_found.map(|n| (n, object_type)),
                rust.map(|(n, t)| (n.to_owned(), t.0)),
                "artifact_name({q:?}, fuzzy {fuzzy})"
            );
        }
    }
}

#[test]
fn restricted_names_match_c() {
    let mut oracle = Oracle::new();
    for (role, seed) in [("Arc", 1), ("Val", 2), ("Sam", 3)] {
        let mut game = start(&mut oracle, role, seed);
        let names: Vec<&str> = game.catalog.artifacts.list[1..]
            .iter()
            .take_while(|a| a.object_type != ObjectTypeId(0))
            .map(|a| a.name.expect("named"))
            .chain(["", "Fred", "the Orb of Detection"])
            .collect();
        for object_type in (MAXOCLASSES as i16..NUM_OBJECTS).map(ObjectTypeId) {
            // SAFETY: the game is set up for object creation.
            let (c_obj, draws) = oracle.call(|| unsafe { c::mksobj(object_type.0.into(), 0, 0) });
            rng_trace::start(&mut game.rng);
            let object = game.make_object(object_type, false, false);
            assert_same_draws(&draws, &rng_trace::take(&mut game.rng), "mksobj");
            for quan in [1, 2] {
                // SAFETY: c_obj is live.
                unsafe { (*c_obj).quan = quan };
                game.objects.get_mut(object).quantity = quan;
                for name in &names {
                    let cname = CString::new(*name).expect("no NUL");
                    // SAFETY: as above.
                    let c_restricted = unsafe { c::restrict_name(c_obj, cname.as_ptr()) } != 0;
                    assert_eq!(
                        c_restricted,
                        game.objects
                            .restrict_name(&game.catalog, object, name.as_bytes()),
                        "{role}: restrict_name(type {} x{quan}, {name:?})",
                        object_type.0
                    );
                }
            }
        }
    }
}

#[test]
fn existence_and_discoveries_match_c() {
    let mut oracle = Oracle::new();
    for seed in 1..=5 {
        let mut game = start(&mut oracle, "Val", seed);
        assert_eq!(
            c_artiexist(),
            game.catalog.artifacts.states,
            "seed {seed}: init"
        );
        assert_eq!(c_artidisco(), discoveries(&game), "seed {seed}: init");
        // Make every artifact that can be made from an ordinary object.
        let types: Vec<ObjectTypeId> = game.catalog.artifacts.list[1..]
            .iter()
            .take_while(|a| a.object_type != ObjectTypeId(0))
            .map(|a| a.object_type)
            .collect();
        for object_type in types {
            // SAFETY: the game is set up for object creation.
            let (c_obj, draws) = oracle.call(|| unsafe {
                let o = c::mksobj(object_type.0.into(), 0, 0);
                c::mk_artifact(o, -128, 99, 1)
            });
            rng_trace::start(&mut game.rng);
            let object = game.make_object(object_type, false, false);
            let object = game.make_artifact(object, 99, true);
            assert_same_draws(&draws, &rng_trace::take(&mut game.rng), "mk_artifact");
            for abil in [SPFX_LUCK.bits(), 1, 2, 0x200, 0x4000] {
                // SAFETY: c_obj is live.
                let c_has = unsafe { c::spec_ability(c_obj, abil as _) } != 0;
                assert_eq!(
                    c_has,
                    game.objects.has_special_ability(
                        &game.catalog,
                        object,
                        ArtifactEffects::from_bits_retain(abil)
                    ),
                    "spec_ability"
                );
            }
            // SAFETY: as above.
            let c_luck = unsafe { c::confers_luck(c_obj) } != 0;
            assert_eq!(
                c_luck,
                game.objects.confers_luck(&game.catalog, object),
                "confers_luck"
            );
            // SAFETY: as above.
            unsafe { c::find_artifact(c_obj) };
            game.find_artifact(object);
        }
        // SAFETY: the game is set up for object creation.
        let luck = unsafe { c::mksobj(LUCKSTONE.0.into(), 0, 0) };
        let rust_luck = game.make_object(LUCKSTONE, false, false);
        // SAFETY: luck is live.
        assert!(
            unsafe { c::confers_luck(luck) } != 0
                && game.objects.confers_luck(&game.catalog, rust_luck)
        );
        assert_eq!(
            c_artiexist(),
            game.catalog.artifacts.states,
            "seed {seed}: found"
        );

        // Discover artifacts in a seeded order, some twice.
        for i in 0..2 * i32::from(NROFARTIFACTS) {
            let m = ((i * 7 + seed as i32) % i32::from(AFTER_LAST_ARTIFACT - 1) + 1) as i16;
            // SAFETY: m is an artifact number.
            let c_undiscovered = unsafe { c::undiscovered_artifact(m) } != 0;
            assert_eq!(
                c_undiscovered,
                game.catalog.undiscovered_artifact(ArtifactNumber(m)),
                "undiscovered {m}"
            );
            if i % 3 != 0 {
                // SAFETY: as above.
                unsafe { c::discover_artifact(m) };
                game.catalog.discover_artifact(ArtifactNumber(m));
            }
            assert_eq!(c_artidisco(), discoveries(&game), "seed {seed}: disco {m}");
        }
        // A new game forgets them all.
        // SAFETY: the oracle owns the C globals.
        unsafe { c::init_artifacts() };
        game.init_artifacts();
        assert_eq!(
            c_artiexist(),
            game.catalog.artifacts.states,
            "seed {seed}: reinit"
        );
        assert_eq!(c_artidisco(), discoveries(&game), "seed {seed}: reinit");
    }
}

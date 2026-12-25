//! Object names: `make_singular()`, `make_plural()` and reading wished-for
//! objects.

use std::ffi::{CStr, CString};
use std::path::Path;

use nethack_oracle::things::c_obj_tree;
use nethack_oracle::{Oracle, assert_same_draws};
use nethack_oracle_sys as c;
use nethack_rs::object::names::grammar::{make_plural, make_singular};
use nethack_rs::object::names::wish_parsing::Wish;
use nethack_verification::object_trees;
use nethack_verification::oracle_startup::OracleOptions;
use nethack_verification::rng_trace;

#[test]
fn makesingular_matches_c() {
    let _oracle = Oracle::new();
    for word in [
        "scrolls",
        "wands of digging",
        "boxes",
        "rubies",
        "cookies",
        "harpies",
        "wolves",
        "cloves of garlic",
        "knives",
        "staves",
        "lenses",
        "boots",
        "men",
        "humans",
        "matzot",
        "algae",
        "bacteria",
        "lice",
        "geese",
        "oxen",
        "foxes",
        "tomatoes",
        "dingoes",
        "lotuses",
        "fungi",
        "tengus",
        "potions labeled foo",
        "They",
        "them",
        "aircraft",
        "zombies",
        "valkyries",
        "elves",
        "dwarves",
        "teeth",
        "erinyes",
        "detect monsters",
        "glass",
        "Cyclopes",
        "mumakil",
        "s",
        "es",
    ] {
        let text = CString::new(word).expect("no NUL");
        // SAFETY: makesingular() returns one of its NUL-terminated buffers.
        let c_word = unsafe { CStr::from_ptr(c::makesingular(text.as_ptr())) };
        assert_eq!(
            String::from_utf8_lossy(&make_singular(word.as_bytes())),
            c_word.to_string_lossy(),
            "{word}"
        );
    }
}

#[test]
fn makeplural_matches_c() {
    let _oracle = Oracle::new();
    for word in [
        "scroll",
        "wand of digging",
        "box",
        "ruby",
        "wolf",
        "dwarf",
        "staff",
        "knife",
        "caveman",
        "human",
        "shaman",
        "mycelium",
        "alga",
        "larva",
        "fungus",
        "lotus",
        "nemesis",
        "gateau",
        "bureau",
        "matzoh",
        "matzo",
        "codex",
        "index",
        "torch",
        "stomach",
        "tomato",
        "dingo",
        "day",
        "fly",
        "it",
        "She",
        "pair of boots",
        "x",
        "fox",
        "muskox",
        "ox",
        "nerf",
        "ya",
        "slime mold",
        "mongoose",
        "aircraft",
    ] {
        let text = CString::new(word).expect("no NUL");
        // SAFETY: makeplural() returns one of its NUL-terminated buffers.
        let c_word = unsafe { CStr::from_ptr(c::makeplural(text.as_ptr())) };
        assert_eq!(
            String::from_utf8_lossy(&make_plural(word.as_bytes())),
            c_word.to_string_lossy(),
            "{word}"
        );
    }
}

/// Wishes whose every step is ported.
const WISHES: [&str; 55] = [
    "scroll of teleportation",
    "ring of teleportation",
    "wand of teleportation",
    "wand of digging",
    "3 scrolls of teleportation",
    "blessed +2 long sword",
    "cursed -1 ring of protection",
    "wand of digging (0:5)",
    "potion of holy water",
    "unholy water",
    "rustproof +1 dwarvish iron helm",
    "ring mail",
    "plate armor",
    "orange",
    "gold",
    "50 gold pieces",
    "/",
    "amulet",
    "elven cloak",
    "speed boots",
    "pick-ax",
    "spellbook of magic missile",
    "bag of tricks",
    "empty bag of tricks",
    "unlabeled scroll",
    "blank spellbook",
    "greased locked chest",
    "broken large box",
    "poisoned 20 arrows",
    "2 daggers",
    "gray stone",
    "worthless piece of blue glass",
    "glass",
    "ruby",
    "tin",
    "spinach",
    "detect monsters",
    "amulet of life saving",
    "nothing",
    "diluted potion of sickness",
    "slime mold",
    "2 slime molds",
    "blessed slime mold",
    "ring",
    "potion",
    "wand",
    "spellbook",
    "amulet of flight",
    "scroll of identification",
    "spellbook of identification",
    "ring of constitution",
    "ring of strength",
    "ring of damage",
    "Helmet of brilliance",
    "zombifying human corpse",
];

#[test]
fn readobjnam_matches_c() {
    let mut oracle = Oracle::new();
    let options = OracleOptions {
        seed: 1,
        ..OracleOptions::default()
    };
    oracle.newgame(&options);
    let mut rust = options.game();
    rust.new_game_prelude(Path::new(nethack_verification::REFERENCE_DAT_DIR), false)
        .expect("initialize new game");
    oracle.load_game(&rust);
    for seed in 1..=20 {
        for wish in WISHES {
            let context = format!("{wish:?} seed {seed}");
            oracle.seed(seed, seed);
            rust.rng = nethack_data::rng::GameRng::new(seed, seed);
            let mut buf = [0 as std::ffi::c_char; 256];
            for (to, &from) in buf.iter_mut().zip(wish.as_bytes()) {
                *to = from as std::ffi::c_char;
            }
            // SAFETY: readobjnam() edits its NUL-terminated buffer.
            let (c_obj, c_draws) =
                oracle.call(|| unsafe { c::readobjnam(buf.as_mut_ptr(), std::ptr::null_mut()) });
            rng_trace::start(&mut rust.rng);
            let wish = rust
                .read_object_name(Some(wish.as_bytes()))
                .unwrap_or_else(|e| panic!("{context}: {e}"));
            assert_same_draws(&c_draws, &rng_trace::take(&mut rust.rng), &context);
            match wish {
                Wish::Object(object) => {
                    assert!(!c_obj.is_null(), "{context}: C made nothing");
                    // SAFETY: C made this object.
                    let c_tree = c_obj_tree(unsafe { &*c_obj });
                    assert_eq!(
                        c_tree,
                        object_trees::tree(&rust.objects, object),
                        "{context}"
                    );
                }
                _ => assert!(c_obj.is_null(), "{context}: Rust made nothing"),
            }
        }
    }
}

fn c_str(p: *const std::ffi::c_char) -> String {
    // SAFETY: C returns a NUL-terminated name in one of its buffers.
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

/// Every name function gives the same text for one object of each type,
/// as made, fully identified, and as a stack of three, for heroes whose
/// role changes names (Samurai's Japanese names, a Priest's curse
/// knowledge); naming leaves both objects alike.
#[test]
fn object_names_match_c() {
    let mut oracle = Oracle::new();
    let first = nethack_data::tables::ids::FIRST_OBJECT.0;
    let last = nethack_data::tables::ids::NUM_OBJECTS;
    let mut named = 0;
    for (seed, role) in [(1, "Arc"), (2, "Sam"), (3, "Pri")] {
        let options = OracleOptions {
            seed,
            role: role.to_owned(),
            ..OracleOptions::default()
        };
        oracle.newgame(&options);
        let mut rust = options.game();
        rust.new_game_prelude(Path::new(nethack_verification::REFERENCE_DAT_DIR), false)
            .expect("initialize new game");
        oracle.load_game(&rust);
        // SAFETY: the oracle owns the C globals; the option defaults the
        // names read, which the in-process oracle does not set up.
        unsafe {
            let f = &mut *(&raw mut nethack_oracle_sys::globals::flags);
            f.implicit_uncursed = rust.flags.implicit_uncursed.into();
        }
        oracle.seed(seed, seed);
        rust.rng = nethack_data::rng::GameRng::new(seed, seed);
        for object_type in (first..last).map(nethack_data::tables::ObjectTypeId) {
            if rust.catalog.object_types.types[object_type.index()]
                .name
                .is_none()
            {
                continue;
            }
            let context = format!("{role} otyp {}", object_type.0);

            // SAFETY: mksobj() makes a free object.
            let (c_obj, c_draws) = oracle.call(|| unsafe { c::mksobj(object_type.0.into(), 1, 0) });
            rng_trace::start(&mut rust.rng);
            let r_obj = rust.make_object(object_type, true, false);
            assert_same_draws(&c_draws, &rng_trace::take(&mut rust.rng), &context);
            // A letter, for telling corpses apart by gender.
            // SAFETY: as below.
            unsafe { (*c_obj).invlet = b'a' as _ };
            rust.objects.get_mut(r_obj).inventory_letter = b'a' as i8;
            for variant in ["as made", "identified", "stacked", "male giant ant"] {
                let ctx = format!("{context} {variant}");
                // SAFETY: as above; the object stays alive.
                let co = unsafe { &mut *c_obj };
                match variant {
                    "identified" => {
                        co.set_known(1);
                        co.set_dknown(1);
                        co.set_bknown(1);
                        co.set_rknown(1);
                        co.set_cknown(1);
                        co.set_lknown(1);
                        let o = rust.objects.get_mut(r_obj);
                        (
                            o.known,
                            o.description_known,
                            o.buc_known,
                            o.erosion_proof_known,
                            o.contents_known,
                            o.lock_known,
                        ) = (true, true, true, true, true, true);
                    }
                    "stacked" => {
                        co.quan = 3;
                        rust.objects.get_mut(r_obj).quantity = 3;
                    }
                    // Species 0, which the check for corpses that differ
                    // only by gender takes for every empty letter.
                    "male giant ant" if object_type == nethack_data::tables::ids::CORPSE => {
                        co.corpsenm = 0;
                        co.spe = nethack_data::tables::ids::CORPSTAT_MALE;
                        let o = rust.objects.get_mut(r_obj);
                        o.corpse_species = 0;
                        o.special = nethack_data::tables::ids::CORPSTAT_MALE;
                    }
                    "male giant ant" => continue,
                    _ => {}
                }
                let names = |rust: &mut nethack_rs::game::Game| {
                    vec![
                        rust.object_name(r_obj),
                        rust.full_object_name(r_obj),
                        rust.object_name_with_corpse(r_obj),
                        rust.killer_object_name(r_obj),
                        rust.object_name_with_verb(r_obj, Some("bump")),
                        rust.a_simple_object_name(r_obj),
                        rust.the_simple_object_name(r_obj),
                        rust.bare_artifact_name(r_obj),
                        rust.your_object_name(r_obj),
                        rust.your_object_name_capitalized(r_obj),
                        rust.your_object_with_verb(r_obj, Some("bump")),
                        rust.your_simple_name_capitalized(r_obj),
                        rust.full_object_name_capitalized(r_obj),
                        rust.the_object_with_verb(r_obj, Some("bump")),
                        {
                            let x = rust.object_name(r_obj);
                            rust.catalog.the(&mut rust.program, &x)
                        },
                        rust.my_your_name(r_obj),
                        {
                            rust.context
                                .mark_puzzling_corpses(&rust.objects, Some(r_obj));
                            rust.full_object_name_with_gender(r_obj)
                        },
                        rust.full_object_name_with_price_and_gender(r_obj),
                    ]
                };
                // SAFETY: the C object is alive; the verb is a literal.
                let (c_names, _) = oracle.call(|| unsafe {
                    vec![
                        c_str(c::xname(c_obj)),
                        c_str(c::doname(c_obj)),
                        c_str(c::cxname(c_obj)),
                        c_str(c::killer_xname(c_obj)),
                        c_str(c::aobjnam(c_obj, c"bump".as_ptr())),
                        c_str(c::ansimpleoname(c_obj)),
                        c_str(c::thesimpleoname(c_obj)),
                        c_str(c::bare_artifactname(c_obj)),
                        c_str(c::yname(c_obj)),
                        c_str(c::Yname2(c_obj)),
                        c_str(c::yobjnam(c_obj, c"bump".as_ptr())),
                        c_str(c::Ysimple_name2(c_obj)),
                        c_str(c::Doname2(c_obj)),
                        c_str(c::Tobjnam(c_obj, c"bump".as_ptr())),
                        c_str(c::the(c::xname(c_obj))),
                        c_str(c::my_your_name(c_obj)),
                        {
                            c::check_for_puzzling_nonmerge(c_obj);
                            c_str(c::doname_with_cgender(c_obj))
                        },
                        c_str(c::doname_with_price_and_cgender(c_obj)),
                    ]
                });
                let r_names = names(&mut rust);
                assert_eq!(c_names, r_names, "{ctx}");
                // SAFETY: as above.
                let c_tree = c_obj_tree(unsafe { &*c_obj });
                assert_eq!(
                    c_tree,
                    object_trees::tree(&rust.objects, r_obj),
                    "{ctx}: the object"
                );
                named += 1;
            }
        }
    }
    assert!(named > 1000, "only {named} objects named");
}

/// What T-shirts say: `tshirt_text()`'s texts, picked by the shirt's id.
#[test]
fn t_shirt_texts_match_c() {
    let mut oracle = Oracle::new();
    let options = OracleOptions {
        seed: 1,
        role: "Tou".to_owned(),
        ..OracleOptions::default()
    };
    oracle.newgame(&options);
    let mut rust = options.game();
    rust.new_game_prelude(Path::new(nethack_verification::REFERENCE_DAT_DIR), false)
        .expect("initialize new game");
    oracle.load_game(&rust);
    let shirt = nethack_data::tables::ids::T_SHIRT;
    // SAFETY: mksobj() makes a free object, not eroded when not initialized.
    let (c_obj, _) = oracle.call(|| unsafe { c::mksobj(shirt.0.into(), 0, 0) });
    let r_obj = rust.make_object(shirt, false, false);
    // More ids than there are texts, so that each text comes up.
    for id in 0..200u32 {
        // SAFETY: the C object is alive.
        unsafe { (*c_obj).o_id = id };
        rust.objects.get_mut(r_obj).id = id;
        let mut buf = [0 as std::ffi::c_char; 256];
        // SAFETY: tshirt_text() writes a NUL-terminated text of at most
        // BUFSZ bytes into the buffer.
        let (text, _) = oracle.call(|| unsafe { c_str(c::tshirt_text(c_obj, buf.as_mut_ptr())) });
        assert_eq!(
            text,
            rust.objects.t_shirt_text(&rust.clock, &mut rust.rng, r_obj),
            "o_id {id}"
        );
    }
}

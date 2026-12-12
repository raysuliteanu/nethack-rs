//! Object names: `makesingular()`, `makeplural()` and reading wished-for
//! objects.

use std::ffi::{CStr, CString};
use std::path::Path;

use nethack_oracle::things::c_obj_tree;
use nethack_oracle::{Oracle, assert_same_draws};
use nethack_oracle_sys as c;
use nethack_rs::object_names::{Wish, makeplural, makesingular};
use nethack_rs::startup::StartupOptions;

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
            String::from_utf8_lossy(&makesingular(word.as_bytes())),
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
            String::from_utf8_lossy(&makeplural(word.as_bytes())),
            c_word.to_string_lossy(),
            "{word}"
        );
    }
}

/// Wishes whose every step is ported.
const WISHES: [&str; 47] = [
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
];

#[test]
fn readobjnam_matches_c() {
    let mut oracle = Oracle::new();
    let options = StartupOptions {
        seed: 1,
        ..StartupOptions::default()
    };
    oracle.newgame(&options);
    let mut rust = options.game();
    rust.new_game_prelude(Path::new(nethack_rs::REFERENCE_DAT_DIR), false)
        .expect("initialize new game");
    oracle.load_game(&rust);
    for seed in 1..=20 {
        for wish in WISHES {
            let context = format!("{wish:?} seed {seed}");
            oracle.seed(seed, seed);
            rust.rng = nethack_rs::rng::GameRng::new(seed, seed);
            let mut buf = [0 as std::ffi::c_char; 256];
            for (to, &from) in buf.iter_mut().zip(wish.as_bytes()) {
                *to = from as std::ffi::c_char;
            }
            // SAFETY: readobjnam() edits its NUL-terminated buffer.
            let (c_obj, c_draws) =
                oracle.call(|| unsafe { c::readobjnam(buf.as_mut_ptr(), std::ptr::null_mut()) });
            rust.rng.start_trace();
            let wish = rust
                .readobjnam(Some(wish.as_bytes()))
                .unwrap_or_else(|e| panic!("{context}: {e}"));
            assert_same_draws(&c_draws, &rust.rng.take_trace(), &context);
            match wish {
                Wish::Object(otmp) => {
                    assert!(!c_obj.is_null(), "{context}: C made nothing");
                    // SAFETY: C made this object.
                    let c_tree = c_obj_tree(unsafe { &*c_obj });
                    assert_eq!(c_tree, rust.objects.tree(otmp), "{context}");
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
    let first = nethack_rs::tables::ids::FIRST_OBJECT;
    let last = nethack_rs::tables::ids::NUM_OBJECTS;
    let mut named = 0;
    for (seed, role) in [(1, "Arc"), (2, "Sam"), (3, "Pri")] {
        let options = StartupOptions {
            seed,
            role: role.to_owned(),
            ..StartupOptions::default()
        };
        oracle.newgame(&options);
        let mut rust = options.game();
        rust.new_game_prelude(Path::new(nethack_rs::REFERENCE_DAT_DIR), false)
            .expect("initialize new game");
        oracle.load_game(&rust);
        // SAFETY: the oracle owns the C globals; the option defaults the
        // names read, which the in-process oracle does not set up.
        unsafe {
            let f = &mut *(&raw mut nethack_oracle_sys::globals::flags);
            f.implicit_uncursed = rust.flags.implicit_uncursed.into();
        }
        oracle.seed(seed, seed);
        rust.rng = nethack_rs::rng::GameRng::new(seed, seed);
        for otyp in first..last {
            if rust.object_types.types[otyp as usize].name.is_none() {
                continue;
            }
            let context = format!("{role} otyp {otyp}");
            // SAFETY: mksobj() makes a free object.
            let (c_obj, c_draws) = oracle.call(|| unsafe { c::mksobj(otyp.into(), 1, 0) });
            rust.rng.start_trace();
            let r_obj = rust.mksobj(otyp, true, false);
            assert_same_draws(&c_draws, &rust.rng.take_trace(), &context);
            for variant in ["as made", "identified", "stacked"] {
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
                            o.erodeproof_known,
                            o.contents_known,
                            o.lock_known,
                        ) = (true, true, true, true, true, true);
                    }
                    "stacked" => {
                        co.quan = 3;
                        rust.objects.get_mut(r_obj).quantity = 3;
                    }
                    _ => {}
                }
                let names = |rust: &mut nethack_rs::game::Game| {
                    vec![
                        rust.xname(r_obj),
                        rust.doname(r_obj),
                        rust.cxname(r_obj),
                        rust.killer_xname(r_obj),
                        rust.aobjnam(r_obj, Some("bump")),
                        rust.ansimpleoname(r_obj),
                        rust.thesimpleoname(r_obj),
                        rust.bare_artifactname(r_obj),
                        rust.yname(r_obj),
                        rust.yname2(r_obj),
                        rust.yobjnam(r_obj, Some("bump")),
                        rust.ysimple_name2(r_obj),
                        rust.doname2(r_obj),
                        rust.tobjnam(r_obj, Some("bump")),
                        {
                            let x = rust.xname(r_obj);
                            rust.the(&x)
                        },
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
                    ]
                });
                let r_names = names(&mut rust);
                assert_eq!(c_names, r_names, "{ctx}");
                // SAFETY: as above.
                let c_tree = c_obj_tree(unsafe { &*c_obj });
                assert_eq!(c_tree, rust.objects.tree(r_obj), "{ctx}: the object");
                named += 1;
            }
        }
    }
    assert!(named > 1000, "only {named} objects named");
}

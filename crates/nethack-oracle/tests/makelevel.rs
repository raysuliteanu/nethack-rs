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
use nethack_rs::level_generation::LevelGenerationError;
use nethack_rs::object::Object;
use nethack_verification::object_trees;
use nethack_verification::oracle_startup::OracleOptions;
use nethack_verification::rng_trace;

/// How a game ended.
enum Outcome {
    Matched,
    /// The level needs code that is not ported yet; the message names it.
    Unported(String),
}

/// Whether `error` means code that is not ported yet: an explicit error,
/// or a level script calling a `des` function the port lacks.
fn unported(error: &LevelGenerationError) -> Option<String> {
    let text = error.to_string();
    let missing = text.find("attempt to call a nil value (field '").map(|at| {
        format!(
            "Lua function {}()",
            text[at + 36..].split('\'').next().unwrap_or("")
        )
    });
    match error {
        LevelGenerationError::Unsupported(what) => Some((*what).to_owned()),
        _ if missing.is_some() => missing,
        _ if text.contains("not ported") => Some(
            text.split(" (line")
                .next()
                .unwrap_or(&text)
                .rsplit(": ")
                .next()
                .unwrap_or(&text)
                .to_owned(),
        ),
        _ => None,
    }
}

/// The objects of a C object list, with their contents.
fn c_object_list(mut object: *mut c::obj) -> Vec<Object> {
    let mut objects = Vec::new();
    while !object.is_null() {
        // SAFETY: C object lists are well formed.
        objects.extend(c_obj_tree(unsafe { &*object }));
        object = unsafe { (*object).nobj };
    }
    objects
}

fn rust_object_list(rust: &Game, head: Option<ObjectId>) -> Vec<Object> {
    object_trees::trees(&rust.objects, head)
}

/// Makes and finalizes level `level` of dungeon `dungeon` in both engines from the same
/// state and compares the RNG draws and everything the level holds.
/// `oracle` may have made earlier games; their cached theme Lua state is
/// dropped first, as a new C process would not have it.
fn assert_makelevel_matches_c(oracle: &mut Oracle, seed: u64, level: i16) -> Outcome {
    assert_level_matches_c(oracle, seed, LevelAddress { dungeon: 0, level })
}

/// As [`assert_level_matches_c_as`] for the default role, an Archeologist.
fn assert_level_matches_c(oracle: &mut Oracle, seed: u64, address: LevelAddress) -> Outcome {
    assert_level_matches_c_as(oracle, seed, address, &OracleOptions::default().role)
}

fn assert_level_matches_c_as(
    oracle: &mut Oracle,
    seed: u64,
    address: LevelAddress,
    role: &str,
) -> Outcome {
    let level = address.level;
    let context = format!("makelevel seed {seed} role {role:?} level {address:?}");
    let options = OracleOptions {
        seed,
        role: role.to_owned(),
        ..OracleOptions::default()
    };
    // SAFETY: the oracle owns the C globals; no Lua state is in use.
    unsafe { c::free_luathemes(c::lua_theme_group_all_themes) };
    oracle.newgame(&options);
    let mut rust = options.game();
    rust.new_game_prelude(Path::new(nethack_verification::REFERENCE_DAT_DIR), false)
        .expect("initialize new game");
    rust.hero.level = address;
    rust.hero.experience_level = 1;
    rust.hero.alignment.kind = 1;
    // C's hero enters the tutorial from the first level, where its
    // portals lead back to.
    if address.dungeon == rust.topology.special_dungeons.tutorial {
        rust.hero.came_from = LevelAddress {
            dungeon: 0,
            level: 1,
        };
    }
    rust.level_generation.making_level = true;
    // Distinct turns in every game, for every level of every dungeon: C's
    // align_shift() caches the special-level lookup by turn and level in
    // statics that outlive a game.
    rust.clock.moves =
        1 + seed as i64 * 10_000 + i64::from(address.dungeon) * 100 + i64::from(level);
    oracle.load_game(&rust);
    // SAFETY: the oracle owns the C globals; mklev() sets in_mklev.
    unsafe {
        (*(&raw mut g::svm)).moves = rust.clock.moves;
        (*(&raw mut g::gi)).in_mklev = 1;
    }
    oracle.seed(seed, seed);
    rust.rng = nethack_data::rng::GameRng::new(seed, seed);

    // SAFETY: as above.
    let ((), c_draws) = oracle.call(|| unsafe {
        staticfn::makelevel();
        c::level_finalize_topology();
    });
    rng_trace::start(&mut rust.rng);
    let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rust.generate_level(Path::new(nethack_verification::REFERENCE_DAT_DIR))
    }));
    let made = match made {
        Ok(made) => made,
        Err(payload) => {
            let message = payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                .unwrap_or_default();
            if message.contains("not ported") {
                return Outcome::Unported(message);
            }
            panic!("{context}: {message}");
        }
    };
    match made {
        Ok(()) => {}
        Err(error) => match unported(&error) {
            Some(what) => return Outcome::Unported(what),
            None => panic!("{context}: {error}"),
        },
    }
    rust.level_finalize_topology();
    assert_same_draws(&c_draws, &rng_trace::take(&mut rust.rng), &context);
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
        rust_object_list(&rust, rust.level.floor_objects),
        "{context}: floor objects"
    );
    assert_eq!(
        c_buried,
        rust_object_list(&rust, rust.level.buried_objects),
        "{context}: buried objects"
    );
    let rust_monsters = rust
        .monsters
        .monster_chain(rust.level.monsters)
        .into_iter()
        .map(|id| rust.monsters.get(id).clone())
        .collect::<Vec<_>>();
    assert_eq!(c_monsters, rust_monsters, "{context}: monsters");
    // SAFETY: the C migration lists are well formed.
    let (c_migrating_objs, c_migrating_mons) = unsafe {
        let gm = &*(&raw const g::gm);
        (
            c_object_list(gm.migrating_objs),
            c_nmon_chain(gm.migrating_mons),
        )
    };
    assert_eq!(
        c_migrating_objs,
        rust_object_list(&rust, rust.off_level_lists.migrating_objects),
        "{context}: migrating objects"
    );
    let rust_migrating = rust
        .monsters
        .monster_chain(rust.off_level_lists.migrating_monsters)
        .into_iter()
        .map(|id| rust.monsters.get(id).clone())
        .collect::<Vec<_>>();
    assert_eq!(
        c_migrating_mons, rust_migrating,
        "{context}: migrating monsters"
    );
    // SAFETY: the C damage list is well formed.
    let c_damage = unsafe {
        let mut list = Vec::new();
        let mut d = (*(&raw const g::svl)).level.damagelist;
        while !d.is_null() {
            let x = &*d;
            list.push(nethack_rs::dungeon::level::Damage {
                when: x.when,
                cost: x.cost,
                place: nethack_data::support::coord::Coord {
                    x: x.place.x,
                    y: x.place.y,
                },
                terrain: x.typ,
                flags: x.flags,
            });
            d = x.next;
        }
        list
    };
    assert_eq!(c_damage, rust.level.damage, "{context}: shop damage");
    // SAFETY: the C bubble list is well formed.
    let c_bubbles = unsafe {
        let mut list = Vec::new();
        let mut b = (*(&raw const g::svb)).bbubbles;
        while !b.is_null() {
            let x = &*b;
            // mk_bubble() copies only the width, height and rows, leaving
            // the rest of a short bubble's mask uninitialized; nothing reads
            // it.
            let mut bm = [0; nethack_rs::dungeon::level::MAX_BMASK + 2];
            let used = usize::from(x.bm[1]) + 2;
            bm[..used].copy_from_slice(&x.bm[..used]);
            list.push(nethack_rs::dungeon::level::Bubble {
                top_left: nethack_data::support::coord::Coord { x: x.x, y: x.y },
                dx: x.dx,
                dy: x.dy,
                bitmap: bm,
            });
            b = x.next;
        }
        list
    };
    assert_eq!(c_bubbles, rust.level.bubbles, "{context}: bubbles");
    if !c_bubbles.is_empty() {
        // SAFETY: plain C globals.
        let c_area = unsafe {
            [
                (*(&raw const g::svx)).xmin as i16,
                (*(&raw const g::svy)).ymin as i16,
                (*(&raw const g::svx)).xmax as i16,
                (*(&raw const g::svy)).ymax as i16,
            ]
        };
        assert_eq!(c_area, rust.level.bubble_area, "{context}: bubble area");
    }
    let (c_timers, c_timer_id) = c_timers();
    assert_eq!(c_timers, rust.level_extras.timers, "{context}: timers");
    assert_eq!(
        c_timer_id, rust.level_extras.next_timer_id,
        "{context}: timer id"
    );
    assert_eq!(c_lights(), rust.level_extras.lights, "{context}: lights");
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
    let mut unported = std::collections::BTreeMap::<String, usize>::new();
    for level in [1, 2, 4, 8, 12, 16, 18] {
        for seed in 1..=200 {
            match assert_makelevel_matches_c(&mut oracle, seed, level) {
                Outcome::Matched => matched += 1,
                Outcome::Unported(what) => {
                    not_ordinary += 1;
                    *unported.entry(what).or_default() += 1;
                }
            }
        }
    }
    eprintln!("{matched} levels matched");
    assert!(
        unported.is_empty(),
        "{not_ordinary} not ported: {unported:#?}"
    );
    assert_eq!(matched, 7 * 200, "every depth for every seed");
}

/// The levels between Medusa and the Castle: four in five are random
/// mazes, the rest ordinary levels.
#[test]
fn mazes_match_c() {
    let mut oracle = Oracle::new();
    let mut matched = 0;
    for seed in 1..=200 {
        let options = OracleOptions {
            seed,
            ..OracleOptions::default()
        };
        let mut game = options.game();
        game.new_game_prelude(Path::new(nethack_verification::REFERENCE_DAT_DIR), false)
            .expect("initialize new game");
        let level = |name| game.topology.named_levels[name].level;
        for level in level("medusa") + 1..level("castle") {
            match assert_makelevel_matches_c(&mut oracle, seed, level) {
                Outcome::Matched => matched += 1,
                Outcome::Unported(what) => panic!("seed {seed} level {level}: {what}"),
            }
        }
    }
    eprintln!("{matched} levels matched");
    assert!(matched >= 200, "only {matched} levels compared");
}

/// Every special level the dungeon places, for 200 seeds.
#[test]
fn special_levels_match_c() {
    let mut oracle = Oracle::new();
    let mut matched = std::collections::BTreeMap::<String, usize>::new();
    let mut unported = std::collections::BTreeMap::<String, usize>::new();
    for seed in 1..=200 {
        let options = OracleOptions {
            seed,
            ..OracleOptions::default()
        };
        let mut game = options.game();
        game.new_game_prelude(Path::new(nethack_verification::REFERENCE_DAT_DIR), false)
            .expect("initialize new game");
        let levels: Vec<_> = game
            .topology
            .special_levels
            .iter()
            .map(|l| (l.definition.name.clone(), l.address))
            // The Planes' placeholder has no level file; C reports that
            // with impossible() and never goes there.
            .filter(|(name, _)| name != "dummy")
            .collect();
        for (name, address) in levels {
            match assert_level_matches_c(&mut oracle, seed, address) {
                Outcome::Matched => *matched.entry(name).or_default() += 1,
                Outcome::Unported(what) => {
                    *unported.entry(format!("{name}: {what}")).or_default() += 1
                }
            }
        }
    }
    eprintln!("matched: {matched:#?}");
    assert!(unported.is_empty(), "not ported: {unported:#?}");
}

/// Every level of every dungeon, with the role changing by seed so that
/// each role's quest is made: the in-process check for Phase 4.
#[test]
fn all_levels_match_c() {
    const ROLES: [&str; 13] = [
        "Arc", "Bar", "Cav", "Hea", "Kni", "Mon", "Pri", "Rog", "Ran", "Sam", "Tou", "Val", "Wiz",
    ];
    let mut oracle = Oracle::new();
    let mut matched = 0;
    let mut unported = std::collections::BTreeMap::<String, usize>::new();
    for seed in 1..=200 {
        let role = ROLES[seed as usize % ROLES.len()];
        let options = OracleOptions {
            seed,
            role: role.to_owned(),
            ..OracleOptions::default()
        };
        let mut game = options.game();
        game.new_game_prelude(Path::new(nethack_verification::REFERENCE_DAT_DIR), false)
            .expect("initialize new game");
        let mut levels = Vec::new();
        for (dungeon, d) in game.topology.dungeons.iter().enumerate() {
            for level in 1..=d.level_count {
                let address = LevelAddress {
                    dungeon: dungeon as i16,
                    level,
                };
                // The Planes' placeholder has no level file.
                if game
                    .topology
                    .is_special(address)
                    .is_some_and(|l| l.definition.name == "dummy")
                {
                    continue;
                }
                levels.push((d.definition.name.clone(), address));
            }
        }
        for (name, address) in levels {
            match assert_level_matches_c_as(&mut oracle, seed, address, role) {
                Outcome::Matched => matched += 1,
                Outcome::Unported(what) => {
                    *unported.entry(format!("{name}: {what}")).or_default() += 1;
                }
            }
        }
    }
    eprintln!("{matched} levels matched");
    assert!(unported.is_empty(), "not ported: {unported:#?}");
    // Every level of every dungeon (but the Planes' placeholder) for 200
    // seeds; fewer would mean levels are being skipped.
    assert!(matched >= 15_000, "only {matched} levels compared");
}

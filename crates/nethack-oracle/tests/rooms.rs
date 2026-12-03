//! Room creation, sorting and topology match C from the same state.

use std::path::Path;

use nethack_oracle::things::{c_lights, c_nmon_chain, c_obj_tree, c_timers};
use nethack_oracle::{Oracle, assert_same_draws, assert_same_level, staticfn};
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_rs::dungeon::LevelAddress;
use nethack_rs::game::Game;
use nethack_rs::level::{Level, Room};
use nethack_rs::rng::{GameRng, RngStream};
use nethack_rs::startup::StartupOptions;

/// A game on level 1 of the Dungeons of Doom, whose depth C reads for room
/// lighting, with an empty level.
fn level_one_game() -> Game {
    let mut game = Game::new(1, 1);
    game.init_dungeons(Path::new(nethack_rs::REFERENCE_DAT_DIR), false, "Arc")
        .expect("initialize dungeons");
    game.hero.level = LevelAddress {
        dungeon: 0,
        level: 1,
    };
    game
}

fn themed_join(oracle: &mut Oracle, rust: &mut Game, a: usize, b: usize, nxcor: bool, step: usize) {
    let ((), c_draws) = oracle.call(|| unsafe {
        staticfn::join(a as _, b as _, nxcor.into());
    });
    rust.rng.start_trace();
    rust.join(a, b, nxcor);
    let context = format!("themed corridor join {step}: {a} -> {b}, nxcor={nxcor}");
    assert_same_draws(&c_draws, &rust.rng.take_trace(), &context);
    assert_same_level(&oracle.game_level(&rust.level), &rust.level, &context);
}

fn themed_random(oracle: &mut Oracle, rust: &mut Game, bound: i32) -> i32 {
    let (c_result, c_draws) = oracle.call(|| unsafe { c::rn2(bound) });
    rust.rng.start_trace();
    let result = rust.rng.rn2(bound);
    assert_same_draws(&c_draws, &rust.rng.take_trace(), "corridor loop control");
    assert_eq!(c_result, result);
    result
}

fn themed_make_corridors(oracle: &mut Oracle, rust: &mut Game) {
    let mut step = 0;
    for a in 0..rust.level.rooms.len().saturating_sub(1) {
        themed_join(oracle, rust, a, a + 1, false, step);
        step += 1;
        if themed_random(oracle, rust, 50) == 0 {
            break;
        }
    }
    for a in 0..rust.level.rooms.len().saturating_sub(2) {
        if rust.level.smeq[a] != rust.level.smeq[a + 2] {
            themed_join(oracle, rust, a, a + 2, false, step);
            step += 1;
        }
    }
    let mut any = true;
    for a in 0..rust.level.rooms.len() {
        if !any {
            break;
        }
        any = false;
        for b in 0..rust.level.rooms.len() {
            if rust.level.smeq[a] != rust.level.smeq[b] {
                themed_join(oracle, rust, a, b, false, step);
                step += 1;
                any = true;
            }
        }
    }
    if rust.level.rooms.len() > 2 {
        for _ in 0..themed_random(oracle, rust, rust.level.rooms.len() as i32) + 4 {
            let a = themed_random(oracle, rust, rust.level.rooms.len() as i32) as usize;
            let mut b = themed_random(oracle, rust, rust.level.rooms.len() as i32 - 2) as usize;
            if b >= a {
                b += 2;
            }
            themed_join(oracle, rust, a, b, true, step);
            step += 1;
        }
    }
}

/// C `topologize()` takes one room; the port does every room.
fn c_topologize_all() {
    // SAFETY: the oracle owns the C globals and svn.nroom rooms are set.
    unsafe {
        let svr = &mut *(&raw mut g::svr);
        let nroom = (*(&raw const g::svn)).nroom as usize;
        for room in &mut svr.rooms[..nroom] {
            c::topologize(room);
        }
    }
}

#[test]
fn create_room_matches_c() {
    let mut oracle = Oracle::new();
    let mut game = level_one_game();
    for seed in 1..=100 {
        let context = format!("seed {seed}");
        game.level = Level::default();
        oracle.load_game(&game);
        // SAFETY: resets C's free-rectangle list to the state of a new
        // Level's.
        unsafe { c::init_rect() };
        oracle.seed(seed, seed);
        let (c_created, c_draws) = oracle.call(|| {
            let created: Vec<bool> = (0..3)
                // SAFETY: -1 asks C to choose every dimension at random.
                .map(|_| unsafe {
                    c::create_room(-1, -1, -1, -1, -1, -1, c::roomtype_types_OROOM as _, -1)
                } != 0)
                .collect();
            // SAFETY: as above.
            unsafe { c::sort_rooms() };
            c_topologize_all();
            created
        });

        let mut rust = Level::default();
        let mut rng = GameRng::new(seed, seed);
        rng.start_trace();
        let created: Vec<bool> = (0..3)
            .map(|_| rust.create_room(&mut rng).expect("create room"))
            .collect();
        rust.sort_rooms();
        rust.topologize();

        assert_same_draws(&c_draws, &rng.take_trace(), &context);
        assert_eq!(c_created, created, "{context}: rooms created");
        assert_same_level(&oracle.level(&rust), &rust, &context);
    }
}

#[test]
fn add_room_matches_c() {
    let mut oracle = Oracle::new();
    let mut game = level_one_game();
    game.level = Level::default();
    oracle.load_game(&game);
    let rooms = [
        (2, 2, 7, 7, true),
        (15, 3, 20, 8, false),
        (30, 3, 35, 8, true),
    ];
    let ((), c_draws) = oracle.call(|| {
        for (lx, ly, hx, hy, lit) in rooms {
            // SAFETY: the rooms fit on the map and do not overlap.
            unsafe { c::add_room(lx, ly, hx, hy, lit.into(), c::roomtype_types_OROOM as _, 0) };
        }
    });

    let mut rust = Level::default();
    for (lx, ly, hx, hy, lit) in rooms {
        rust.add_generated_room(lx, ly, hx, hy, lit);
    }

    assert_same_draws(&c_draws, &[], "add_room");
    assert_same_level(&oracle.level(&rust), &rust, "add_room");
}

#[test]
fn sort_rooms_renumbers_like_c() {
    let mut oracle = Oracle::new();
    let mut game = level_one_game();
    // Sorting by lx moves the rooms in a cycle (0 -> 2, 1 -> 0, 2 -> 1),
    // which a mapping and its inverse handle differently.
    let mut level = Level::default();
    level.add_room(Room::ordinary(30, 33, 2, 4));
    level.add_room(Room::ordinary(10, 13, 2, 4));
    level.add_room(Room::ordinary(20, 23, 2, 4));
    for (index, room) in level.rooms.iter_mut().enumerate() {
        room.roomnoidx = index;
    }
    game.level = level.clone();
    oracle.load_game(&game);
    // SAFETY: the C state was just loaded.
    let ((), c_draws) = oracle.call(|| unsafe { c::sort_rooms() });

    let mut rust = level;
    rust.sort_rooms();

    assert_same_draws(&c_draws, &[], "sort_rooms");
    assert_same_level(&oracle.level(&rust), &rust, "sort_rooms");
}

#[test]
fn make_rooms_matches_c() {
    let mut oracle = Oracle::new();
    let mut game = level_one_game();
    for seed in 1..=200 {
        let context = format!("seed {seed}");
        game.level = Level::default();
        oracle.load_game(&game);
        // SAFETY: resets C's free-rectangle list to a new Level's.
        unsafe { c::init_rect() };
        oracle.seed(seed, seed);
        // C makerooms() without themed rooms, which the port does not have
        // yet, then the sort and topology steps that Level::make_rooms adds.
        let ((), c_draws) = oracle.call(|| {
            // SAFETY: the C level state was just loaded.
            unsafe {
                while ((*(&raw const g::svn)).nroom as u32) < g::MAXNROFROOMS - 1
                    && !c::rnd_rect().is_null()
                {
                    if c::create_room(-1, -1, -1, -1, -1, -1, c::roomtype_types_OROOM as _, -1) == 0
                    {
                        break;
                    }
                }
                c::sort_rooms();
            }
            c_topologize_all();
        });

        let mut rust = Level::default();
        let mut rng = GameRng::new(seed, seed);
        rng.start_trace();
        rust.make_rooms(&mut rng).expect("make rooms");

        assert_same_draws(&c_draws, &rng.take_trace(), &context);
        assert_same_level(&oracle.level(&rust), &rust, &context);
    }
}

/// The vault step that C makelevel() runs inline after make_niches().
///
/// # Safety
///
/// The oracle owns the C globals and a level is being made.
unsafe fn c_vault_step() {
    const VAULT: i32 = c::roomtype_types_VAULT as i32;
    unsafe {
        let gv = &mut *(&raw mut g::gv);
        let svn = &*(&raw const g::svn);
        let svr = &mut *(&raw mut g::svr);
        let svl = &mut *(&raw mut g::svl);
        if gv.vault_x == -1 {
            return;
        }
        let (mut w, mut h): (c::coordxy, c::coordxy) = (1, 1);
        let mut fill = c::check_room(&mut gv.vault_x, &mut w, &mut gv.vault_y, &mut h, 1) != 0;
        if !fill
            && !c::rnd_rect().is_null()
            && c::create_room(-1, -1, 2, 2, -1, -1, VAULT as _, 1) != 0
        {
            let nroom = svn.nroom as usize;
            gv.vault_x = svr.rooms[nroom].lx;
            gv.vault_y = svr.rooms[nroom].ly;
            fill = c::check_room(&mut gv.vault_x, &mut w, &mut gv.vault_y, &mut h, 1) != 0;
            if !fill {
                svr.rooms[nroom].hx = -1;
            }
        }
        if fill {
            let (x, y) = (gv.vault_x, gv.vault_y);
            c::add_room(x, y, x + w, y + h, 1, VAULT as _, 0);
            svl.level.flags.set_has_vault(1);
            let vault = &mut svr.rooms[svn.nroom as usize - 1];
            vault.needfill = 1; // FILL_NORMAL
            c::fill_special_room(vault);
            staticfn::mk_knox_portal(x + w, y + h);
            if svl.level.flags.noteleport() == 0 && c::rn2(3) == 0 {
                staticfn::makevtele();
            }
        }
    }
}

/// The special room choice that C makelevel() runs inline after the vault.
///
/// # Safety
///
/// The oracle owns the C globals and a level is being made.
unsafe fn c_special_room_step(room_threshold: i32) {
    unsafe {
        let svn = &*(&raw const g::svn);
        let svm = &*(&raw const g::svm);
        let u = &mut *(&raw mut g::u);
        let u_depth = i32::from(c::depth(&raw mut u.uz));
        let medusa = i32::from(c::depth(
            &raw mut (*(&raw mut g::svd)).dungeon_topology.d_medusa_level,
        ));
        // G_GONE: genocided or extinct.
        let gone = |pm: i32| svm.mvitals[pm as usize].mvflags & 0x03 != 0;
        let kind = if u_depth > 1
            && u_depth < medusa
            && svn.nroom >= room_threshold
            && c::rn2(u_depth) < 3
        {
            c::roomtype_types_SHOPBASE
        } else if u_depth > 4 && c::rn2(6) == 0 {
            c::roomtype_types_COURT
        } else if u_depth > 5 && c::rn2(8) == 0 && !gone(c::monnums_PM_LEPRECHAUN) {
            c::roomtype_types_LEPREHALL
        } else if u_depth > 6 && c::rn2(7) == 0 {
            c::roomtype_types_ZOO
        } else if u_depth > 8 && c::rn2(5) == 0 {
            c::roomtype_types_TEMPLE
        } else if u_depth > 9 && c::rn2(5) == 0 && !gone(c::monnums_PM_KILLER_BEE) {
            c::roomtype_types_BEEHIVE
        } else if u_depth > 11 && c::rn2(6) == 0 {
            c::roomtype_types_MORGUE
        } else if u_depth > 12 && c::rn2(8) == 0 && !c::antholemon().is_null() {
            c::roomtype_types_ANTHOLE
        } else if u_depth > 14 && c::rn2(4) == 0 && !gone(c::monnums_PM_SOLDIER) {
            c::roomtype_types_BARRACKS
        } else if u_depth > 15 && c::rn2(6) == 0 {
            c::roomtype_types_SWAMP
        } else if u_depth > 16 && c::rn2(8) == 0 && !gone(c::monnums_PM_COCKATRICE) {
            c::roomtype_types_COCKNEST
        } else {
            return;
        };
        c::do_mkroom(kind as _);
    }
}

/// Themes that need code a later checklist item ports fail with an error
/// naming it.
const DEFERRED_THEMES: &str = "(checklist 4.1.5)";

/// Makes the rooms of Dungeons of Doom level `level` in both engines, then
/// its stairs and corridors, and compares them. Returns false, comparing
/// nothing, if a theme needs code that [`DEFERRED_THEMES`] covers. `oracle`
/// may have made earlier games; their cached theme Lua state is dropped
/// first, as a new C process would not have it.
fn assert_themed_make_rooms_matches_c(oracle: &mut Oracle, seed: u64, level: i16) -> bool {
    let context = format!("themed makerooms seed {seed} level {level}");
    let options = StartupOptions {
        seed,
        ..StartupOptions::default()
    };
    // SAFETY: the oracle owns the C globals; no Lua state is in use.
    unsafe { c::free_luathemes(c::lua_theme_group_all_themes) };
    oracle.newgame(&options);
    let mut rust = options.game();
    rust.newgame(Path::new(nethack_rs::REFERENCE_DAT_DIR), false)
        .expect("initialize new game");
    rust.hero.level = LevelAddress { dungeon: 0, level };
    rust.level = Level::default();
    rust.hero.ulevel = 1;
    rust.hero.ualign.type_ = 1;
    rust.in_mklev = true;
    rust.level.rndmongen = true;
    // Distinct turns in every game: C's align_shift() caches the
    // special-level lookup by turn in statics that outlive a game (UB-008).
    rust.moves = 1 + seed as i64 * 100 + i64::from(level);
    oracle.load_game(&rust);
    // SAFETY: the oracle owns the C globals.
    unsafe { (*(&raw mut g::svm)).moves = rust.moves };
    // SAFETY: match makelevel()'s cleared level and object-creation context.
    unsafe {
        c::clear_level_structures();
        (*(&raw mut g::gi)).in_mklev = 1;
    }
    oracle.seed(seed, seed);
    let ((), c_room_draws) = oracle.call(|| unsafe {
        c::rn2(3); // getbones()
        c::rn2(5); // makelevel() path selection
        staticfn::makerooms();
        c::sort_rooms();
    });

    rust.rng.reseed_random(RngStream::Core, true, || seed);
    rust.rng.reseed_random(RngStream::Display, true, || seed);
    rust.rng.start_trace();
    rust.rng.rn2(3);
    rust.rng.rn2(5);
    let mut themes = match rust.make_rooms(Path::new(nethack_rs::REFERENCE_DAT_DIR)) {
        Ok(themes) => themes,
        Err(error) if error.to_string().contains(DEFERRED_THEMES) => return false,
        Err(error) => panic!("{context}: generate themed rooms: {error}"),
    };
    let rust = themes.game_mut();
    rust.level.sort_rooms();
    assert_same_draws(&c_room_draws, &rust.rng.take_trace(), &context);
    assert_same_level(&oracle.game_level(&rust.level), &rust.level, &context);

    let ((), c_stair_draws) = oracle.call(|| unsafe { staticfn::generate_stairs() });
    rust.rng.start_trace();
    rust.level
        .generate_stairs(
            rust.hero.level,
            rust.topology.dungeons[0].num_levels,
            &mut rust.rng,
        )
        .expect("generate stairs");
    assert_same_draws(&c_stair_draws, &rust.rng.take_trace(), &context);
    assert_same_level(&oracle.game_level(&rust.level), &rust.level, &context);
    themed_make_corridors(oracle, rust);
    assert_same_level(&oracle.game_level(&rust.level), &rust.level, &context);

    // make_niches() and makelevel()'s vault step.
    let ((), c_draws) = oracle.call(|| unsafe {
        staticfn::make_niches();
        c_vault_step();
    });
    rust.rng.start_trace();
    rust.make_niches();
    let branchp = rust.topology.is_branchlev(rust.hero.level);
    let mut room_threshold = if branchp.is_some() { 4 } else { 3 };
    rust.make_vault(&mut room_threshold);
    assert_same_draws(&c_draws, &rust.rng.take_trace(), &context);
    assert_same_level(&oracle.game_level(&rust.level), &rust.level, &context);

    // makelevel()'s special room choice and branch, then (without the
    // ordinary room fill of 4.1.4) every special room's fill.
    let ((), c_draws) = oracle.call(|| unsafe {
        c_special_room_step(room_threshold);
        c::place_branch(c::Is_branchlev(&raw mut (*(&raw mut g::u)).uz), 0, 0);
        let svn = &*(&raw const g::svn);
        let svr = &mut *(&raw mut g::svr);
        for room in svr.rooms.iter_mut().take(svn.nroom as usize) {
            c::fill_special_room(room);
        }
    });
    rust.rng.start_trace();
    rust.make_special_room(room_threshold);
    rust.place_branch(branchp, 0, 0);
    for i in 0..rust.level.rooms.len() {
        rust.fill_special_room(nethack_rs::level::RoomRef::Room(i))
            .unwrap_or_else(|error| panic!("{context}: {error}"));
    }
    assert_same_draws(&c_draws, &rust.rng.take_trace(), &context);
    assert_same_level(&oracle.game_level(&rust.level), &rust.level, &context);

    // When the themed Lua state collects the objects scripts no longer
    // reach depends on its allocation history, which differs between the
    // engines; makelevel() collects it fully at its end, so compare the
    // objects' Lua reference counts after that.
    const LUA_GCCOLLECT: i32 = 2;
    // SAFETY: makerooms() left the Dungeons of Doom's themed Lua state.
    unsafe {
        let themes = (*(&raw const g::gl)).luathemes[0].cast::<c::lua_State>();
        c::lua_gc(themes, LUA_GCCOLLECT);
    }
    themes.collect_garbage();
    let rust = themes.game_mut();
    let mut c_objects = Vec::new();
    let mut c_object = unsafe { (*(&raw const g::svl)).level.objlist };
    while !c_object.is_null() {
        // SAFETY: the C floor list is well formed.
        c_objects.extend(c_obj_tree(unsafe { &*c_object }));
        c_object = unsafe { (*c_object).nobj };
    }
    assert_eq!(
        c_objects,
        rust.objs.nobj_trees(rust.level.objlist),
        "{context}: floor objects"
    );
    let (c_timers, c_timer_id) = c_timers();
    assert_eq!(c_timers, rust.timers, "{context}: timers");
    assert_eq!(c_timer_id, rust.timer_id, "{context}: timer id");
    let c_monsters = unsafe { c_nmon_chain((*(&raw const g::svl)).level.monlist) };
    let rust_monsters = rust
        .monsts
        .nmon_chain(rust.level.monlist)
        .into_iter()
        .map(|id| rust.monsts.get(id).clone())
        .collect::<Vec<_>>();
    assert_eq!(c_monsters, rust_monsters, "{context}: monsters");
    assert_eq!(c_lights(), rust.lights, "{context}: lights");
    let c_vault = unsafe { ((*(&raw const g::gv)).vault_x, (*(&raw const g::gv)).vault_y) };
    let c_vault = (c_vault.0 >= 0).then_some(c_vault);
    assert_eq!(
        rust.level.vault_position.map(|p| (p.x, p.y)),
        c_vault,
        "reserved vault position"
    );
    true
}

/// The 4.1.1 verification: every theme at several depths.
#[test]
fn themed_make_rooms_matches_c() {
    let mut oracle = Oracle::new();
    // Deeper levels raise the level difficulty, which unlocks themes with a
    // `mindiff` and changes lighting and door generation.
    let mut deferred = 0;
    for level in [1, 2, 4, 8, 12, 16, 18] {
        for seed in 1..=200 {
            if !assert_themed_make_rooms_matches_c(&mut oracle, seed, level) {
                deferred += 1;
            }
        }
    }
    // Buried treasure and zombies, Cloud room and the water-surrounded
    // vault; a jump means a theme now stops early for some other reason.
    assert!(
        deferred <= 40,
        "{deferred} games stopped at deferred themes"
    );
}

#[test]
fn mkroom_size_matches_c() {
    nethack_oracle_sys::claim_process();
    assert_eq!(
        nethack_rs::roomgen::MKROOM_C_SIZE,
        size_of::<c::mkroom>(),
        "sizeof(struct mkroom)"
    );
}

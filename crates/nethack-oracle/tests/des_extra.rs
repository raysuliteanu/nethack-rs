//! The `des.*` functions no shipped level script calls (`corridor`,
//! `grave`, `mineralize`, `wall_property`), and `nh.abscoord`: a script
//! that uses them all makes the same draws and level in C and Rust.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::path::Path;

use nethack_oracle::things::c_obj_tree;
use nethack_oracle::{Oracle, assert_same_draws, assert_same_level};
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_rs::dungeon::LevelAddress;
use nethack_rs::game::Game;
use nethack_rs::lua::LuaEngine;
use nethack_rs::object::Object;
use nethack_verification::object_trees;
use nethack_verification::oracle_startup::OracleOptions;
use nethack_verification::rng_trace;

/// C `nhl_sandbox_info` (`global.h`).
#[repr(C)]
struct SandboxInfo {
    flags: u32,
    memlimit: u32,
    steps: u32,
    perpcall: u32,
}

const NHL_SB_SAFE: u32 = 0x8000_0000;

unsafe extern "C" {
    fn nhl_init(sbi: *mut SandboxInfo) -> *mut c_void;
    fn nhl_done(state: *mut c_void);
    fn nhl_pcall(state: *mut c_void, nargs: c_int, nresults: c_int, name: *const c_char) -> c_int;
    // C's Lua has the names of oracle patch 0006: `nhrs_` and the Lua name.
    #[link_name = "nhrs_luaL_loadbufferx"]
    fn luaL_loadbufferx(
        state: *mut c_void,
        buffer: *const c_char,
        size: usize,
        name: *const c_char,
        mode: *const c_char,
    ) -> c_int;
    #[link_name = "nhrs_lua_tolstring"]
    fn lua_tolstring(state: *mut c_void, index: c_int, len: *mut usize) -> *const c_char;
}

const SCRIPT: &str = r#"
des.level_init({ style = "solidfill", fg = " " })
des.level_flags("mazelevel")
des.map({ halign = "center", valign = "center", map = [[
-----              -----
|...+              |...|
|...|              +...|
|...|              |...|
-----              -----
]] })
des.region({ region = { 1, 1, 3, 3 }, lit = 1, type = "zoo", filled = 0,
             contents = function()
                local x, y = nh.abscoord(0, 0)
                des.gold({ amount = x * 100 + y, x = 1, y = 1 })
             end })
local ax, ay = nh.abscoord(2, 1)
local t = nh.abscoord({ x = 3, y = 2 })
des.gold({ amount = ax * 100 + ay, x = 2, y = 1 })
des.gold({ amount = t.x * 100 + t.y, x = 3, y = 2 })
des.region({ region = { 20, 1, 22, 3 }, lit = 1, type = "zoo", filled = 0 })
des.corridor({ srcroom = 0, srcdoor = 0, srcwall = "east",
               destroom = 1, destdoor = 0, destwall = "west" })
des.grave({ x = 2, y = 2, text = "Here lies a test" })
des.grave(21, 1, "Another epitaph")
des.grave()
des.wall_property({ x1 = 0, y1 = 0, x2 = 4, y2 = 4, property = "nonpasswall" })
des.wall_property({ region = { 19, 0, 23, 4 } })
des.mineralize({ gem_prob = 50, gold_prob = 60 })
des.mineralize()
"#;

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

fn c_run(source: &str) {
    let mut sbi = SandboxInfo {
        flags: NHL_SB_SAFE,
        memlimit: 1024 * 1024,
        steps: 0,
        perpcall: 1024 * 1024,
    };
    // SAFETY: the oracle has set up a game; these are the calls C's own
    // level loader makes.
    unsafe {
        let state = nhl_init(&mut sbi);
        assert!(!state.is_null(), "nhl_init");
        let status = luaL_loadbufferx(
            state,
            source.as_ptr().cast(),
            source.len(),
            c"des_extra".as_ptr(),
            std::ptr::null(),
        );
        assert_eq!(status, 0, "C load");
        if nhl_pcall(state, 0, 0, c"des_extra".as_ptr()) != 0 {
            let error = CStr::from_ptr(lua_tolstring(state, -1, std::ptr::null_mut()));
            panic!("C Lua error: {}", error.to_string_lossy());
        }
        nhl_done(state);
    }
}

fn rust_run(game: &mut Game, source: &str) {
    let mut engine = LuaEngine::new(game).expect("Rust Lua engine");
    engine
        .load_nethack_library(Path::new(nethack_verification::REFERENCE_DAT_DIR))
        .expect("nhlib.lua");
    engine.execute("des_extra", source).expect("Rust script");
}

#[test]
fn unused_des_functions_match_c() {
    let mut oracle = Oracle::new();
    let mut buried_somewhere = false;
    for seed in 1..=50 {
        let context = format!("des_extra seed {seed}");
        let options = OracleOptions {
            seed,
            ..OracleOptions::default()
        };
        oracle.newgame(&options);
        let mut rust = options.game();
        rust.new_game_prelude(Path::new(nethack_verification::REFERENCE_DAT_DIR), false)
            .expect("new game");
        rust.hero.level = LevelAddress {
            dungeon: 0,
            level: 5,
        };
        rust.hero.experience_level = 1;
        rust.hero.alignment.kind = 1;
        rust.level_generation.making_level = true;
        rust.clock.moves = 1 + seed as i64 * 10;
        rust.clear_level_structures();
        oracle.load_game(&rust);
        // SAFETY: the oracle owns the C globals.
        unsafe {
            c::clear_level_structures();
            (*(&raw mut g::svm)).moves = rust.clock.moves;
            (*(&raw mut g::gi)).in_mklev = 1;
        }
        oracle.seed(seed, seed);
        rust.rng = nethack_data::rng::GameRng::new(seed, seed);

        let ((), c_draws) = oracle.call(|| c_run(SCRIPT));
        rng_trace::start(&mut rust.rng);
        rust_run(&mut rust, SCRIPT);
        assert_same_draws(&c_draws, &rng_trace::take(&mut rust.rng), &context);
        assert_same_level(&oracle.game_level(&rust.level), &rust.level, &context);
        // SAFETY: the C level lists are well formed.
        let (c_floor, c_buried) = unsafe {
            let level = &(*(&raw const g::svl)).level;
            (
                c_object_list(level.objlist),
                c_object_list(level.buriedobjlist),
            )
        };
        assert_eq!(
            c_floor,
            object_trees::trees(&rust.objects, rust.level.floor_objects),
            "{context}: floor"
        );
        assert_eq!(
            c_buried,
            object_trees::trees(&rust.objects, rust.level.buried_objects),
            "{context}: buried"
        );
        // The script did something with each function.
        let cells: Vec<_> = (1..80)
            .flat_map(|x| (0..21).map(move |y| nethack_data::support::coord::Coord { x, y }))
            .map(|c| *rust.level.cell(c).expect("on the map"))
            .collect();
        let count = |t| cells.iter().filter(|c| c.terrain == t).count();
        use nethack_rs::dungeon::level::Terrain;
        assert!(count(Terrain::Grave) >= 2, "{context}: graves");
        assert!(
            count(Terrain::Corridor) + count(Terrain::SecretCorridor) > 0,
            "{context}: corridor"
        );
        assert!(
            cells
                .iter()
                .any(|c| c.terrain.is_wall() && c.door_flags & 0x10 != 0), // C `W_NONPASSWALL`
            "{context}: wall property"
        );
        buried_somewhere |= rust.level.buried_objects.is_some();
    }
    assert!(buried_somewhere, "mineralize() buried nothing in any game");
}

//! The core Lua state matches C: making it (`core_init()`, whose
//! `nhlib.lua` draws from the RNG), calling its `nhcore` callbacks, and
//! `nh.variable()` and `nh.callback()` used from a game script's state,
//! which reach the core state.

use std::ffi::{CStr, CString, c_char, c_int};
use std::path::Path;

use nethack_oracle::{Oracle, assert_same_draws};
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_rs::lua::LuaEngine;
use nethack_rs::lua::core_state::{
    NHCORE_GAME_EXIT, NHCORE_MOVELOOP_TURN, NHCORE_RESTORE_OLD_GAME, NHCORE_START_NEW_GAME,
    NUM_NHCB, NUM_NHCORE_CALLS,
};
use nethack_verification::oracle_startup::OracleOptions;
use nethack_verification::rng_trace;

unsafe extern "C" {
    // C's Lua has the names of oracle patch 0006: `nhrs_` and the Lua name.
    #[link_name = "nhrs_luaL_loadstring"]
    fn luaL_loadstring(state: *mut c::lua_State, source: *const c_char) -> c_int;
    #[link_name = "nhrs_lua_getglobal"]
    fn lua_getglobal(state: *mut c::lua_State, name: *const c_char) -> c_int;
    #[link_name = "nhrs_lua_tolstring"]
    fn lua_tolstring(state: *mut c::lua_State, index: c_int, len: *mut usize) -> *const c_char;
    #[link_name = "nhrs_lua_settop"]
    fn lua_settop(state: *mut c::lua_State, index: c_int);
}

/// What the scripts below leave in the global `result`.
const SCRIPT: &str = r#"
nh.variable("n", 42)
nh.variable("f", 3.75)
nh.variable("s", "text")
nh.variable("b", true)
nh.variable("t", { k = 7 })
nh.variable("gone", 1)
nh.variable("gone", nil)
nh.callback("level_enter", "on_enter")
nh.callback("end_turn", "on_turn")
nh.callback("end_turn", "on_turn2")
nh.callback("end_turn", "on_turn", true)
nh.callback("no_such_event", "x")
result = tostring(nh.variable("n")) .. "|" .. tostring(nh.variable("f")) .. "|"
    .. nh.variable("s") .. "|" .. tostring(nh.variable("b")) .. "|"
    .. tostring(nh.variable("t").k) .. "|" .. tostring(nh.variable("gone")) .. "|"
    .. tostring(nh.variable("never")) .. "|" .. rn2(1000)
"#;

/// Runs SCRIPT in a new C game state, as a level script runs, and returns
/// its result.
fn c_script() -> String {
    let mut sbi = c::nhl_sandbox_info {
        flags: g::NHL_SB_SAFE,
        memlimit: 1024 * 1024,
        steps: 0,
        perpcall: 1024 * 1024,
    };
    let script = CString::new(SCRIPT.replace("rn2(", "nh.rn2(")).expect("no NUL");
    // SAFETY: the oracle owns the C engine; the state is made and closed
    // here.
    unsafe {
        let state = c::nhl_init(&mut sbi);
        assert!(!state.is_null(), "nhl_init");
        assert_eq!(luaL_loadstring(state, script.as_ptr()), 0, "load script");
        assert_eq!(c::nhl_pcall(state, 0, 0, c"test".as_ptr()), 0, "run script");
        lua_getglobal(state, c"result".as_ptr());
        let result = CStr::from_ptr(lua_tolstring(state, -1, std::ptr::null_mut()))
            .to_string_lossy()
            .into_owned();
        lua_settop(state, 0);
        c::nhl_done(state);
        result
    }
}

fn c_nhcb_counts() -> [i32; NUM_NHCB] {
    // SAFETY: nhcb_counts has NUM_NHCB entries.
    unsafe { *(&raw const g::nhcb_counts).cast::<[i32; NUM_NHCB]>() }
}

#[test]
fn core_state_matches_c() {
    let mut oracle = Oracle::new();
    let data_dir = Path::new(nethack_verification::REFERENCE_DAT_DIR);
    for seed in 1..=10 {
        let options = OracleOptions {
            seed,
            ..OracleOptions::default()
        };
        oracle.newgame(&options);
        let mut game = options.game();
        game.new_game_prelude(data_dir, false)
            .expect("Rust newgame");
        game.init_artifacts();
        // SAFETY: the oracle owns the C globals; an earlier game in this
        // process left its core state and counts.
        unsafe {
            c::l_nhcore_done();
            *(&raw mut g::nhcb_counts).cast::<[i32; NUM_NHCB]>() = [0; NUM_NHCB];
        }
        let context = format!("seed {seed}");

        // SAFETY: as above.
        let ((), draws) = oracle.call(|| unsafe { c::l_nhcore_init() });
        rng_trace::start(&mut game.rng);
        game.core_init(data_dir).expect("Rust l_nhcore_init");
        assert_same_draws(
            &draws,
            &rng_trace::take(&mut game.rng),
            &format!("{context}: init"),
        );
        // SAFETY: as above.
        assert!(!unsafe { (*(&raw const g::gl)).luacore }.is_null());
        assert_eq!(
            game.core_script.callbacks_available,
            [true; NUM_NHCORE_CALLS]
        );

        // The callbacks nhcore.lua leaves unset, twice: the first call
        // marks each one unavailable. The others (getpos_tip and the
        // tutorial's) need nh.text() and nh.gamestate(), which come with
        // getpos (Phase 6.5) and the tutorial's play.
        for callidx in [
            NHCORE_START_NEW_GAME,
            NHCORE_RESTORE_OLD_GAME,
            NHCORE_MOVELOOP_TURN,
            NHCORE_GAME_EXIT,
        ] {
            for _ in 0..2 {
                // SAFETY: as above.
                let ((), draws) = oracle.call(|| unsafe { c::l_nhcore_call(callidx as c_int) });
                rng_trace::start(&mut game.rng);
                game.core_call(callidx);
                assert_same_draws(&draws, &rng_trace::take(&mut game.rng), &context);
            }
        }
        assert_eq!(
            game.core_script.callbacks_available,
            [false, false, false, false, true, true, true]
        );

        let (c_result, draws) = oracle.call(c_script);
        rng_trace::start(&mut game.rng);
        let rust_result = {
            let mut engine = LuaEngine::new(&mut game).expect("state");
            engine.load_nethack_library(data_dir).expect("nhlib");
            engine
                .execute("test", &SCRIPT.replace("rn2(", "nh.rn2("))
                .expect("script");
            engine.global_string("result").expect("result")
        };
        assert_same_draws(
            &draws,
            &rng_trace::take(&mut game.rng),
            &format!("{context}: script"),
        );
        assert_eq!(c_result, rust_result, "{context}: nh.variable results");
        assert_eq!(
            c_nhcb_counts(),
            game.core_script.callback_counts,
            "{context}: callback counts"
        );
    }
}

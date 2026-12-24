//! The Lua sandbox's memory limit: a script that grows its state past a
//! megabyte gets Lua's memory error in C and in the port, and one that
//! stays well below it runs in both. (Running out of steps is a C
//! `panic()`, which would end this process; the port's own tests cover
//! it.)

use std::ffi::{CStr, c_char, c_int, c_void};

use nethack_oracle::Oracle;
use nethack_rs::lua::LuaEngine;
use nethack_verification::oracle_startup::OracleOptions;

/// C `nhl_sandbox_info` (`global.h`).
#[repr(C)]
struct SandboxInfo {
    flags: u32,
    memlimit: u32,
    steps: u32,
    perpcall: u32,
}

const NHL_SB_SAFE: u32 = 0x8000_0000;
const LUA_ERRMEM: c_int = 4;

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

/// Runs `source` in a new C state with the limits C gives level scripts:
/// the status of the protected call and its error message, if any.
fn c_run(source: &str) -> (c_int, String) {
    let mut sbi = SandboxInfo {
        flags: NHL_SB_SAFE,
        memlimit: 1024 * 1024,
        steps: 0,
        perpcall: 1024 * 1024,
    };
    // SAFETY: the oracle has set up the C globals; these are the calls C's
    // own script loaders make.
    unsafe {
        let state = nhl_init(&mut sbi);
        assert!(!state.is_null(), "nhl_init");
        let status = luaL_loadbufferx(
            state,
            source.as_ptr().cast(),
            source.len(),
            c"limits".as_ptr(),
            std::ptr::null(),
        );
        assert_eq!(status, 0, "C load");
        let status = nhl_pcall(state, 0, 0, c"limits".as_ptr());
        let message = if status == 0 {
            String::new()
        } else {
            CStr::from_ptr(lua_tolstring(state, -1, std::ptr::null_mut()))
                .to_string_lossy()
                .into_owned()
        };
        nhl_done(state);
        (status, message)
    }
}

#[test]
fn memory_limit_matches_c() {
    let mut oracle = Oracle::new();
    let options = OracleOptions::default();
    // C loads nhlib.lua from the data files newgame() opens.
    oracle.newgame(&options);
    let mut game = options.game();
    let modest = "t = {} for i = 1, 1000 do t[i] = string.rep('x', 10) .. i end";
    let greedy = "t = {} for i = 1, 20000 do t[i] = string.rep('x', 100) .. i end";

    let (status, message) = c_run(modest);
    assert_eq!(status, 0, "C: {message}");
    let mut engine = LuaEngine::new(&mut game).expect("Rust Lua engine");
    engine
        .execute("modest", modest)
        .expect("Rust: modest script");

    let (status, message) = c_run(greedy);
    assert_eq!(status, LUA_ERRMEM, "C: {message}");
    assert!(message.contains("not enough memory"), "C: {message}");
    let error = engine
        .execute("greedy", greedy)
        .expect_err("Rust: over the memory limit");
    assert!(error.to_string().contains("not enough memory"), "{error}");
}

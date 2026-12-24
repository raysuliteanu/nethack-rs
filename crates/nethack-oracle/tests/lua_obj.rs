//! The Lua `obj` API matches C `nhlobj.c`: the same script, run in a Lua
//! state each side makes as for a level script, reports the same objects
//! and leaves the same floor objects, timers and RNG draws, before and
//! after the state is closed and its references are collected.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::path::Path;

use nethack_data::rng::GameRng;
use nethack_oracle::things::{c_nobj_chain, c_timers};
use nethack_oracle::{Oracle, assert_same_draws};
use nethack_oracle_sys::globals as g;
use nethack_rs::dungeon::level::Level;
use nethack_rs::game::Game;
use nethack_rs::lua::LuaEngine;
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
    // C's Lua has the names of oracle patch 0006: `nhrs_` and the Lua name.
    #[link_name = "nhrs_luaL_loadbufferx"]
    fn luaL_loadbufferx(
        state: *mut c_void,
        buffer: *const c_char,
        size: usize,
        name: *const c_char,
        mode: *const c_char,
    ) -> c_int;
    #[link_name = "nhrs_lua_pcallk"]
    fn lua_pcallk(
        state: *mut c_void,
        nargs: c_int,
        nresults: c_int,
        errfunc: c_int,
        ctx: isize,
        k: *const c_void,
    ) -> c_int;
    #[link_name = "nhrs_lua_getglobal"]
    fn lua_getglobal(state: *mut c_void, name: *const c_char) -> c_int;
    #[link_name = "nhrs_lua_tolstring"]
    fn lua_tolstring(state: *mut c_void, index: c_int, len: *mut usize) -> *const c_char;
    #[link_name = "nhrs_lua_settop"]
    fn lua_settop(state: *mut c_void, index: c_int);
    #[link_name = "nhrs_lua_gc"]
    fn lua_gc(state: *mut c_void, what: c_int, ...) -> c_int;
}

const LUA_GCCOLLECT: c_int = 2;

/// Exercises every ported `obj` function and records what each reports
/// in the global `result`. `X` and `Y` are a room square.
const SCRIPT: &str = r#"
local out = {}
local function put(s) out[#out + 1] = tostring(s) end
local function dump(label, t)
   local keys = {}
   for k in pairs(t) do keys[#keys + 1] = k end
   table.sort(keys)
   put(label)
   for _, k in ipairs(keys) do put("  " .. k .. "=" .. tostring(t[k])) end
end

-- Creation by name, by class prefix, by description, by class symbol and
-- at random.
local box = obj.new({ id = "chest" })
dump("chest", box:totable())
dump("chest class", box:class())
local tele = obj.new({ id = "scroll of teleportation" })
dump("teleportation", tele:totable())
local orange = obj.new({ id = "orange" })
dump("orange", orange:totable())
for i = 1, 4 do
   dump("ring " .. i, obj.new({ class = "=" }):totable())
   dump("random " .. i, obj.new({}):totable())
end
dump("class by number", obj.class(1))

-- Containers: two uncursed rocks merge into one stack.
local r1 = obj.new({ id = "rock" })
local r2 = obj.new({ id = "rock" })
r1:totable()
box:addcontent(tele)
box:addcontent(r1)
box:addcontent(r2)
dump("r2 after merge", r2:totable())
dump("box", box:totable())
local item = box:contents()
while not item:isnull() do
   dump("content", item:totable())
   put("container " .. item:container():totable().o_id)
   item = item:next()
end

-- Timers.
local corpse = obj.new({ id = "corpse" })
dump("corpse", corpse:totable())
put(corpse:has_timer("rot-corpse"))
put(corpse:has_timer("revive-mon"))
put(corpse:peek_timer("rot-corpse"))
put(corpse:stop_timer("rot-corpse"))
put(corpse:has_timer("rot-corpse"))
corpse:start_timer("zombify-mon", 1000)
put(corpse:peek_timer("zombify-mon"))
corpse:start_timer("zombify-mon", 30)
put(corpse:peek_timer("zombify-mon"))
local egg = obj.new({ id = "egg" })
put(egg:peek_timer("hatch-egg"))
egg:stop_timer()
put(egg:peek_timer("hatch-egg"))

-- The floor.
put(obj.at(X, Y):isnull())
box:placeobj(X, Y)
corpse:placeobj(X, Y)
egg:placeobj(X, Y)
local here = obj.at(X, Y)
while not here:isnull() do
   put("here " .. here:totable().o_id)
   here = here:next(true)
end
local floor = obj.next()
while not floor:isnull() do
   put("floor " .. floor:totable().o_id)
   floor = floor:next()
end
put(box:container():isnull())

-- Left free for collection: a container with contents, and a corpse with
-- a timer.
local spare = obj.new({ id = "sack" })
spare:addcontent(obj.new({ id = "corpse" }))
obj.new({ id = "corpse" })

result = table.concat(out, "\n")
"#;

/// Starts the same game in C and Rust with the same level 1 rooms, as the
/// makemon tests do.
fn start(oracle: &mut Oracle, options: &OracleOptions, level_seed: u64) -> Game {
    oracle.newgame(options);
    let mut game = options.game();
    game.new_game_prelude(Path::new(nethack_verification::REFERENCE_DAT_DIR), false)
        .expect("Rust newgame");
    game.init_artifacts();
    game.hero.level = nethack_rs::dungeon::LevelAddress {
        dungeon: 0,
        level: 1,
    };
    game.level_generation.making_level = true;
    game.clock.moves = 1;
    let mut rng = GameRng::new(level_seed, level_seed);
    let mut level = Level::default();
    level.make_rooms(&mut rng).expect("rooms");
    level.make_corridors(&mut rng);
    level.objects.clear();
    game.level = level;
    oracle.load_level(&game.level);
    oracle.load_hero(&game.hero);
    // SAFETY: the oracle owns the C globals.
    unsafe {
        (*(&raw mut g::gi)).in_mklev = 1;
        (*(&raw mut g::svm)).moves = 1;
        (*(&raw mut g::gx)).xstart = 0;
        (*(&raw mut g::gy)).ystart = 0;
    }
    oracle.seed(level_seed, level_seed);
    game.rng = GameRng::new(level_seed, level_seed);
    game
}

/// Runs `source` in a new C Lua state; the state stays open.
fn c_run(source: &str) -> (*mut c_void, String) {
    let mut sbi = SandboxInfo {
        flags: NHL_SB_SAFE,
        memlimit: 1024 * 1024,
        steps: 0,
        perpcall: 1024 * 1024,
    };
    // SAFETY: the oracle has set up a game; these are the Lua C API calls
    // C's own script loaders make.
    unsafe {
        let state = nhl_init(&mut sbi);
        assert!(!state.is_null(), "nhl_init");
        let status = luaL_loadbufferx(
            state,
            source.as_ptr().cast(),
            source.len(),
            c"lua_obj".as_ptr(),
            std::ptr::null(),
        );
        assert_eq!(status, 0, "C load");
        let status = lua_pcallk(state, 0, 0, 0, 0, std::ptr::null());
        if status != 0 {
            let error = CStr::from_ptr(lua_tolstring(state, -1, std::ptr::null_mut()));
            panic!("C Lua error: {}", error.to_string_lossy());
        }
        lua_getglobal(state, c"result".as_ptr());
        let mut length = 0;
        let pointer = lua_tolstring(state, -1, &mut length);
        let result = String::from_utf8_lossy(std::slice::from_raw_parts(pointer.cast(), length))
            .into_owned();
        lua_settop(state, 0);
        (state, result)
    }
}

/// Compares the floor objects and timers, C first.
fn assert_same_things(game: &Game, context: &str) {
    // SAFETY: the oracle owns the C globals.
    let c_floor = unsafe { c_nobj_chain((*(&raw const g::svl)).level.objlist) };
    assert_eq!(
        c_floor,
        object_trees::trees(&game.objects, game.level.floor_objects),
        "{context}: floor objects (C left)"
    );
    let (c_timers, c_timer_id) = c_timers();
    assert_eq!(c_timers, game.level_extras.timers, "{context}: timers");
    assert_eq!(
        c_timer_id, game.level_extras.next_timer_id,
        "{context}: timer id"
    );
    // SAFETY: as above.
    let ident = unsafe { (*(&raw const g::svc)).context.ident };
    assert_eq!(ident, game.context.action.next_id, "{context}: ident");
}

#[test]
fn obj_api_matches_c() {
    let mut oracle = Oracle::new();
    for seed in 1..=6 {
        let options = OracleOptions {
            seed,
            ..OracleOptions::default()
        };
        let mut game = start(&mut oracle, &options, seed + 100);
        let room = game.level.rooms[0].clone();
        let source = format!("X = {}\nY = {}\n{SCRIPT}", room.low_x, room.low_y);
        let context = format!("seed {seed}");

        let ((c_state, c_result), c_draws) = oracle.call(|| c_run(&source));

        rng_trace::start(&mut game.rng);
        let mut engine = LuaEngine::new(&mut game).expect("Rust Lua engine");
        engine
            .load_file(&Path::new(nethack_verification::REFERENCE_DAT_DIR).join("nhlib.lua"))
            .expect("load nhlib.lua");
        engine.execute("lua_obj", &source).expect("Rust Lua script");
        let rust_result = engine.global_string("result").expect("result");
        assert_eq!(c_result, rust_result, "{context}: script output (C left)");
        assert_same_draws(&c_draws, &rng_trace::take(engine.rng_mut()), &context);
        // When the collector runs depends on all a state holds, which
        // differs until the whole Lua API is ported; collect fully on both
        // sides so the script's dropped references are gone in each.
        // SAFETY: the state came from nhl_init().
        unsafe { lua_gc(c_state, LUA_GCCOLLECT) };
        engine.collect_garbage();
        assert_same_things(engine.game_mut(), &context);

        // Closing each state collects the script's references.
        // SAFETY: the state came from nhl_init().
        unsafe { nhl_done(c_state) };
        drop(engine);
        assert_same_things(&game, &format!("{context}, after close"));
        // Every object left is on the floor: the free ones were freed.
        let floor = object_trees::trees(&game.objects, game.level.floor_objects).len();
        assert_eq!(game.objects.len(), floor, "{context}: objects left");
    }
}

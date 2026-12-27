// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from nhlua.c and sp_lev.c. The Git history
// records each change and its date.
//
// Copyright (c) 2018 by Pasi Kallinen
// Copyright (c) 1989 by Jean-Christophe Collet
// NetHack may be freely redistributed.  See license for details.

//! Minimal ownership wrapper around the pinned Lua 5.5.1 C API.
//!
//! This currently implements the native callbacks needed while loading
//! `dat/nhlib.lua` and `dat/dungeon.lua`, and the `obj` API (`lua/obj.rs`).
//! It is not yet the complete NetHack Lua API or sandbox.

use std::ffi::CString;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;

use crate::end_of_game::{game_panic, resume_game_panic, take_game_panic};
use crate::game::Game;
use nethack_data::rng::GameRng;

#[derive(Debug, thiserror::Error)]
pub enum LuaError {
    #[error("could not create Lua state")]
    StateCreation,
    #[error("path is not valid UTF-8: {0:?}")]
    InvalidPath(PathBuf),
    #[error("Lua operation failed: {0}")]
    Runtime(String),
    #[error("expected {expected} for {name}, found Lua type {actual}")]
    Type {
        name: String,
        expected: &'static str,
        actual: i32,
    },
}

#[allow(non_camel_case_types, non_snake_case)]
mod ffi {
    use std::ffi::{c_char, c_int, c_void};

    pub(super) enum lua_State {}
    pub(super) type lua_Integer = i64;
    pub(super) type lua_Unsigned = u64;
    pub(super) type lua_KContext = isize;
    pub(super) type lua_CFunction = Option<unsafe extern "C" fn(*mut lua_State) -> c_int>;
    pub(super) type lua_Alloc =
        Option<unsafe extern "C" fn(*mut c_void, *mut c_void, usize, usize) -> *mut c_void>;
    pub(super) type lua_Hook = Option<unsafe extern "C" fn(*mut lua_State, *mut lua_Debug)>;
    pub(super) type lua_KFunction =
        Option<unsafe extern "C" fn(*mut lua_State, c_int, lua_KContext) -> c_int>;

    /// Lua 5.5.1 `struct lua_Debug`; layout checked against the pinned lua.h.
    #[repr(C)]
    pub(super) struct lua_Debug {
        pub(crate) event: c_int,
        pub(crate) name: *const c_char,
        pub(crate) namewhat: *const c_char,
        pub(crate) what: *const c_char,
        pub(crate) source: *const c_char,
        pub(crate) srclen: usize,
        pub(crate) currentline: c_int,
        pub(crate) linedefined: c_int,
        pub(crate) lastlinedefined: c_int,
        pub(crate) nups: u8,
        pub(crate) nparams: u8,
        pub(crate) isvararg: c_char,
        pub(crate) extraargs: u8,
        pub(crate) istailcall: c_char,
        pub(crate) ftransfer: c_int,
        pub(crate) ntransfer: c_int,
        pub(crate) short_src: [c_char; LUA_IDSIZE],
        i_ci: *mut c_void,
    }

    const LUA_IDSIZE: usize = 60;

    unsafe extern "C" {
        pub(super) fn lua_newstate(f: lua_Alloc, ud: *mut c_void, seed: u32) -> *mut lua_State;
        pub(super) fn lua_getallocf(state: *mut lua_State, ud: *mut *mut c_void) -> lua_Alloc;
        pub(super) fn lua_sethook(state: *mut lua_State, f: lua_Hook, mask: c_int, count: c_int);
        pub(super) fn luaL_requiref(
            state: *mut lua_State,
            name: *const c_char,
            open: lua_CFunction,
            global: c_int,
        );
        pub(super) fn luaopen_base(state: *mut lua_State) -> c_int;
        pub(super) fn luaopen_coroutine(state: *mut lua_State) -> c_int;
        pub(super) fn luaopen_table(state: *mut lua_State) -> c_int;
        pub(super) fn luaopen_string(state: *mut lua_State) -> c_int;
        pub(super) fn luaopen_math(state: *mut lua_State) -> c_int;
        pub(super) fn luaopen_utf8(state: *mut lua_State) -> c_int;
        pub(super) fn lua_close(state: *mut lua_State);
        pub(super) fn luaL_loadbufferx(
            state: *mut lua_State,
            buffer: *const c_char,
            size: usize,
            name: *const c_char,
            mode: *const c_char,
        ) -> c_int;
        pub(super) fn lua_pcallk(
            state: *mut lua_State,
            argument_count: c_int,
            result_count: c_int,
            errfunc: c_int,
            ctx: lua_KContext,
            k: lua_KFunction,
        ) -> c_int;
        pub(super) fn luaL_checkinteger(state: *mut lua_State, arg: c_int) -> lua_Integer;
        pub(super) fn luaL_checktype(state: *mut lua_State, arg: c_int, t: c_int);
        pub(super) fn luaL_checklstring(
            state: *mut lua_State,
            arg: c_int,
            length: *mut usize,
        ) -> *const c_char;
        pub(super) fn lua_error(state: *mut lua_State) -> c_int;
        pub(super) fn lua_getstack(
            state: *mut lua_State,
            level: c_int,
            ar: *mut lua_Debug,
        ) -> c_int;
        pub(super) fn lua_getinfo(
            state: *mut lua_State,
            what: *const c_char,
            ar: *mut lua_Debug,
        ) -> c_int;

        pub(super) fn lua_gettop(state: *mut lua_State) -> c_int;
        pub(super) fn lua_settop(state: *mut lua_State, index: c_int);
        pub(super) fn lua_setmetatable(state: *mut lua_State, index: c_int) -> c_int;
        pub(super) fn lua_rotate(state: *mut lua_State, index: c_int, n: c_int);
        pub(super) fn lua_type(state: *mut lua_State, index: c_int) -> c_int;
        pub(super) fn lua_tolstring(
            state: *mut lua_State,
            index: c_int,
            length: *mut usize,
        ) -> *const c_char;
        pub(super) fn lua_tointegerx(
            state: *mut lua_State,
            index: c_int,
            is_number: *mut c_int,
        ) -> lua_Integer;
        pub(super) fn lua_rawlen(state: *mut lua_State, index: c_int) -> lua_Unsigned;
        pub(super) fn lua_touserdata(state: *mut lua_State, index: c_int) -> *mut c_void;

        pub(super) fn lua_createtable(state: *mut lua_State, array: c_int, records: c_int);
        pub(super) fn lua_getglobal(state: *mut lua_State, name: *const c_char) -> c_int;
        pub(super) fn lua_setglobal(state: *mut lua_State, name: *const c_char);
        pub(super) fn lua_getfield(
            state: *mut lua_State,
            index: c_int,
            key: *const c_char,
        ) -> c_int;
        pub(super) fn lua_setfield(state: *mut lua_State, index: c_int, key: *const c_char);
        pub(super) fn lua_rawgeti(state: *mut lua_State, index: c_int, n: lua_Integer) -> c_int;

        pub(super) fn lua_pushinteger(state: *mut lua_State, value: lua_Integer);
        pub(super) fn lua_pushstring(state: *mut lua_State, value: *const c_char) -> *const c_char;
        pub(super) fn lua_pushlstring(
            state: *mut lua_State,
            value: *const c_char,
            length: usize,
        ) -> *const c_char;
        pub(super) fn lua_pushnil(state: *mut lua_State);
        pub(super) fn lua_pushlightuserdata(state: *mut lua_State, value: *mut c_void);
        pub(super) fn lua_pushcclosure(
            state: *mut lua_State,
            function: lua_CFunction,
            upvalues: c_int,
        );
        pub(super) fn lua_newuserdatauv(
            state: *mut lua_State,
            size: usize,
            uvalues: c_int,
        ) -> *mut c_void;
        pub(super) fn luaL_newmetatable(state: *mut lua_State, name: *const c_char) -> c_int;
        pub(super) fn luaL_setmetatable(state: *mut lua_State, name: *const c_char);
        pub(super) fn luaL_checkudata(
            state: *mut lua_State,
            arg: c_int,
            name: *const c_char,
        ) -> *mut c_void;
        pub(super) fn luaL_setfuncs(
            state: *mut lua_State,
            functions: *const luaL_Reg,
            upvalues: c_int,
        );
        pub(super) fn luaL_checkoption(
            state: *mut lua_State,
            arg: c_int,
            default: *const c_char,
            list: *const *const c_char,
        ) -> c_int;
        pub(super) fn lua_pushboolean(state: *mut lua_State, value: c_int);
        pub(super) fn lua_toboolean(state: *mut lua_State, index: c_int) -> c_int;
        pub(super) fn lua_pushvalue(state: *mut lua_State, index: c_int);
        pub(super) fn lua_rawset(state: *mut lua_State, index: c_int);
        pub(super) fn lua_gc(state: *mut lua_State, what: c_int, ...) -> c_int;
        pub(super) fn luaL_loadstring(state: *mut lua_State, source: *const c_char) -> c_int;
    }

    /// Lua 5.5.1 `luaL_Reg`.
    #[repr(C)]
    pub(super) struct luaL_Reg {
        pub(crate) name: *const c_char,
        pub(crate) func: lua_CFunction,
    }
}

pub mod core_state;
pub mod des;
pub(crate) mod obj;
pub(crate) mod quest;
pub(crate) mod selection;

const LUA_OK: i32 = 0;
const LUA_MULTRET: i32 = -1;
const LUA_TNIL: i32 = 0;
const LUA_TBOOLEAN: i32 = 1;
const LUA_TNUMBER: i32 = 3;
const LUA_TTABLE: i32 = 5;
const LUA_TSTRING: i32 = 4;
const LUA_TFUNCTION: i32 = 6;
const LUA_REGISTRYINDEX: i32 = -(i32::MAX / 2 + 1000);
const LUA_UPVALUE_1: i32 = LUA_REGISTRYINDEX - 1;

struct LuaState {
    pointer: *mut ffi::lua_State,
    /// The sandbox's limits and counters, which the allocator and the step
    /// hook reach through the state's allocator data; held here only so
    /// that they outlive the state, which `drop` closes first.
    _sandbox: Box<Sandbox>,
    /// The game the callbacks act on; see [`GameCell`].
    game: Box<GameCell>,
}

/// C `NHL_SB_STEPSIZE`: the step hook runs every this many instructions.
const NHL_SB_STEPSIZE: u32 = 1000;

/// A Lua state's limits and counters; the original C type is
/// `nhl_user_data`. Every game state C makes for level generation uses
/// `{NHL_SB_SAFE, 1 MiB, 0, 1 MiB}`: a megabyte of memory and about a
/// million instructions for each protected call.
struct Sandbox {
    /// C `L`, null while the state is being made.
    state: *mut ffi::lua_State,
    /// The most memory in use before an allocation fails.
    /// C: memlimit
    memory_limit: u32,
    /// C `steps`: the instructions left, counted down by the hook.
    steps: u32,
    /// The instructions each protected call may run.
    /// C: perpcall
    steps_per_call: u32,
    /// How often the hook ran in this call.
    /// C: statctr
    hook_count: u32,
    /// The steps ran out: C longjmps to `protected_call()` and panics there.
    exceeded: bool,
}

/// The memory a state has in use, in bytes; `None` while the collector is
/// stopped internally, when Lua will not say.
///
/// Upstream bug UB-021 (docs/upstream-bugs.md): not bug-compatible. C
/// turns Lua's -1 into a sum over any limit, so an allocation then fails,
/// but whether a finalizer then needs one depends on when Lua collected,
/// which depends on C's Lua heap byte for byte.
/// C: nhlua.c:nhl_getmeminuse()
unsafe fn memory_in_use(state: *mut ffi::lua_State) -> Option<u32> {
    const LUA_GCCOUNT: i32 = 3;
    const LUA_GCCOUNTB: i32 = 4;
    unsafe {
        let kbytes = ffi::lua_gc(state, LUA_GCCOUNT);
        let bytes = ffi::lua_gc(state, LUA_GCCOUNTB);
        (kbytes >= 0 && bytes >= 0).then(|| (kbytes * 1024 + bytes) as u32)
    }
}

unsafe extern "C" {
    fn realloc(ptr: *mut std::ffi::c_void, size: usize) -> *mut std::ffi::c_void;
    fn free(ptr: *mut std::ffi::c_void);
}

/// The allocator of a sandboxed state: it refuses to grow a state that
/// already has more than its limit in use, which Lua reports as "not
/// enough memory".
/// C: nhlua.c:nhl_alloc()
unsafe extern "C" fn sandbox_alloc(
    ud: *mut std::ffi::c_void,
    ptr: *mut std::ffi::c_void,
    _osize: usize,
    nsize: usize,
) -> *mut std::ffi::c_void {
    unsafe {
        if nsize == 0 {
            if !ptr.is_null() {
                free(ptr);
            }
            return std::ptr::null_mut();
        }
        let sandbox = ud.cast::<Sandbox>();
        if !sandbox.is_null()
            && !(*sandbox).state.is_null()
            && (*sandbox).memory_limit != 0
            && memory_in_use((*sandbox).state)
                .is_some_and(|in_use| in_use > (*sandbox).memory_limit)
        {
            return std::ptr::null_mut();
        }
        realloc(ptr, nsize)
    }
}

/// Counts down the steps of a protected call. C longjmps out when they run
/// out and panics; the port raises a Lua error instead, again at every
/// later hook so that no script `pcall` can carry on, and `protected_call`
/// panics once the call returns.
/// C: nhlua.c:nhl_hookfn()
unsafe extern "C" fn step_hook(state: *mut ffi::lua_State, _ar: *mut ffi::lua_Debug) {
    unsafe {
        let mut ud = std::ptr::null_mut();
        ffi::lua_getallocf(state, &mut ud);
        let sandbox = ud.cast::<Sandbox>();
        if (*sandbox).exceeded || (*sandbox).steps <= NHL_SB_STEPSIZE {
            (*sandbox).exceeded = true;
            ffi::lua_pushstring(state, c"Lua time exceeded".as_ptr());
            ffi::lua_error(state);
            return;
        }
        (*sandbox).steps -= NHL_SB_STEPSIZE;
        (*sandbox).hook_count += 1;
    }
}

/// `lua_pcall` with a fresh step budget, as for every protected call C
/// makes. C also adds a traceback handler, which only changes the error
/// message's text.
/// C: nhlua.c:nhl_pcall()
unsafe fn protected_call(
    state: *mut ffi::lua_State,
    argument_count: i32,
    result_count: i32,
) -> i32 {
    unsafe {
        let mut ud = std::ptr::null_mut();
        ffi::lua_getallocf(state, &mut ud);
        let sandbox = ud.cast::<Sandbox>();
        if !sandbox.is_null() && (*sandbox).steps_per_call != 0 {
            (*sandbox).steps = (*sandbox).steps_per_call;
            (*sandbox).hook_count = 0;
        }
        let status = ffi::lua_pcallk(state, argument_count, result_count, 0, 0, None);
        // C's panic() never returned into Lua: with Lua's frames gone, the
        // game panic that guard() held goes on.
        if let Some(payload) = HELD_GAME_PANIC.take() {
            resume_game_panic(payload);
        }
        // C panics, as the game state may be corrupt.
        if !sandbox.is_null() && (*sandbox).exceeded {
            game_panic("Lua time exceeded");
        }
        status
    }
}

impl LuaState {
    /// A state with C's limits for game scripts.
    /// C: nhlua.c:nhlL_newstate()
    fn new() -> Result<Self, LuaError> {
        const MIB: u32 = 1024 * 1024;
        let mut sandbox = Box::new(Sandbox {
            state: std::ptr::null_mut(),
            memory_limit: MIB,
            steps: 0,
            steps_per_call: MIB,
            hook_count: 0,
            exceeded: false,
        });
        let ud: *mut Sandbox = &mut *sandbox;
        // C seeds the hashing of strings with 0, which makes the order of
        // `pairs()` the same in every run.
        let pointer = unsafe { ffi::lua_newstate(Some(sandbox_alloc), ud.cast(), 0) };
        if pointer.is_null() {
            return Err(LuaError::StateCreation);
        }
        sandbox.state = pointer;
        const LUA_MASKCOUNT: i32 = 1 << 3;
        unsafe {
            ffi::lua_sethook(
                pointer,
                Some(step_hook),
                LUA_MASKCOUNT,
                NHL_SB_STEPSIZE as i32,
            )
        };
        let mut state = Self {
            pointer,
            _sandbox: sandbox,
            game: Box::new(GameCell::new(std::ptr::null_mut())),
        };
        state.open_safe_libs();
        Ok(state)
    }

    /// Opens the libraries of C `NHL_SB_SAFE`, the flags `init_dungeons()`
    /// and the other gameplay states use. Only the base library's
    /// `NHL_SB_BASE_BASE` group survives, and io, os, debug and package are
    /// never opened.
    /// C: nhlua.c:nhlL_openlibs()
    fn open_safe_libs(&mut self) {
        const DROPPED_BASE: [&std::ffi::CStr; 14] = [
            // NHL_SB_BASE_ERROR
            c"assert",
            c"error",
            c"print",
            c"warn",
            // NHL_SB_BASE_META
            c"getmetatable",
            c"rawequal",
            c"rawget",
            c"rawlen",
            c"rawset",
            c"setmetatable",
            // NHL_SB_BASE_GC
            c"collectgarbage",
            // NHL_SB_BASE_UNSAFE
            c"dofile",
            c"loadfile",
            c"load",
        ];
        type Opener = unsafe extern "C" fn(*mut ffi::lua_State) -> i32;
        let libraries: [(&std::ffi::CStr, Opener); 5] = [
            (c"coroutine", ffi::luaopen_coroutine),
            (c"table", ffi::luaopen_table),
            (c"string", ffi::luaopen_string),
            (c"math", ffi::luaopen_math),
            (c"utf8", ffi::luaopen_utf8),
        ];
        unsafe {
            ffi::luaL_requiref(self.pointer, c"_G".as_ptr(), Some(ffi::luaopen_base), 1);
            for name in DROPPED_BASE {
                ffi::lua_pushnil(self.pointer);
                ffi::lua_setfield(self.pointer, -2, name.as_ptr());
            }
            for (name, open) in libraries {
                ffi::luaL_requiref(self.pointer, name.as_ptr(), Some(open), 1);
            }
        }
        self.reset();
    }

    /// C: nhlua.c:nhl_loadlua()
    fn load_file(&mut self, path: &Path) -> Result<(), LuaError> {
        let invalid = || LuaError::InvalidPath(path.to_owned());
        let directory = path.parent().ok_or_else(invalid)?;
        let name = path.file_name().and_then(|name| name.to_str());
        let source = crate::program::data_library::read(directory, name.ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        self.execute_bytes(&format!("@{}", path.display()), &source)
    }

    /// Loads and runs data file `name` of `directory` as C does, which names
    /// the chunk "(name)"; why not, as C's impossible() says it, if it
    /// cannot.
    /// C: nhlua.c:nhl_loadlua()
    fn load_data_file(&mut self, directory: &Path, name: &str) -> Result<(), String> {
        let chunk_name = format!("({name})");
        let Ok(source) = crate::program::data_library::read(directory, name) else {
            return Err(format!("nhl_loadlua: Error opening {chunk_name}"));
        };
        let chunk_name_c = c_string(&chunk_name).map_err(|error| error.to_string())?;
        self.reset();
        let status = unsafe {
            ffi::luaL_loadbufferx(
                self.pointer,
                source.as_ptr().cast(),
                source.len(),
                chunk_name_c.as_ptr(),
                std::ptr::null(),
            )
        };
        if status != LUA_OK {
            let message = self.error_message();
            return Err(format!(
                "luaL_loadbuffer: Error loading {chunk_name}: {message}"
            ));
        }
        let status = unsafe { protected_call(self.pointer, 0, LUA_MULTRET) };
        if status != LUA_OK {
            // C's text also has the number of the Lua state in the process
            // ("Lua error: %d:%s %s"), which the port does not count.
            let message = self.error_message();
            return Err(format!("Lua error: {name} {message}"));
        }
        self.reset();
        Ok(())
    }

    /// The error message at the top of the stack, which is then emptied.
    fn error_message(&mut self) -> String {
        let message = unsafe {
            let mut length = 0;
            let text = ffi::lua_tolstring(self.pointer, -1, &mut length);
            if text.is_null() {
                String::new()
            } else {
                let bytes = std::slice::from_raw_parts(text.cast::<u8>(), length);
                String::from_utf8_lossy(bytes).into_owned()
            }
        };
        self.reset();
        message
    }

    fn call_global(&mut self, name: &str) -> Result<(), LuaError> {
        let name_c = c_string(name)?;
        self.reset();
        unsafe { ffi::lua_getglobal(self.pointer, name_c.as_ptr()) };
        let status = unsafe { protected_call(self.pointer, 0, 0) };
        if status != LUA_OK {
            return Err(self.runtime_error(format!("calling Lua global {name}")));
        }
        self.reset();
        Ok(())
    }

    fn execute(&mut self, name: &str, source: &str) -> Result<(), LuaError> {
        self.execute_bytes(name, source.as_bytes())
    }

    fn execute_bytes(&mut self, name: &str, source: &[u8]) -> Result<(), LuaError> {
        let name_c = c_string(name)?;
        self.reset();
        let status = unsafe {
            ffi::luaL_loadbufferx(
                self.pointer,
                source.as_ptr().cast(),
                source.len(),
                name_c.as_ptr(),
                std::ptr::null(),
            )
        };
        if status != LUA_OK {
            return Err(self.runtime_error(format!("loading chunk {name}")));
        }
        self.call()
    }

    fn call(&mut self) -> Result<(), LuaError> {
        let status = unsafe { protected_call(self.pointer, 0, LUA_MULTRET) };
        if status != LUA_OK {
            return Err(self.runtime_error("calling Lua chunk".to_owned()));
        }
        self.reset();
        Ok(())
    }

    fn runtime_error(&mut self, operation: String) -> LuaError {
        let message = unsafe {
            let mut length = 0;
            let text = ffi::lua_tolstring(self.pointer, -1, &mut length);
            if text.is_null() {
                format!("{operation}: unknown Lua error")
            } else {
                let bytes = std::slice::from_raw_parts(text.cast::<u8>(), length);
                format!("{operation}: {}", String::from_utf8_lossy(bytes))
            }
        };
        self.reset();
        LuaError::Runtime(message)
    }

    fn reset(&mut self) {
        unsafe { ffi::lua_settop(self.pointer, 0) };
    }

    fn global_table_length(&mut self, name: &str) -> Result<usize, LuaError> {
        let name_c = c_string(name)?;
        unsafe { ffi::lua_getglobal(self.pointer, name_c.as_ptr()) };
        self.expect_table(name)?;
        let length = unsafe { ffi::lua_rawlen(self.pointer, -1) as usize };
        self.reset();
        Ok(length)
    }

    #[cfg(test)]
    fn table_string_entry(&mut self, table: &str, index: i64) -> Result<String, LuaError> {
        let table_c = c_string(table)?;
        unsafe {
            ffi::lua_getglobal(self.pointer, table_c.as_ptr());
            ffi::lua_rawgeti(self.pointer, -1, index);
            let mut length = 0;
            let pointer = ffi::lua_tolstring(self.pointer, -1, &mut length);
            if pointer.is_null() {
                let actual = ffi::lua_type(self.pointer, -1);
                self.reset();
                return Err(LuaError::Type {
                    name: format!("{table}[{index}]"),
                    expected: "string",
                    actual,
                });
            }
            let bytes = std::slice::from_raw_parts(pointer.cast::<u8>(), length);
            let text = String::from_utf8_lossy(bytes).into_owned();
            self.reset();
            Ok(text)
        }
    }

    #[cfg(test)]
    fn global_integer(&mut self, name: &str) -> Result<i64, LuaError> {
        let name_c = c_string(name)?;
        unsafe { ffi::lua_getglobal(self.pointer, name_c.as_ptr()) };
        let value = unsafe { ffi::lua_tointegerx(self.pointer, -1, std::ptr::null_mut()) };
        self.reset();
        Ok(value)
    }

    fn global_string(&mut self, name: &str) -> Result<String, LuaError> {
        let name_c = c_string(name)?;
        unsafe { ffi::lua_getglobal(self.pointer, name_c.as_ptr()) };
        let mut length = 0;
        let pointer = unsafe { ffi::lua_tolstring(self.pointer, -1, &mut length) };
        if pointer.is_null() {
            let actual = unsafe { ffi::lua_type(self.pointer, -1) };
            self.reset();
            return Err(LuaError::Type {
                name: name.to_owned(),
                expected: "string",
                actual,
            });
        }
        // Lua strings may hold NUL bytes.
        let bytes = unsafe { std::slice::from_raw_parts(pointer.cast::<u8>(), length) };
        let text = String::from_utf8_lossy(bytes).into_owned();
        self.reset();
        Ok(text)
    }

    fn table_string_field(
        &mut self,
        table: &str,
        index: i64,
        field: &str,
    ) -> Result<String, LuaError> {
        self.push_table_field(table, index, field)?;
        let text = unsafe {
            let mut length = 0;
            let pointer = ffi::lua_tolstring(self.pointer, -1, &mut length);
            if pointer.is_null() {
                let actual = ffi::lua_type(self.pointer, -1);
                self.reset();
                return Err(LuaError::Type {
                    name: format!("{table}[{index}].{field}"),
                    expected: "string",
                    actual,
                });
            }
            let bytes = std::slice::from_raw_parts(pointer.cast::<u8>(), length);
            String::from_utf8_lossy(bytes).into_owned()
        };
        self.reset();
        Ok(text)
    }

    fn table_integer_field(
        &mut self,
        table: &str,
        index: i64,
        field: &str,
    ) -> Result<i64, LuaError> {
        self.push_table_field(table, index, field)?;
        let mut is_number = 0;
        let value = unsafe { ffi::lua_tointegerx(self.pointer, -1, &mut is_number) };
        if is_number == 0 {
            let actual = unsafe { ffi::lua_type(self.pointer, -1) };
            self.reset();
            return Err(LuaError::Type {
                name: format!("{table}[{index}].{field}"),
                expected: "integer",
                actual,
            });
        }
        self.reset();
        Ok(value)
    }

    fn push_table_field(&mut self, table: &str, index: i64, field: &str) -> Result<(), LuaError> {
        let table_c = c_string(table)?;
        let field_c = c_string(field)?;
        unsafe { ffi::lua_getglobal(self.pointer, table_c.as_ptr()) };
        self.expect_table(table)?;
        unsafe { ffi::lua_rawgeti(self.pointer, -1, index) };
        unsafe { ffi::lua_getfield(self.pointer, -1, field_c.as_ptr()) };
        Ok(())
    }

    fn table_length_at(&mut self, table: &str, index: i64, field: &str) -> Result<usize, LuaError> {
        self.push_table_field(table, index, field)?;
        if unsafe { ffi::lua_type(self.pointer, -1) } == LUA_TNIL {
            self.reset();
            return Ok(0);
        }
        self.expect_table(&format!("{table}[{index}].{field}"))?;
        let length = unsafe { ffi::lua_rawlen(self.pointer, -1) as usize };
        self.reset();
        Ok(length)
    }

    fn optional_string_at(
        &mut self,
        table: &str,
        index: i64,
        field: &str,
    ) -> Result<Option<String>, LuaError> {
        self.push_table_field(table, index, field)?;
        self.read_optional_string(&format!("{table}[{index}].{field}"))
    }

    fn optional_integer_at(
        &mut self,
        table: &str,
        index: i64,
        field: &str,
    ) -> Result<Option<i64>, LuaError> {
        self.push_table_field(table, index, field)?;
        self.read_optional_integer(&format!("{table}[{index}].{field}"))
    }

    fn string_list_at(
        &mut self,
        table: &str,
        index: i64,
        field: &str,
    ) -> Result<Vec<String>, LuaError> {
        self.push_table_field(table, index, field)?;
        self.read_string_list(&format!("{table}[{index}].{field}"))
    }

    fn nested_table_at(
        &mut self,
        table: &str,
        array_field: &str,
        parent_index: i64,
        entry_index: i64,
    ) -> Result<(), LuaError> {
        self.push_table_field(table, parent_index, array_field)?;
        self.expect_table(&format!("{table}[{parent_index}].{array_field}"))?;
        unsafe { ffi::lua_rawgeti(self.pointer, -1, entry_index) };
        self.expect_table(&format!(
            "{table}[{parent_index}].{array_field}[{entry_index}]"
        ))
    }

    fn nested_optional_string_at(
        &mut self,
        table: &str,
        array_field: &str,
        parent_index: i64,
        entry_index: i64,
        field: &str,
    ) -> Result<Option<String>, LuaError> {
        self.nested_table_at(table, array_field, parent_index, entry_index)?;
        let field_c = c_string(field)?;
        unsafe { ffi::lua_getfield(self.pointer, -1, field_c.as_ptr()) };
        self.read_optional_string(&format!(
            "{table}[{parent_index}].{array_field}[{entry_index}].{field}"
        ))
    }

    fn nested_string_at(
        &mut self,
        table: &str,
        array_field: &str,
        parent_index: i64,
        entry_index: i64,
        field: &str,
    ) -> Result<String, LuaError> {
        self.nested_optional_string_at(table, array_field, parent_index, entry_index, field)?
            .ok_or_else(|| LuaError::Type {
                name: format!("{table}[{parent_index}].{array_field}[{entry_index}].{field}"),
                expected: "string",
                actual: LUA_TNIL,
            })
    }

    fn nested_optional_integer_at(
        &mut self,
        table: &str,
        array_field: &str,
        parent_index: i64,
        entry_index: i64,
        field: &str,
    ) -> Result<Option<i64>, LuaError> {
        self.nested_table_at(table, array_field, parent_index, entry_index)?;
        let field_c = c_string(field)?;
        unsafe { ffi::lua_getfield(self.pointer, -1, field_c.as_ptr()) };
        self.read_optional_integer(&format!(
            "{table}[{parent_index}].{array_field}[{entry_index}].{field}"
        ))
    }

    fn nested_integer_at(
        &mut self,
        table: &str,
        array_field: &str,
        parent_index: i64,
        entry_index: i64,
        field: &str,
    ) -> Result<i64, LuaError> {
        self.nested_optional_integer_at(table, array_field, parent_index, entry_index, field)?
            .ok_or_else(|| LuaError::Type {
                name: format!("{table}[{parent_index}].{array_field}[{entry_index}].{field}"),
                expected: "integer",
                actual: LUA_TNIL,
            })
    }

    fn nested_string_list_at(
        &mut self,
        table: &str,
        array_field: &str,
        parent_index: i64,
        entry_index: i64,
        field: &str,
    ) -> Result<Vec<String>, LuaError> {
        self.nested_table_at(table, array_field, parent_index, entry_index)?;
        let field_c = c_string(field)?;
        unsafe { ffi::lua_getfield(self.pointer, -1, field_c.as_ptr()) };
        self.read_string_list(&format!(
            "{table}[{parent_index}].{array_field}[{entry_index}].{field}"
        ))
    }

    fn read_optional_string(&mut self, name: &str) -> Result<Option<String>, LuaError> {
        let actual = unsafe { ffi::lua_type(self.pointer, -1) };
        if actual == LUA_TNIL {
            self.reset();
            return Ok(None);
        }
        if actual != LUA_TSTRING {
            self.reset();
            return Err(LuaError::Type {
                name: name.to_owned(),
                expected: "string or nil",
                actual,
            });
        }
        let text = unsafe {
            let mut length = 0;
            let pointer = ffi::lua_tolstring(self.pointer, -1, &mut length);
            let bytes = std::slice::from_raw_parts(pointer.cast::<u8>(), length);
            String::from_utf8_lossy(bytes).into_owned()
        };
        self.reset();
        Ok(Some(text))
    }

    fn read_optional_integer(&mut self, name: &str) -> Result<Option<i64>, LuaError> {
        let actual = unsafe { ffi::lua_type(self.pointer, -1) };
        if actual == LUA_TNIL {
            self.reset();
            return Ok(None);
        }
        let mut is_number = 0;
        let value = unsafe { ffi::lua_tointegerx(self.pointer, -1, &mut is_number) };
        if is_number == 0 {
            self.reset();
            return Err(LuaError::Type {
                name: name.to_owned(),
                expected: "integer or nil",
                actual,
            });
        }
        self.reset();
        Ok(Some(value))
    }

    fn read_string_list(&mut self, name: &str) -> Result<Vec<String>, LuaError> {
        let actual = unsafe { ffi::lua_type(self.pointer, -1) };
        if actual == LUA_TNIL {
            self.reset();
            return Ok(Vec::new());
        }
        if actual == LUA_TSTRING {
            let mut length = 0;
            let pointer = unsafe { ffi::lua_tolstring(self.pointer, -1, &mut length) };
            let bytes = unsafe { std::slice::from_raw_parts(pointer.cast::<u8>(), length) };
            let value = String::from_utf8_lossy(bytes).into_owned();
            self.reset();
            return Ok(vec![value]);
        }
        if actual != LUA_TTABLE {
            self.reset();
            return Err(LuaError::Type {
                name: name.to_owned(),
                expected: "string, table, or nil",
                actual,
            });
        }

        let count = unsafe { ffi::lua_rawlen(self.pointer, -1) as usize };
        let mut values = Vec::with_capacity(count);
        for index in 1..=count {
            unsafe { ffi::lua_rawgeti(self.pointer, -1, index as i64) };
            let item_type = unsafe { ffi::lua_type(self.pointer, -1) };
            if item_type != LUA_TSTRING {
                self.reset();
                return Err(LuaError::Type {
                    name: format!("{name}[{index}]"),
                    expected: "string",
                    actual: item_type,
                });
            }
            let mut length = 0;
            let pointer = unsafe { ffi::lua_tolstring(self.pointer, -1, &mut length) };
            let bytes = unsafe { std::slice::from_raw_parts(pointer.cast::<u8>(), length) };
            values.push(String::from_utf8_lossy(bytes).into_owned());
            unsafe { ffi::lua_settop(self.pointer, -2) };
        }
        self.reset();
        Ok(values)
    }

    fn expect_table(&mut self, name: &str) -> Result<(), LuaError> {
        let actual = unsafe { ffi::lua_type(self.pointer, -1) };
        if actual != LUA_TTABLE {
            self.reset();
            return Err(LuaError::Type {
                name: name.to_owned(),
                expected: "table",
                actual,
            });
        }
        Ok(())
    }

    fn register_nethack_functions(&mut self, game: *mut GameCell) -> Result<(), LuaError> {
        let nh = c_string("nh")?;
        let rn2 = c_string("rn2")?;
        let random = c_string("random")?;
        let level_difficulty = c_string("level_difficulty")?;
        let debug_themerm = c_string("debug_themerm")?;
        let start_timer_at = c_string("start_timer_at")?;
        unsafe {
            ffi::lua_createtable(self.pointer, 0, 5);
            let callbacks: [(*const std::ffi::c_char, ffi::lua_CFunction); 14] = [
                (c"variable".as_ptr(), Some(core_state::variable_callback)),
                (c"callback".as_ptr(), Some(core_state::callback_callback)),
                (c"gamestate".as_ptr(), Some(core_state::game_state_callback)),
                (c"pline".as_ptr(), Some(print_message_callback)),
                (c"is_genocided".as_ptr(), Some(is_genocided_callback)),
                (rn2.as_ptr(), Some(rn2_callback)),
                (random.as_ptr(), Some(random_callback)),
                (level_difficulty.as_ptr(), Some(level_difficulty_callback)),
                (debug_themerm.as_ptr(), Some(debug_themed_room_callback)),
                (start_timer_at.as_ptr(), Some(start_timer_at_callback)),
                (c"eckey".as_ptr(), Some(extended_command_key_callback)),
                (c"abscoord".as_ptr(), Some(absolute_coord_callback)),
                (c"parse_config".as_ptr(), Some(parse_config_callback)),
                (c"text".as_ptr(), Some(text_callback)),
            ];
            for (name, callback) in callbacks {
                ffi::lua_pushlightuserdata(self.pointer, game.cast());
                ffi::lua_pushcclosure(self.pointer, callback, 1);
                ffi::lua_setfield(self.pointer, -2, name);
            }
            ffi::lua_setglobal(self.pointer, nh.as_ptr());
        }
        Ok(())
    }

    /// The `nhc` table of constants. The game's data files are in a DLB
    /// archive, as in the build the oracle uses.
    /// C: nhlua.c:init_nhc_data()
    fn initialize_constants_table(&mut self) {
        use nethack_data::tables::ids::{FIRST_OBJECT, LOW_PM, NUM_OBJECTS, NUMMONS};
        let consts: [(&std::ffi::CStr, i64); 8] = [
            (c"COLNO", crate::dungeon::level::COLNO as i64),
            (c"ROWNO", crate::dungeon::level::ROWNO as i64),
            (c"NUMMONS", i64::from(NUMMONS)),
            (c"LOW_PM", i64::from(LOW_PM.0)),
            (c"HIGH_PM", i64::from(NUMMONS) - 1),
            (c"FIRST_OBJECT", i64::from(FIRST_OBJECT.0)),
            (c"LAST_OBJECT", NUM_OBJECTS as i64 - 1),
            (c"DLB", 1),
        ];
        unsafe {
            ffi::lua_createtable(self.pointer, 0, consts.len() as std::ffi::c_int);
            for (name, value) in consts {
                ffi::lua_pushinteger(self.pointer, value);
                ffi::lua_setfield(self.pointer, -2, name.as_ptr());
            }
            ffi::lua_setglobal(self.pointer, c"nhc".as_ptr());
        }
    }

    /// C: nhlua.c:init_u_data()
    fn initialize_hero_table(&mut self, game: *mut GameCell) -> Result<(), LuaError> {
        unsafe {
            ffi::lua_createtable(self.pointer, 0, 0);
            ffi::lua_createtable(self.pointer, 0, 1);
            ffi::lua_pushlightuserdata(self.pointer, game.cast());
            ffi::lua_pushcclosure(self.pointer, Some(hero_index_callback), 1);
            ffi::lua_setfield(self.pointer, -2, c"__index".as_ptr());
            ffi::lua_setmetatable(self.pointer, -2);
            ffi::lua_setglobal(self.pointer, c"u".as_ptr());
        }
        Ok(())
    }
}

impl Drop for LuaState {
    fn drop(&mut self) {
        unsafe { ffi::lua_close(self.pointer) };
    }
}

/// A dungeon's themed-room Lua state kept between levels, as C keeps
/// `gl.luathemes[]`; it acts on no game until resumed.
pub(crate) struct LuaThemes(LuaState);

/// A Lua state whose native callbacks act on a borrowed [`Game`], like the
/// temporary states C creates for `dungeon.lua` and level scripts.
///
/// Callbacks reach the game through a raw pointer stored as an upvalue, so
/// the rule is: no Rust reference into the game may be live across a call
/// into Lua. Every method that runs Lua takes `&mut self`, which ends any
/// borrow handed out by [`LuaEngine::game_mut`] first, and the engine holds
/// the game's exclusive borrow for its whole life.
pub struct LuaEngine<'g> {
    state: LuaState,
    game: NonNull<Game>,
    _game: PhantomData<&'g mut Game>,
}

impl<'g> LuaEngine<'g> {
    /// Runs the script `name` by itself.
    /// C: nhlua.c:load_lua()
    pub(crate) fn run_script(game: &mut Game, data_dir: &Path, name: &str) -> Result<(), LuaError> {
        let mut engine = LuaEngine::new(game)?;
        engine.load_nethack_library(data_dir)?;
        engine.load_file(&data_dir.join(name))
    }

    /// C: nhlua.c:nhl_init()
    pub fn new(game: &'g mut Game) -> Result<Self, LuaError> {
        let game = NonNull::from(game);
        let mut state = LuaState::new()?;
        state.game.set(game.as_ptr());
        let cell: *mut GameCell = &mut *state.game;
        state.register_nethack_functions(cell)?;
        state.initialize_constants_table();
        state.initialize_hero_table(cell)?;
        // SAFETY: the state is new and its cell outlives it.
        unsafe {
            des::register_des(state.pointer, cell);
            selection::register(state.pointer, cell);
            obj::register_obj(state.pointer, cell);
        }
        Ok(Self {
            state,
            game,
            _game: PhantomData,
        })
    }

    /// An engine for a state kept from an earlier level (C
    /// `gl.luathemes`), acting on `game` from now on.
    pub(crate) fn resume(state: LuaThemes, game: &'g mut Game) -> Self {
        let game = NonNull::from(game);
        state.0.game.set(game.as_ptr());
        Self {
            state: state.0,
            game,
            _game: PhantomData,
        }
    }

    /// Gives up the game, keeping the state for a later level.
    pub(crate) fn into_themes(self) -> LuaThemes {
        self.state.game.set(std::ptr::null_mut());
        LuaThemes(self.state)
    }

    pub fn game_mut(&mut self) -> &mut Game {
        // SAFETY: `game` comes from the `&'g mut Game` this engine holds, and
        // the returned borrow holds `&mut self`, so no callback runs while it
        // is live.
        unsafe { self.game.as_mut() }
    }

    pub fn rng_mut(&mut self) -> &mut GameRng {
        &mut self.game_mut().rng
    }

    pub fn load_file(&mut self, path: &Path) -> Result<(), LuaError> {
        self.state.load_file(path)
    }

    /// Loads and runs data file `name` of `data_dir`: whether it did, after
    /// a report of why not.
    /// C: nhlua.c:nhl_loadlua()
    pub(crate) fn load_data_file(&mut self, data_dir: &Path, name: &str) -> bool {
        match self.state.load_data_file(data_dir, name) {
            Ok(()) => true,
            Err(problem) => {
                self.game_mut().impossible(&problem);
                false
            }
        }
    }

    pub fn load_nethack_library(&mut self, data_dir: &Path) -> Result<(), LuaError> {
        self.load_file(&data_dir.join("nhlib.lua"))
    }

    pub(crate) fn load_baseline_data(&mut self, data_dir: &Path) -> Result<(), LuaError> {
        self.load_nethack_library(data_dir)?;
        self.load_file(&data_dir.join("dungeon.lua"))
    }

    pub(crate) fn call_global(&mut self, name: &str) -> Result<(), LuaError> {
        self.state.call_global(name)
    }

    pub fn execute(&mut self, name: &str, source: &str) -> Result<(), LuaError> {
        self.state.execute(name, source)
    }

    pub(crate) fn global_table_length(&mut self, name: &str) -> Result<usize, LuaError> {
        self.state.global_table_length(name)
    }

    #[cfg(test)]
    fn table_string_entry(&mut self, table: &str, index: i64) -> Result<String, LuaError> {
        self.state.table_string_entry(table, index)
    }

    #[cfg(test)]
    fn global_integer(&mut self, name: &str) -> Result<i64, LuaError> {
        self.state.global_integer(name)
    }

    pub fn global_string(&mut self, name: &str) -> Result<String, LuaError> {
        self.state.global_string(name)
    }

    /// Runs a full garbage collection, which drops the script's object
    /// references that are no longer reachable, as C `mklev.c` does after
    /// themed rooms.
    pub fn collect_garbage(&mut self) {
        const LUA_GCCOLLECT: i32 = 2;
        unsafe { ffi::lua_gc(self.state.pointer, LUA_GCCOLLECT) };
    }

    pub(crate) fn table_length_at(
        &mut self,
        table: &str,
        index: i64,
        field: &str,
    ) -> Result<usize, LuaError> {
        self.state.table_length_at(table, index, field)
    }

    pub(crate) fn optional_string_at(
        &mut self,
        table: &str,
        index: i64,
        field: &str,
    ) -> Result<Option<String>, LuaError> {
        self.state.optional_string_at(table, index, field)
    }

    pub(crate) fn optional_integer_at(
        &mut self,
        table: &str,
        index: i64,
        field: &str,
    ) -> Result<Option<i64>, LuaError> {
        self.state.optional_integer_at(table, index, field)
    }

    pub(crate) fn string_list_at(
        &mut self,
        table: &str,
        index: i64,
        field: &str,
    ) -> Result<Vec<String>, LuaError> {
        self.state.string_list_at(table, index, field)
    }

    pub(crate) fn nested_string_at(
        &mut self,
        table: &str,
        array_field: &str,
        parent_index: i64,
        entry_index: i64,
        field: &str,
    ) -> Result<String, LuaError> {
        self.state
            .nested_string_at(table, array_field, parent_index, entry_index, field)
    }

    pub(crate) fn nested_optional_string_at(
        &mut self,
        table: &str,
        array_field: &str,
        parent_index: i64,
        entry_index: i64,
        field: &str,
    ) -> Result<Option<String>, LuaError> {
        self.state
            .nested_optional_string_at(table, array_field, parent_index, entry_index, field)
    }

    pub(crate) fn nested_integer_at(
        &mut self,
        table: &str,
        array_field: &str,
        parent_index: i64,
        entry_index: i64,
        field: &str,
    ) -> Result<i64, LuaError> {
        self.state
            .nested_integer_at(table, array_field, parent_index, entry_index, field)
    }

    pub(crate) fn nested_optional_integer_at(
        &mut self,
        table: &str,
        array_field: &str,
        parent_index: i64,
        entry_index: i64,
        field: &str,
    ) -> Result<Option<i64>, LuaError> {
        self.state
            .nested_optional_integer_at(table, array_field, parent_index, entry_index, field)
    }

    pub(crate) fn nested_string_list_at(
        &mut self,
        table: &str,
        array_field: &str,
        parent_index: i64,
        entry_index: i64,
        field: &str,
    ) -> Result<Vec<String>, LuaError> {
        self.state
            .nested_string_list_at(table, array_field, parent_index, entry_index, field)
    }

    pub(crate) fn table_string_field(
        &mut self,
        table: &str,
        index: i64,
        field: &str,
    ) -> Result<String, LuaError> {
        self.state.table_string_field(table, index, field)
    }

    pub(crate) fn table_integer_field(
        &mut self,
        table: &str,
        index: i64,
        field: &str,
    ) -> Result<i64, LuaError> {
        self.state.table_integer_field(table, index, field)
    }
}

// Native callbacks and Lua errors
//
// Lua reports errors by longjmp, which skips Rust destructors in every frame
// it unwinds. Callbacks therefore follow two rules:
//
// 1. Lua API calls that can raise (`luaL_check*`, allocating pushes) happen
//    only while the callback holds nothing but `Copy` values, as in C.
// 2. Errors whose text Rust builds are raised only through [`raise_error`],
//    which drops its `String` before calling `lua_error`.
//
// A Rust panic cannot unwind out of an `extern "C"` function; it aborts the
// process, which is the intended outcome for an engine invariant violation.

/// C: nhlua.c:nhl_rn2()
unsafe extern "C" fn rn2_callback(state: *mut ffi::lua_State) -> i32 {
    guard(state, || unsafe {
        if ffi::lua_gettop(state) != 1 {
            return raise_error(state, "Wrong args");
        }
        // C casts to int and draws whatever the bound (UB-004).
        let bound = ffi::luaL_checkinteger(state, 1) as i32;
        let game = game_from_upvalue(state);
        ffi::lua_pushinteger(state, i64::from((*game).rng.below(bound)));
        1
    })
}

/// C: nhlua.c:nhl_random()
unsafe extern "C" fn random_callback(state: *mut ffi::lua_State) -> i32 {
    guard(state, || unsafe {
        let argument_count = ffi::lua_gettop(state);
        if argument_count != 1 && argument_count != 2 {
            return raise_error(state, "Wrong args");
        }
        // C's `+` leaves its operand order unspecified; check left to right.
        let lower = if argument_count == 2 {
            ffi::luaL_checkinteger(state, 1)
        } else {
            0
        };
        // C casts to int and draws whatever the bound (UB-004).
        let bound = ffi::luaL_checkinteger(state, argument_count) as i32;
        let game = game_from_upvalue(state);
        let value = lower.wrapping_add(i64::from((*game).rng.below(bound)));
        ffi::lua_pushinteger(state, value);
        1
    })
}

/// The fields of the `u` table, read from the game. C reads some of them
/// through a narrower type than they have, which this does too.
/// C: nhlua.c:nhl_meta_u_index()
/// C: nhlua.c:nhl_push_anything()
unsafe extern "C" fn hero_index_callback(state: *mut ffi::lua_State) -> i32 {
    guard(state, || {
        unsafe {
            let key =
                std::ffi::CStr::from_ptr(ffi::luaL_checklstring(state, 2, std::ptr::null_mut()))
                    .to_bytes();
            let game = &mut *game_from_upvalue(state);
            let hero = &game.hero;
            let level = hero.level;
            // C's ANY_SCHAR reads the first byte.
            let signed = |value: i64| i64::from(value as i8);
            let value = match key {
                b"ux" => i64::from(hero.position.x),
                b"uy" => i64::from(hero.position.y),
                b"dx" => signed(hero.dx.into()),
                b"dy" => signed(hero.dy.into()),
                b"dz" => signed(hero.dz.into()),
                b"tx" => i64::from(hero.travel_goal.x),
                b"ty" => i64::from(hero.travel_goal.y),
                b"ulevel" => i64::from(hero.experience_level),
                b"ulevelmax" => i64::from(hero.max_experience_level),
                b"uhunger" => i64::from(hero.nutrition),
                b"nv_range" => i64::from(hero.night_vision_range),
                b"xray_range" => i64::from(hero.xray_range),
                b"umonster" => i64::from(hero.original_species.0),
                b"umonnum" => i64::from(hero.current_species.0),
                b"mh" => i64::from(hero.polymorph_hit_points),
                b"mhmax" => i64::from(hero.polymorph_max_hit_points),
                b"mtimedone" => i64::from(hero.polymorph_turns_left),
                b"dlevel" => i64::from(level.level),
                b"dnum" => i64::from(level.dungeon),
                b"uluck" => i64::from(hero.luck),
                b"uhp" => i64::from(hero.hit_points),
                b"uhpmax" => i64::from(hero.max_hit_points),
                b"uen" => i64::from(hero.energy),
                b"uenmax" => i64::from(hero.max_energy),
                b"moves" => game.clock.moves,
                b"uhave_amulet" => i64::from(hero.special_items.amulet),
                b"depth" => i64::from(game.topology.depth(level)),
                b"inventory" => {
                    let inventory = game.hero_extras.inventory;
                    obj::push_lua_object(state, game, inventory);
                    return 1;
                }
                b"role" => {
                    let name =
                        std::ffi::CString::new(game.hero_extras.role.name.male.unwrap_or_default())
                            .expect("role names are table constants without NUL");
                    ffi::lua_pushstring(state, name.as_ptr());
                    return 1;
                }
                b"invocation_level" => {
                    let num_levels = game.topology.dungeons[level.dungeon as usize].level_count;
                    let invocation = game.topology.in_hell(level) && level.level == num_levels - 1;
                    ffi::lua_pushboolean(state, invocation.into());
                    return 1;
                }
                _ => return raise_error(state, "Unknown u table index"),
            };
            ffi::lua_pushinteger(state, value);
        }
        1
    })
}

/// Whether the monster type named is genocided.
/// C: nhlua.c:nhl_is_genocided()
unsafe extern "C" fn is_genocided_callback(state: *mut ffi::lua_State) -> i32 {
    guard(state, || {
        unsafe {
            if ffi::lua_gettop(state) != 1 {
                return raise_error(state, "Wrong args");
            }
            let name =
                std::ffi::CStr::from_ptr(ffi::luaL_checklstring(state, 1, std::ptr::null_mut()))
                    .to_string_lossy()
                    .into_owned();
            let mut gender = 0;
            let i = crate::monster::monster_type::name_to_monster(&name, Some(&mut gender));
            let game = &*game_from_upvalue(state);
            let genocided = i != nethack_data::tables::ids::NON_PM
                && game.catalog.monster_vitals[i.index()]
                    .flags
                    .intersects(nethack_data::tables::ids::G_GENOD);
            ffi::lua_pushboolean(state, genocided.into());
        }
        1
    })
}

/// A coordinate relative to the room or map being made, as an absolute
/// one: `nh.abscoord(x, y)` returns two values, `nh.abscoord({x=, y=})` a
/// table.
/// C: sp_lev.c:nhl_abs_coord()
unsafe extern "C" fn absolute_coord_callback(state: *mut ffi::lua_State) -> i32 {
    guard(state, || unsafe {
        let argument_count = ffi::lua_gettop(state);
        let game = &*game_from_upvalue(state);
        const LUA_TTABLE: i32 = 5;
        if argument_count == 2 {
            let x = ffi::lua_tointegerx(state, 1, std::ptr::null_mut()) as i16;
            let y = ffi::lua_tointegerx(state, 2, std::ptr::null_mut()) as i16;
            let (x, y) = game.level_generation.to_absolute_coord(&game.level, x, y);
            ffi::lua_pushinteger(state, i64::from(x));
            ffi::lua_pushinteger(state, i64::from(y));
            2
        } else if argument_count == 1 && ffi::lua_type(state, 1) == LUA_TTABLE {
            // C get_table_int(): required.
            let required = |name: &std::ffi::CStr| {
                ffi::lua_getfield(state, 1, name.as_ptr());
                let v = ffi::luaL_checkinteger(state, -1) as i16;
                ffi::lua_settop(state, -2);
                v
            };
            let (x, y) = (required(c"x"), required(c"y"));
            let (x, y) = game.level_generation.to_absolute_coord(&game.level, x, y);
            ffi::lua_createtable(state, 0, 2);
            for (name, value) in [(c"x", x), (c"y", y)] {
                ffi::lua_pushinteger(state, i64::from(value));
                ffi::lua_setfield(state, -2, name.as_ptr());
            }
            1
        } else {
            raise_error(state, "nhl_abs_coord: Wrong args")
        }
    })
}

/// The key that runs the command named, as shown to the player.
/// C: nhlua.c:nhl_get_cmd_key()
unsafe extern "C" fn extended_command_key_callback(state: *mut ffi::lua_State) -> i32 {
    guard(state, || {
        unsafe {
            if ffi::lua_gettop(state) != 1 {
                return 0;
            }
            let name =
                std::ffi::CStr::from_ptr(ffi::luaL_checklstring(state, 1, std::ptr::null_mut()))
                    .to_string_lossy()
                    .into_owned();
            let game = &*game_from_upvalue(state);
            let key = CString::new(game.options.command_by_name(&name)).expect(
                "a command name from the list, or a key shown by visible_control(), has no NUL",
            );
            ffi::lua_pushstring(state, key.as_ptr());
        }
        1
    })
}

/// Shows a message; with a true second argument, waits until the player has
/// seen it.
/// C: nhlua.c:nhl_pline()
unsafe extern "C" fn print_message_callback(state: *mut ffi::lua_State) -> i32 {
    guard(state, || {
        unsafe {
            let count = ffi::lua_gettop(state);
            if count == 1 || count == 2 {
                let text = ffi::luaL_checklstring(state, 1, std::ptr::null_mut());
                let text = std::ffi::CStr::from_ptr(text)
                    .to_string_lossy()
                    .into_owned();
                let waits = count == 2 && ffi::lua_toboolean(state, 2) != 0;
                let game = &mut *game_from_upvalue(state);
                game.print_message(&text);
                if waits {
                    let messages = game.interface.windows.message;
                    game.window.display_window(messages, true); // --more--
                }
            }
        }
        0
    })
}

/// Shows its string arguments in a menu window, wrapped at 76 columns.
/// C: nhlua.c:nhl_text()
unsafe extern "C" fn text_callback(state: *mut ffi::lua_State) -> i32 {
    guard(state, || {
        unsafe {
            if ffi::lua_gettop(state) > 0 {
                let game = &mut *game_from_upvalue(state);
                let text_window = game
                    .window
                    .create_window(crate::interface::window::WindowKind::Menu);
                game.window.start_menu(
                    text_window,
                    crate::interface::window_helpers::MENU_BEHAVE_STANDARD,
                );
                while ffi::lua_gettop(state) > 0 {
                    let s = std::ffi::CStr::from_ptr(ffi::luaL_checklstring(
                        state,
                        1,
                        std::ptr::null_mut(),
                    ))
                    .to_bytes()
                    .to_vec();
                    for line in text_lines(&s) {
                        game.add_menu_text(text_window, &String::from_utf8_lossy(&line));
                    }
                    ffi::lua_settop(state, -2);
                }
                game.window.end_menu(text_window, None);
                game.select_menu(text_window, crate::interface::window_helpers::PICK_NONE);
                game.destroy_window(text_window);
            }
        }
        0
    })
}

/// The lines `nhl_text()` cuts `s` into: at a newline within 76
/// characters, else at the last space before the 77th.
/// UB-118: text that ends without a space or newline loses its last word,
/// with an empty line for each of its letters; bug-compatible with C.
fn text_lines(s: &[u8]) -> Vec<Vec<u8>> {
    let mut buf = s.to_vec();
    let mut lines = Vec::new();
    if buf.is_empty() {
        // C's `last` points before the string; one empty line results.
        lines.push(Vec::new());
        return lines;
    }
    let last = buf.len() - 1;
    let mut start = 0;
    loop {
        let newline = buf[start..=last].iter().position(|&c| c == b'\n');
        let mut ptr = match newline {
            Some(n) if n <= 76 => start + n,
            _ => (start + 76).min(last),
        };
        while ptr > start && !(buf[ptr] == b' ' || buf[ptr] == b'\n') {
            ptr -= 1;
        }
        buf[ptr] = 0;
        lines.push(buf[start..ptr].to_vec());
        start = ptr + 1;
        if start > last || buf[start] == 0 {
            break;
        }
    }
    lines
}

/// Applies configuration text, such as `OPTIONS=` lines.
/// C: nhlua.c:nhl_parse_config()
unsafe extern "C" fn parse_config_callback(state: *mut ffi::lua_State) -> i32 {
    guard(state, || {
        unsafe {
            if ffi::lua_gettop(state) != 1 {
                return raise_error(state, "Wrong args");
            }
            let text =
                std::ffi::CStr::from_ptr(ffi::luaL_checklstring(state, 1, std::ptr::null_mut()))
                    .to_string_lossy()
                    .into_owned();
            let game = &mut *game_from_upvalue(state);
            game.parse_config(&text);
        }
        0
    })
}

/// C: nhlua.c:nhl_timer_start_at()
unsafe extern "C" fn start_timer_at_callback(state: *mut ffi::lua_State) -> i32 {
    guard(state, || {
        unsafe {
            if ffi::lua_gettop(state) != 4 {
                return raise_error(state, "nhl_timer_start_at: Wrong args");
            }
            let x = ffi::luaL_checkinteger(state, 1) as i16;
            let y = ffi::luaL_checkinteger(state, 2) as i16;
            let timer_name = ffi::luaL_checklstring(state, 3, std::ptr::null_mut());
            if std::ffi::CStr::from_ptr(timer_name).to_bytes() != b"melt-ice" {
                return raise_error(state, "Unknown timer type");
            }
            let when = ffi::luaL_checkinteger(state, 4);
            let game = game_from_upvalue(state);
            let position = (*game)
                .level_generation
                .absolute_coord(&(*game).level, x, y);
            if crate::dungeon::level::is_on_map(position.x, position.y) {
                let arg = crate::timer::TimerArg::Location(position);
                (*game).stop_timer(crate::timer::MELT_ICE_AWAY, arg);
                (*game).start_timer(
                    when,
                    crate::timer::TIMER_LEVEL,
                    crate::timer::MELT_ICE_AWAY,
                    arg,
                );
            }
        }
        0
    })
}

/// C: nhlua.c:nhl_level_difficulty()
unsafe extern "C" fn level_difficulty_callback(state: *mut ffi::lua_State) -> i32 {
    guard(state, || {
        unsafe {
            if ffi::lua_gettop(state) != 0 {
                return raise_error(state, "level_difficulty should not have any args");
            }
            let game = game_from_upvalue(state);
            let difficulty = (*game).hero.level_difficulty(&(*game).topology);
            ffi::lua_pushinteger(state, i64::from(difficulty));
        }
        1
    })
}

/// C: nhlua.c:nhl_get_debug_themerm_name()
unsafe extern "C" fn debug_themed_room_callback(state: *mut ffi::lua_State) -> i32 {
    guard(state, || {
        unsafe {
            if ffi::lua_gettop(state) != 1 {
                return raise_error(state, "debug_themerm should have 1 boolean arg");
            }
            let is_fill = ffi::lua_toboolean(state, 1) != 0;
            ffi::lua_settop(state, -2);
            let game = game_from_upvalue(state);
            let value = (*game).options.wizard_mode.then(|| {
                std::env::var(if is_fill { "THEMERMFILL" } else { "THEMERM" }).unwrap_or_default()
            });
            match value.filter(|value| !value.is_empty()) {
                Some(value) => {
                    ffi::lua_pushlstring(state, value.as_ptr().cast(), value.len());
                }
                None => ffi::lua_pushnil(state),
            }
        }
        1
    })
}

/// Raises `"<message> (line <n> <short_src>)"` for the Lua
/// code that called the current native function. Never returns.
///
/// Takes the message by value so that an owned one is dropped here, before
/// the longjmp, and not left in the caller's frame. The text is pushed while
/// still owned: should that push run out of Lua's memory, it leaks.
/// C: nhlua.c:nhl_error()
unsafe fn raise_error(state: *mut ffi::lua_State, message: impl AsRef<str>) -> i32 {
    // SAFETY: lua_Debug is plain data; zeroed is a valid initial value.
    let mut ar: ffi::lua_Debug = unsafe { std::mem::zeroed() };
    unsafe {
        if ffi::lua_getstack(state, 1, &mut ar) != 0 {
            ffi::lua_getinfo(state, c"lS".as_ptr(), &mut ar);
        }
    }
    let source = unsafe { std::ffi::CStr::from_ptr(ar.short_src.as_ptr()) };
    let text = format!(
        "{} (line {} {})",
        message.as_ref(),
        ar.currentline,
        source.to_string_lossy()
    );
    drop(message);
    unsafe { ffi::lua_pushlstring(state, text.as_ptr().cast(), text.len()) };
    drop(text);
    unsafe { ffi::lua_error(state) }
}

thread_local! {
    /// A [`game_panic()`] caught by [`guard()`], held while a Lua error
    /// takes it out of Lua's C frames for [`protected_call()`] to resume.
    static HELD_GAME_PANIC: std::cell::RefCell<Option<Box<dyn std::any::Any + Send>>> =
        const { std::cell::RefCell::new(None) };
}

/// Runs a native Lua function's body, turning a Rust panic into a Lua
/// error: a panic must not unwind into Lua's C frames, and this lets a
/// script fail with the panic's message (such as code not ported yet).
///
/// C's own panic() ends the game wherever it is called, so a
/// [`game_panic()`] is held instead and resumed by [`protected_call()`]
/// once Lua has returned; until then no native function runs, so a script
/// `pcall` that catches the error changes nothing in the game.
fn guard(state: *mut ffi::lua_State, body: impl FnOnce() -> i32) -> i32 {
    if HELD_GAME_PANIC.with_borrow(Option::is_some) {
        return unsafe { raise_error(state, "the game has ended") };
    }
    // With no panic in flight, a mark left here is a caught one's. One in
    // flight can get here too (dropping the engine closes its Lua state,
    // which runs `__gc` functions), and its mark stays.
    let unwinding = std::thread::panicking();
    if !unwinding {
        take_game_panic();
    }
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
        Ok(results) => results,
        Err(payload) if !unwinding && take_game_panic() => {
            HELD_GAME_PANIC.set(Some(payload));
            unsafe { raise_error(state, "the game has ended") }
        }
        Err(payload) => {
            let message = payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied())
                .unwrap_or("panic in a native Lua function")
                .to_owned();
            // Nothing owned may stay in this frame when Lua longjmps out.
            drop(payload);
            unsafe { raise_error(state, message) }
        }
    }
}

unsafe fn game_from_upvalue(state: *mut ffi::lua_State) -> *mut Game {
    unsafe { upvalue_game(state) }
}

/// Where a Lua state's callbacks find the game: a cell the state owns, so
/// that a state kept between levels (C `gl.luathemes`) can be handed the
/// game again by whoever borrows it next.
type GameCell = std::cell::Cell<*mut Game>;

/// The game of the callback running in `state`, whose first upvalue is
/// its state's [`GameCell`].
unsafe fn upvalue_game(state: *mut ffi::lua_State) -> *mut Game {
    unsafe { (*ffi::lua_touserdata(state, LUA_UPVALUE_1).cast::<GameCell>()).get() }
}

fn c_string(text: &str) -> Result<CString, LuaError> {
    CString::new(text).map_err(|_| LuaError::Runtime("string contains NUL".to_owned()))
}

// These tests call into Lua (C), which Miri cannot run.
#[cfg(all(test, not(miri)))]
mod tests {
    use super::*;

    /// `lua_getinfo()` writes the whole of Lua 5.5.1's `lua_Debug` (as
    /// measured with its lua.h), and pseudo-indices lie below its registry.
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn ffi_layout_matches_lua_5_5_1() {
        assert_eq!(std::mem::size_of::<ffi::lua_Debug>(), 144);
        assert_eq!(std::mem::offset_of!(ffi::lua_Debug, extraargs), 63);
        assert_eq!(std::mem::offset_of!(ffi::lua_Debug, ftransfer), 68);
        assert_eq!(std::mem::offset_of!(ffi::lua_Debug, short_src), 76);
        assert_eq!(LUA_REGISTRYINDEX, -1_073_742_823);
    }

    /// A protected call may run about a million instructions; C panics
    /// beyond that.
    #[test]
    #[should_panic(expected = "Lua time exceeded")]
    fn endless_script_exceeds_its_steps() {
        let mut game = Game::new(1, 1);
        let mut engine = LuaEngine::new(&mut game).expect("create Lua engine");
        let _ = engine.execute("endless", "while true do end");
    }

    /// A script's own pcall cannot catch running out of steps, as C
    /// longjmps past it.
    #[test]
    #[should_panic(expected = "Lua time exceeded")]
    fn script_pcall_cannot_absorb_exceeded_steps() {
        let mut game = Game::new(1, 1);
        let mut engine = LuaEngine::new(&mut game).expect("create Lua engine");
        let _ = engine.execute(
            "absorb",
            "pcall(function() while true do end end) for i = 1, 10 do end",
        );
    }

    /// Each protected call starts with the full budget, so scripts that
    /// each stay below it run one after another.
    #[test]
    fn every_protected_call_gets_its_own_steps() {
        let mut game = Game::new(1, 1);
        let mut engine = LuaEngine::new(&mut game).expect("create Lua engine");
        // About 300,000 instructions each.
        for _ in 0..5 {
            engine
                .execute("busy", "local n = 0 for i = 1, 100000 do n = n + i end")
                .expect("within the step limit");
        }
    }

    /// A state may grow to about a megabyte; then allocations fail and
    /// the script gets Lua's memory error.
    #[test]
    fn memory_limit_fails_allocations() {
        let mut game = Game::new(1, 1);
        let mut engine = LuaEngine::new(&mut game).expect("create Lua engine");
        engine
            .execute("modest", "t = {} for i = 1, 1000 do t[i] = i end")
            .expect("well within the memory limit");
        let error = engine
            .execute(
                "greedy",
                "t = {} for i = 1, 20000 do t[i] = string.rep('x', 100) .. i end",
            )
            .expect_err("over the memory limit");
        assert!(error.to_string().contains("not enough memory"), "{error}");
    }

    #[test]
    fn baseline_data_loads_and_alignment_matches_c_rng() {
        let mut game = Game::new(1, 1);
        let mut engine = LuaEngine::new(&mut game).expect("create Lua engine");
        engine
            .load_baseline_data(Path::new(crate::REFERENCE_DAT_DIR))
            .expect("load baseline Lua data");

        assert_eq!(
            engine.global_table_length("align").expect("align length"),
            3
        );
        let expected = ["neutral", "chaos", "law"];
        for (index, expected) in expected.into_iter().enumerate() {
            assert_eq!(
                engine
                    .table_string_entry("align", (index + 1) as i64)
                    .expect("alignment entry"),
                expected
            );
        }

        assert_eq!(
            engine
                .global_table_length("dungeon")
                .expect("dungeon length"),
            9
        );
        assert_eq!(
            engine
                .table_string_field("dungeon", 1, "name")
                .expect("first dungeon name"),
            "The Dungeons of Doom"
        );
        assert_eq!(
            engine
                .table_integer_field("dungeon", 1, "base")
                .expect("first dungeon base"),
            25
        );
        assert_eq!(
            engine
                .table_integer_field("dungeon", 1, "range")
                .expect("first dungeon range"),
            5
        );
        assert_eq!(
            engine
                .table_string_field("dungeon", 9, "name")
                .expect("last dungeon name"),
            "The Tutorial"
        );
    }

    #[test]
    fn sandbox_exposes_only_the_nhl_sb_safe_libraries() {
        let mut game = Game::new(1, 1);
        let mut engine = LuaEngine::new(&mut game).expect("create Lua engine");
        engine
            .execute(
                "sandbox-test",
                "present = 0
                 for _, v in ipairs({ pairs, pcall, tostring, xpcall, coroutine,
                                      table, string, math, utf8 }) do
                     if v ~= nil then present = present + 1 end
                 end
                 absent = 0
                 for _, name in ipairs({ 'assert', 'error', 'print', 'warn',
                                         'getmetatable', 'setmetatable', 'rawget',
                                         'collectgarbage', 'dofile', 'loadfile',
                                         'load', 'require', 'io', 'os', 'debug',
                                         'package' }) do
                     if _G[name] == nil then absent = absent + 1 end
                 end",
            )
            .expect("inspect sandbox globals");
        assert_eq!(engine.global_integer("present").expect("present"), 9);
        assert_eq!(engine.global_integer("absent").expect("absent"), 16);
    }

    #[test]
    fn math_random_draws_from_the_game_rng_after_nhlib_loads() {
        // Lua's own math.random is xoshiro seeded from time and addresses;
        // determinism depends on nhlib.lua replacing it with nh.rn2.
        let mut game = Game::new(1, 1);
        let mut expected_game = Game::new(1, 1);
        let mut engine = LuaEngine::new(&mut game).expect("create Lua engine");
        let mut expected = LuaEngine::new(&mut expected_game).expect("create Lua engine");
        for engine in [&mut engine, &mut expected] {
            engine
                .load_baseline_data(Path::new(crate::REFERENCE_DAT_DIR))
                .expect("load baseline Lua data");
        }
        engine
            .execute("math-random", "value = math.random(1000)")
            .expect("call math.random");
        assert_eq!(
            engine.global_integer("value").expect("math.random result"),
            1 + i64::from(expected.rng_mut().below(1000))
        );
    }

    #[test]
    fn callback_errors_match_c_text_and_leave_the_state_working() {
        let mut game = Game::new(1, 1);
        let mut engine = LuaEngine::new(&mut game).expect("create Lua engine");

        // C nhl_error(): "<msg> (line <n> <short_src>)" for the Lua caller.
        let error = engine
            .execute("rng-test", "x = 1\nnh.rn2()")
            .expect_err("rn2 without arguments fails");
        assert_eq!(
            error.to_string(),
            "Lua operation failed: calling Lua chunk: Wrong args (line 2 [string \"rng-test\"])"
        );

        // C luaL_checkinteger(): the standard luaL_argerror text.
        let error = engine
            .execute("rng-test", "nh.random(1, 'x')")
            .expect_err("non-numeric bound fails");
        assert_eq!(
            error.to_string(),
            "Lua operation failed: calling Lua chunk: [string \"rng-test\"]:1: \
             bad argument #2 to 'random' (number expected, got string)"
        );

        engine
            .execute("rng-test", "after = nh.rn2(100)")
            .expect("state still works after Lua errors");
        assert_eq!(engine.global_integer("after").expect("rn2 result"), 45);
    }

    #[test]
    fn random_callbacks_match_c_semantics() {
        let mut game = Game::new(1, 1);
        let mut engine = LuaEngine::new(&mut game).expect("create Lua engine");
        engine
            .execute(
                "rng-test",
                "one = nh.rn2(100); two = nh.random(5, 8); three = nh.random(100)",
            )
            .expect("execute RNG callbacks");
        assert_eq!(engine.global_integer("one").expect("rn2 result"), 45);
        assert_eq!(
            engine.global_integer("two").expect("random two-arg result"),
            7
        );
        assert_eq!(
            engine
                .global_integer("three")
                .expect("random one-arg result"),
            60
        );
    }

    /// A zero bound panics where C's division by zero traps (UB-004). The
    /// panic must become a Lua error: unwinding into Lua's C frames aborts.
    #[test]
    fn zero_bound_draws_fail_as_lua_errors() {
        let mut game = Game::new(1, 1);
        let mut engine = LuaEngine::new(&mut game).expect("create Lua engine");
        for script in ["value = nh.rn2(0)", "value = nh.random(5, 0)"] {
            let result = engine.execute("zero-bound", script);
            if cfg!(target_arch = "aarch64") {
                result.expect("aarch64 divides by zero without trapping");
            } else {
                let error = result.expect_err("the zero bound panics");
                assert!(error.to_string().contains("RND(0)"), "{error}");
            }
        }
    }

    /// C's panic() in end.c does not return: called from a native function
    /// of a level script (here create_monster() in sp_lev.c, given a class
    /// that no monster has), it ends the game with its own text, and no
    /// script `pcall` catches it.
    #[test]
    #[should_panic(expected = "create_monster: unknown monster class '1'")]
    fn game_panic_in_a_native_function_ends_the_game() {
        let mut game = Game::new(1, 1);
        game.init_dungeons(Path::new(crate::REFERENCE_DAT_DIR), false, "Arc")
            .expect("load dungeon.lua");
        let mut engine = LuaEngine::new(&mut game).expect("create Lua engine");
        let _ = engine.execute("panic", "pcall(des.monster, { class = '1' })");
    }

    /// Runs `nhcore.lua`, the quest texts and every level script of a whole
    /// dungeon through the native callbacks, so that `just check-asan`, which
    /// runs the library tests, covers the FFI of `lua/*.rs`.
    #[test]
    fn every_level_script_runs_through_the_callbacks() {
        let options = crate::program::startup::StartupOptions {
            seed: 7,
            player_name: "tester".to_owned(),
            role: "Val".to_owned(),
            ..Default::default()
        };
        let mut game = options.game();
        game.flags.legacy = true;
        game.init_windows();
        game.init_sound_display_windows();
        let data_dir = Path::new(crate::REFERENCE_DAT_DIR);
        game.new_game(data_dir, false, Some(options.seed))
            .expect("make a new game");
        let first = game.hero.level;
        let mut levels = Vec::new();
        for (dungeon, d) in game.topology.dungeons.iter().enumerate() {
            for level in 1..=d.level_count {
                let address = crate::dungeon::LevelAddress {
                    dungeon: dungeon as i16,
                    level,
                };
                // The Planes' placeholder has no level file.
                let dummy = game
                    .topology
                    .is_special(address)
                    .is_some_and(|l| l.definition.name == "dummy");
                if address != first && !dummy {
                    levels.push(address);
                }
            }
        }
        for address in levels {
            game.go_to_new_level(data_dir, address, Some(options.seed))
                .expect("make the level");
        }
        assert!(
            game.show_quest_text(data_dir, "legacy")
                .expect("load quest.lua")
        );
    }

    /// C's nhl_text() in nhlua.c: each line ends at a newline within 76
    /// characters, else at the last space at or before the 77th. C walks back
    /// from the last character for the last line too, so a text that does
    /// not end in a space or newline loses its last word, one empty line for
    /// each of its letters (an upstream bug that the port keeps).
    #[test]
    fn text_is_cut_into_lines_as_c_cuts_it() {
        let lines = |text: &str| -> Vec<String> {
            text_lines(text.as_bytes())
                .into_iter()
                .map(|line| String::from_utf8(line).expect("ASCII in, ASCII out"))
                .collect()
        };
        assert_eq!(lines(""), [""]);
        assert_eq!(lines("Line one\nLine two\n"), ["Line one", "Line two"]);
        assert_eq!(lines("Hello world "), ["Hello world"]);
        assert_eq!(lines("Hello world"), ["Hello", "", "", "", "", ""]);
        assert_eq!(lines("abc"), ["", "", ""]);
        let words = "aaaa ".repeat(20);
        assert_eq!(
            lines(&words),
            ["aaaa ".repeat(15).trim_end(), "aaaa ".repeat(5).trim_end()]
        );
        let long_line = format!("{}\ny ", "x".repeat(76));
        assert_eq!(lines(&long_line), ["x".repeat(76), "y".to_owned()]);
    }
}

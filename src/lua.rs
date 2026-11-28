//! Minimal ownership wrapper around the pinned Lua 5.4.8 C API.
//!
//! This currently implements the native callbacks needed while loading
//! `dat/nhlib.lua` and `dat/dungeon.lua`. It is not yet the complete NetHack
//! Lua API or sandbox.

use std::ffi::CString;
use std::path::{Path, PathBuf};

use crate::rng::GameRng;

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

    pub enum lua_State {}
    pub type lua_Integer = i64;
    pub type lua_Unsigned = u64;
    pub type lua_KContext = isize;
    pub type lua_CFunction = Option<unsafe extern "C" fn(*mut lua_State) -> c_int>;
    pub type lua_KFunction =
        Option<unsafe extern "C" fn(*mut lua_State, c_int, lua_KContext) -> c_int>;

    unsafe extern "C" {
        pub fn luaL_newstate() -> *mut lua_State;
        pub fn luaL_openlibs(state: *mut lua_State);
        pub fn lua_close(state: *mut lua_State);
        pub fn luaL_loadfilex(
            state: *mut lua_State,
            filename: *const c_char,
            mode: *const c_char,
        ) -> c_int;
        pub fn luaL_loadbufferx(
            state: *mut lua_State,
            buffer: *const c_char,
            size: usize,
            name: *const c_char,
            mode: *const c_char,
        ) -> c_int;
        pub fn lua_pcallk(
            state: *mut lua_State,
            nargs: c_int,
            nresults: c_int,
            errfunc: c_int,
            ctx: lua_KContext,
            k: lua_KFunction,
        ) -> c_int;
        pub fn luaL_error(state: *mut lua_State, format: *const c_char, ...) -> c_int;
        pub fn luaL_checkinteger(state: *mut lua_State, arg: c_int) -> lua_Integer;

        pub fn lua_gettop(state: *mut lua_State) -> c_int;
        pub fn lua_settop(state: *mut lua_State, index: c_int);
        pub fn lua_type(state: *mut lua_State, index: c_int) -> c_int;
        pub fn lua_tolstring(
            state: *mut lua_State,
            index: c_int,
            length: *mut usize,
        ) -> *const c_char;
        pub fn lua_tointegerx(
            state: *mut lua_State,
            index: c_int,
            is_number: *mut c_int,
        ) -> lua_Integer;
        pub fn lua_rawlen(state: *mut lua_State, index: c_int) -> lua_Unsigned;
        pub fn lua_touserdata(state: *mut lua_State, index: c_int) -> *mut c_void;

        pub fn lua_createtable(state: *mut lua_State, array: c_int, records: c_int);
        pub fn lua_getglobal(state: *mut lua_State, name: *const c_char) -> c_int;
        pub fn lua_setglobal(state: *mut lua_State, name: *const c_char);
        pub fn lua_getfield(state: *mut lua_State, index: c_int, key: *const c_char) -> c_int;
        pub fn lua_setfield(state: *mut lua_State, index: c_int, key: *const c_char);
        pub fn lua_rawgeti(state: *mut lua_State, index: c_int, n: lua_Integer) -> c_int;

        pub fn lua_pushinteger(state: *mut lua_State, value: lua_Integer);
        pub fn lua_pushstring(state: *mut lua_State, value: *const c_char) -> *const c_char;
        pub fn lua_pushlightuserdata(state: *mut lua_State, value: *mut c_void);
        pub fn lua_pushcclosure(state: *mut lua_State, function: lua_CFunction, upvalues: c_int);
    }
}

const LUA_OK: i32 = 0;
const LUA_MULTRET: i32 = -1;
const LUA_TTABLE: i32 = 5;
const LUA_REGISTRYINDEX: i32 = -1_001_000;
const LUA_UPVALUE_1: i32 = LUA_REGISTRYINDEX - 1;

struct LuaState {
    pointer: *mut ffi::lua_State,
}

impl LuaState {
    fn new() -> Result<Self, LuaError> {
        let pointer = unsafe { ffi::luaL_newstate() };
        if pointer.is_null() {
            return Err(LuaError::StateCreation);
        }
        unsafe { ffi::luaL_openlibs(pointer) };
        Ok(Self { pointer })
    }

    fn load_file(&mut self, path: &Path) -> Result<(), LuaError> {
        let path_text = path
            .to_str()
            .ok_or_else(|| LuaError::InvalidPath(path.to_owned()))?;
        let path_c = c_string(path_text)?;
        self.reset();
        let status =
            unsafe { ffi::luaL_loadfilex(self.pointer, path_c.as_ptr(), std::ptr::null()) };
        if status != LUA_OK {
            return Err(self.runtime_error(format!("loading {}", path.display())));
        }
        self.call()
    }

    fn execute(&mut self, name: &str, source: &str) -> Result<(), LuaError> {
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
        let status = unsafe { ffi::lua_pcallk(self.pointer, 0, LUA_MULTRET, 0, 0, None) };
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

    fn global_table_len(&mut self, name: &str) -> Result<usize, LuaError> {
        let name_c = c_string(name)?;
        unsafe { ffi::lua_getglobal(self.pointer, name_c.as_ptr()) };
        self.expect_table(name)?;
        let length = unsafe { ffi::lua_rawlen(self.pointer, -1) as usize };
        self.reset();
        Ok(length)
    }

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

    fn global_integer(&mut self, name: &str) -> Result<i64, LuaError> {
        let name_c = c_string(name)?;
        unsafe { ffi::lua_getglobal(self.pointer, name_c.as_ptr()) };
        let value = unsafe { ffi::lua_tointegerx(self.pointer, -1, std::ptr::null_mut()) };
        self.reset();
        Ok(value)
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
                return Err(LuaError::Type {
                    name: format!("{table}[{index}].{field}"),
                    expected: "string",
                    actual: ffi::lua_type(self.pointer, -1),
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

    fn register_nh(&mut self, rng: *mut GameRng) -> Result<(), LuaError> {
        let nh = c_string("nh")?;
        let rn2 = c_string("rn2")?;
        let random = c_string("random")?;
        unsafe {
            ffi::lua_createtable(self.pointer, 0, 2);
            let callbacks: [(*const std::ffi::c_char, ffi::lua_CFunction); 2] = [
                (rn2.as_ptr(), Some(rn2_callback)),
                (random.as_ptr(), Some(random_callback)),
            ];
            for (name, callback) in callbacks {
                ffi::lua_pushlightuserdata(self.pointer, rng.cast());
                ffi::lua_pushcclosure(self.pointer, callback, 1);
                ffi::lua_setfield(self.pointer, -2, name);
            }
            ffi::lua_setglobal(self.pointer, nh.as_ptr());
        }
        Ok(())
    }

    fn initialize_u(&mut self) -> Result<(), LuaError> {
        let u = c_string("u")?;
        let role = c_string("role")?;
        let role_name = c_string("Archeologist")?;
        unsafe {
            ffi::lua_createtable(self.pointer, 0, 1);
            ffi::lua_pushstring(self.pointer, role_name.as_ptr());
            ffi::lua_setfield(self.pointer, -2, role.as_ptr());
            ffi::lua_setglobal(self.pointer, u.as_ptr());
        }
        Ok(())
    }
}

impl Drop for LuaState {
    fn drop(&mut self) {
        unsafe { ffi::lua_close(self.pointer) };
    }
}

/// A Lua state and the gameplay RNG referenced by its native callbacks.
///
/// The state field is dropped before the RNG allocation, so callback pointers
/// remain valid for the state's entire lifetime.
pub struct LuaEngine {
    state: LuaState,
    _rng: Box<GameRng>,
}

impl LuaEngine {
    pub fn new(core_seed: u64, display_seed: u64) -> Result<Self, LuaError> {
        let mut state = LuaState::new()?;
        let mut rng = Box::new(GameRng::new(core_seed, display_seed));
        state.register_nh(&mut *rng)?;
        state.initialize_u()?;
        Ok(Self { state, _rng: rng })
    }

    pub fn load_file(&mut self, path: &Path) -> Result<(), LuaError> {
        self.state.load_file(path)
    }

    pub fn load_baseline_data(&mut self, data_dir: &Path) -> Result<(), LuaError> {
        self.load_file(&data_dir.join("nhlib.lua"))?;
        self.load_file(&data_dir.join("dungeon.lua"))
    }

    pub fn execute(&mut self, name: &str, source: &str) -> Result<(), LuaError> {
        self.state.execute(name, source)
    }

    pub fn global_table_len(&mut self, name: &str) -> Result<usize, LuaError> {
        self.state.global_table_len(name)
    }

    pub fn table_string_entry(&mut self, table: &str, index: i64) -> Result<String, LuaError> {
        self.state.table_string_entry(table, index)
    }

    pub fn global_integer(&mut self, name: &str) -> Result<i64, LuaError> {
        self.state.global_integer(name)
    }

    pub fn table_string_field(
        &mut self,
        table: &str,
        index: i64,
        field: &str,
    ) -> Result<String, LuaError> {
        self.state.table_string_field(table, index, field)
    }

    pub fn table_integer_field(
        &mut self,
        table: &str,
        index: i64,
        field: &str,
    ) -> Result<i64, LuaError> {
        self.state.table_integer_field(table, index, field)
    }
}

unsafe extern "C" fn rn2_callback(state: *mut ffi::lua_State) -> i32 {
    unsafe {
        if ffi::lua_gettop(state) != 1 {
            return ffi::luaL_error(state, c"Wrong args".as_ptr());
        }
        let bound = ffi::luaL_checkinteger(state, 1);
        if bound <= 0 || bound > i32::MAX as i64 {
            return ffi::luaL_error(state, c"rn2 requires a positive 32-bit bound".as_ptr());
        }
        let rng = rng_from_upvalue(state);
        ffi::lua_pushinteger(state, i64::from((*rng).rn2(bound as u32)));
        1
    }
}

unsafe extern "C" fn random_callback(state: *mut ffi::lua_State) -> i32 {
    unsafe {
        let argc = ffi::lua_gettop(state);
        if argc != 1 && argc != 2 {
            return ffi::luaL_error(state, c"Wrong args".as_ptr());
        }
        let bound = ffi::luaL_checkinteger(state, argc);
        if bound <= 0 || bound > i32::MAX as i64 {
            return ffi::luaL_error(state, c"random requires a positive 32-bit bound".as_ptr());
        }
        let lower = if argc == 2 {
            ffi::luaL_checkinteger(state, 1)
        } else {
            0
        };
        let rng = rng_from_upvalue(state);
        let value = lower + i64::from((*rng).rn2(bound as u32));
        ffi::lua_pushinteger(state, value);
        1
    }
}

unsafe fn rng_from_upvalue(state: *mut ffi::lua_State) -> *mut GameRng {
    unsafe { ffi::lua_touserdata(state, LUA_UPVALUE_1).cast() }
}

fn c_string(text: &str) -> Result<CString, LuaError> {
    CString::new(text).map_err(|_| LuaError::Runtime("string contains NUL".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baseline_data_loads_and_alignment_matches_c_rng() {
        let mut engine = LuaEngine::new(1, 1).expect("create Lua engine");
        engine
            .load_baseline_data(Path::new("target/reference/NetHack-5.0.0/dat"))
            .expect("load baseline Lua data");

        assert_eq!(engine.global_table_len("align").expect("align length"), 3);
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
            engine.global_table_len("dungeon").expect("dungeon length"),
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
    fn random_callbacks_match_c_semantics() {
        let mut engine = LuaEngine::new(1, 1).expect("create Lua engine");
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
}

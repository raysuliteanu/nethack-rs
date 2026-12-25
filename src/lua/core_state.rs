// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from questpgr.c, nhlua.c and cmd.c. The Git
// history records each change and its date.
//
// Copyright 1991, M. Stephenson
// Copyright (c) 2018 by Pasi Kallinen
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! The core Lua state (C `gl.luacore`): `nhcore.lua`, loaded once when a
//! game starts and kept until it ends, with the `nh_lua_variables` that
//! `nh.variable()` reads and writes from any state, and the callbacks that
//! `nh.callback()` registers ([ADR 0008](../../docs/adr/0008-kept-lua-states.md)).

use std::path::Path;

use super::{
    LUA_OK, LUA_TBOOLEAN, LUA_TFUNCTION, LUA_TNIL, LUA_TNUMBER, LUA_TSTRING, LUA_TTABLE, LuaEngine,
    LuaError, LuaState, ffi, protected_call, raise_error, upvalue_game,
};
use crate::end_of_game::game_panic;
use crate::game::{Game, Hero, MonsterVitals, ObjectId};
use crate::hero::new_hero::KnownSpell;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::WornSlots;

/// C `nhcore_call_names[]`, by `NHCORE_*` index.
const NHCORE_CALL_NAMES: [&std::ffi::CStr; NUM_NHCORE_CALLS] = [
    c"start_new_game",
    c"restore_old_game",
    c"moveloop_turn",
    c"game_exit",
    c"getpos_tip",
    c"enter_tutorial",
    c"leave_tutorial",
];

/// C `NHCORE_*`: the `nhcore` table's callbacks.
pub const NHCORE_START_NEW_GAME: usize = 0;
pub const NHCORE_RESTORE_OLD_GAME: usize = 1;
pub const NHCORE_MOVELOOP_TURN: usize = 2;
pub const NHCORE_GAME_EXIT: usize = 3;
pub(crate) const NHCORE_GETPOS_TIP: usize = 4;
const NHCORE_ENTER_TUTORIAL: usize = 5;
const NHCORE_LEAVE_TUTORIAL: usize = 6;
pub const NUM_NHCORE_CALLS: usize = 7;

/// C `nhcb_name[]` (`decl.c`): the events `nh.callback()` can hook, by
/// `NHCB_*` index.
const NHCB_NAME: [&str; NUM_NHCB] = ["cmd_before", "level_enter", "level_leave", "end_turn"];

/// C `NHCB_*`.
const NHCB_CMD_BEFORE: usize = 0;
pub(crate) const NHCB_LVL_ENTER: usize = 1;
pub(crate) const NHCB_LVL_LEAVE: usize = 2;
pub(crate) const NHCB_END_TURN: usize = 3;
pub const NUM_NHCB: usize = 4;

/// What the hero was like before the tutorial, which starts over with nothing.
/// It is not saved with the game, so the tutorial allows no saving.
/// C: gg.gmst_*
pub(crate) struct StoredGame {
    moves: i64,
    /// What the hero carried, the last first, and where it was worn.
    inventory: Vec<(ObjectId, WornSlots)>,
    hero: Hero,
    discoveries: Vec<ObjectTypeId>,
    monster_vitals: Vec<MonsterVitals>,
    spellbook: Vec<KnownSpell>,
}

/// The core Lua script, `nhcore.lua`: the state the game keeps for it, which
/// of its callbacks are worth calling, and the game it puts away while the
/// hero is in the tutorial.
#[derive(Default)]
pub struct CoreScript {
    /// The core Lua state, kept from `new_game()` until
    /// the game ends; `callbacks_available` (`nhlua.c`) marks the
    /// `nhcore` callbacks still worth looking up.
    /// C: gl.luacore
    pub(crate) state: Option<LuaCore>,
    /// C: nhcore_call_available
    pub callbacks_available: [bool; NUM_NHCORE_CALLS],
    /// The game that the tutorial interrupts.
    pub(crate) stored_game: Option<Box<StoredGame>>,
    /// How many callbacks Lua registered for each `NHCB_*` event.
    /// C: nhcb_counts
    pub callback_counts: [i32; NUM_NHCB],
    /// The state that keeps `quest.lua` loaded, made when the first quest
    /// or common text is shown.
    /// C: questpgr.c:questlua
    pub(crate) quest_texts: Option<super::quest::QuestTextState>,
}

/// The core Lua state the game keeps (C `gl.luacore`). Like a kept
/// themed-room state, its callbacks act on no game between uses.
pub(crate) struct LuaCore(LuaState);

impl Game {
    /// Makes the core Lua state: `nhlib.lua`, as every game state has it,
    /// then `nhcore.lua`. C keeps no state if either fails to load.
    /// C: nhlua.c:l_nhcore_init()
    pub fn core_init(&mut self, data_dir: &Path) -> Result<(), LuaError> {
        let state = {
            let mut engine = LuaEngine::new(self)?;
            engine.load_nethack_library(data_dir)?;
            match engine.load_file(&data_dir.join("nhcore.lua")) {
                Ok(()) => Some(engine.into_themes().0),
                // The script could not be loaded, so there is no core state.
                Err(_) => None,
            }
        };
        self.core_script.state = state.map(LuaCore);
        if self.core_script.state.is_some() {
            self.core_script.callbacks_available = [true; NUM_NHCORE_CALLS];
        }
        Ok(())
    }

    /// Calls `nhcore[name]` for core callback `callback_index`; one that is not a
    /// function is not looked up again.
    ///
    /// Like C, this leaves the `nhcore` table and the result on the core
    /// state's stack.
    /// C: nhlua.c:l_nhcore_call()
    pub fn core_call(&mut self, callback_index: usize) {
        if callback_index >= NUM_NHCORE_CALLS
            || !self.core_script.callbacks_available[callback_index]
        {
            return;
        }
        let Some(core) = &self.core_script.state else {
            return;
        };
        let state = core.0.pointer;
        let cell: *const super::GameCell = &*core.0.game;
        let game: *mut Game = self;
        // SAFETY: the state is the game's core state, alive until the game
        // drops it below; from here on the game is reached only through
        // `game`, which the state's callbacks share, and no Rust reference
        // into it is live across a call into Lua.
        unsafe {
            (*cell).set(game);
            ffi::lua_getglobal(state, c"nhcore".as_ptr());
            if ffi::lua_type(state, -1) != LUA_TTABLE {
                (*cell).set(std::ptr::null_mut());
                (*game).core_script.state = None;
                return;
            }
            ffi::lua_getfield(state, -1, NHCORE_CALL_NAMES[callback_index].as_ptr());
            if ffi::lua_type(state, -1) == LUA_TFUNCTION {
                protected_call_or_panic(state, 0, 1, "l_nhcore_call");
            } else {
                (*game).core_script.callbacks_available[callback_index] = false;
            }
            (*cell).set(std::ptr::null_mut());
        }
    }

    /// The variables that scripts keep in the core state, as a script that sets
    /// them again.
    /// C: nhlua.c:get_nh_lua_variables()
    pub(crate) fn core_variables(&mut self) -> Vec<u8> {
        let Some(core) = self.core_script.state.as_ref() else {
            game_panic("nh luacore not inited");
        };
        let state = core.0.pointer;
        let cell: *const super::GameCell = &*core.0.game;
        let game: *mut Game = self;
        // SAFETY: as in `core_call()`.
        unsafe {
            (*cell).set(game);
            ffi::lua_getglobal(state, c"get_variables_string".as_ptr());
            let mut variables = Vec::new();
            if ffi::lua_type(state, -1) == LUA_TFUNCTION {
                // C `nhl_pcall_handle(..., NHLpa_impossible)`: a saved
                // game's script of variables can leave them unsaveable.
                if protected_call(state, 0, 1) == LUA_OK {
                    variables = to_cstring(state, -1).into_bytes();
                } else {
                    let message = error_text(state);
                    self.impossible(&format!("Lua error: get_nh_lua_variables {message}"));
                }
            }
            ffi::lua_settop(state, -2);
            (*cell).set(std::ptr::null_mut());
            variables
        }
    }

    /// Runs the script of [`Game::core_variables`] from a saved game, in a new
    /// core state if there is none.
    /// C: nhlua.c:restore_luadata()
    pub(crate) fn restore_core_variables(
        &mut self,
        script: &[u8],
    ) -> Result<(), crate::persistence::save_layout::SaveError> {
        let invalid = crate::persistence::save_layout::SaveError::Invalid("script of variables");
        if self.core_script.state.is_none() {
            let data_dir = self.program.data_dir.clone();
            self.core_init(&data_dir).map_err(|_| invalid.clone())?;
        }
        let script = std::ffi::CString::new(script).map_err(|_| invalid)?;
        let core = self
            .core_script
            .state
            .as_ref()
            .expect("core_init() above made the core state if there was none");
        let state = core.0.pointer;
        let cell: *const super::GameCell = &*core.0.game;
        let game: *mut Game = self;
        // SAFETY: as in `core_call()`.
        unsafe {
            (*cell).set(game);
            ffi::luaL_loadstring(state, script.as_ptr());
            protected_call_or_panic(state, 0, 0, "restore_luadata");
            (*cell).set(std::ptr::null_mut());
        }
        Ok(())
    }

    /// Tells the core Lua state that the hero enters or leaves the tutorial,
    /// and the hero that entering took their armor. Having left, they can't
    /// go back.
    /// C: nhlua.c:tutorial()
    pub(crate) fn tell_of_tutorial(&mut self, entering: bool) {
        if entering {
            self.core_call(NHCORE_ENTER_TUTORIAL);
            self.print_message(
                "Note that your AC changed because your armor has been removed for the tutorial.",
            );
        } else {
            self.core_call(NHCORE_LEAVE_TUTORIAL);
            self.core_script.callbacks_available[NHCORE_ENTER_TUTORIAL] = false;
            self.core_script.callbacks_available[NHCORE_LEAVE_TUTORIAL] = false;
        }
    }

    /// Puts away what the hero has and knows, for the tutorial.
    /// C: nhlua.c:nhl_gamestate()
    fn store_game(&mut self) {
        let mut inventory = Vec::new();
        while let Some(object) = self.hero_extras.inventory {
            let worn = self.objects.get(object).worn_mask;
            self.set_not_worn(Some(object));
            self.remove_from_inventory(object);
            inventory.push((object, worn));
        }
        self.hero_extras.last_inventory_letter = 51; // The next is 'a'.
        self.core_script.stored_game = Some(Box::new(StoredGame {
            moves: self.clock.moves,
            inventory,
            hero: self.hero,
            discoveries: self.catalog.object_types.discoveries.clone(),
            monster_vitals: self.catalog.monster_vitals.clone(),
            spellbook: self.hero_extras.spellbook.clone(),
        }));
        self.hero_extras.spellbook.fill(KnownSpell::default());
    }

    /// Gives the hero back what [`Game::store_game`] put away.
    /// C: nhlua.c:nhl_gamestate()
    /// C: nhlua.c:free_tutorial()
    fn restore_stored_game(&mut self, stored: StoredGame) {
        self.clock.moves = stored.moves;
        self.print_message(&format!("Resetting time to move #{}.", self.clock.moves));
        self.hero_extras.last_inventory_letter = 51;
        while let Some(object) = self.hero_extras.inventory {
            self.use_up_all(object);
        }
        for (object, worn) in stored.inventory.into_iter().rev() {
            let no_merge = std::mem::replace(&mut self.objects.get_mut(object).no_merge, true);
            self.add_to_inventory(object);
            self.objects.get_mut(object).no_merge = no_merge;
            if !worn.is_empty() {
                self.set_worn(Some(object), worn);
            }
        }
        // The level change in progress goes on.
        let (level, previous_level) = (self.hero.level, self.hero.previous_level);
        self.hero = stored.hero;
        self.hero.level = level;
        self.hero.previous_level = previous_level;
        self.catalog.object_types.discoveries = stored.discoveries;
        self.catalog.monster_vitals = stored.monster_vitals;
        self.catalog.object_types.called_names.fill(None);
        self.init_hero_hunger();
        self.hero_extras.spellbook = stored.spellbook;
    }

    /// Whether the core Lua state allows the command named `command`.
    /// C: cmd.c:can_do_extcmd()
    pub(crate) fn core_allows_command(&mut self, command: &str) -> bool {
        if self.core_script.callback_counts[NHCB_CMD_BEFORE] == 0 {
            return true;
        }
        let Some(core) = &self.core_script.state else {
            return true;
        };
        let state = core.0.pointer;
        let cell: *const super::GameCell = &*core.0.game;
        let game: *mut Game = self;
        let name = std::ffi::CString::new(NHCB_NAME[NHCB_CMD_BEFORE])
            .expect("callback names are constants without NUL");
        let command = std::ffi::CString::new(command).expect("extended command names have no NUL");
        // SAFETY: as in `core_call()`.
        unsafe {
            (*cell).set(game);
            ffi::lua_getglobal(state, c"nh_callback_run".as_ptr());
            ffi::lua_pushstring(state, name.as_ptr());
            ffi::lua_pushstring(state, command.as_ptr());
            protected_call_or_panic(state, 2, 1, "can_do_extcmd");
            let allows = ffi::lua_toboolean(state, -1) != 0;
            ffi::lua_settop(state, 0);
            (*cell).set(std::ptr::null_mut());
            allows
        }
    }

    /// Runs the core's `nh_callback_run(name)` for event `callback`, if any
    /// callbacks are registered for it.
    pub(crate) fn run_core_callbacks(&mut self, callback: usize, caller: &str) {
        if self.core_script.callback_counts[callback] == 0 {
            return;
        }
        let Some(core) = &self.core_script.state else {
            return;
        };
        let state = core.0.pointer;
        let cell: *const super::GameCell = &*core.0.game;
        let game: *mut Game = self;
        let name = std::ffi::CString::new(NHCB_NAME[callback])
            .expect("callback names are constants without NUL");
        // SAFETY: as in l_nhcore_call().
        unsafe {
            (*cell).set(game);
            ffi::lua_getglobal(state, c"nh_callback_run".as_ptr());
            ffi::lua_pushstring(state, name.as_ptr());
            protected_call_or_panic(state, 1, 0, caller);
            ffi::lua_settop(state, 0);
            (*cell).set(std::ptr::null_mut());
        }
    }
}

impl CoreScript {
    /// Closes the core Lua state and the quest-text one.
    /// C: nhlua.c:l_nhcore_done()
    /// C: questpgr.c:free_questpager()
    pub(crate) fn close(&mut self) {
        self.state = None;
        self.quest_texts = None;
    }
}

/// Puts the hero's game away, or with a true argument restores it.
/// C: nhlua.c:nhl_gamestate()
pub(super) unsafe extern "C" fn game_state_callback(state: *mut ffi::lua_State) -> i32 {
    // SAFETY: Lua calls this with its game cell as the first upvalue.
    super::guard(state, || unsafe {
        let restores = ffi::lua_gettop(state) > 0 && ffi::lua_toboolean(state, -1) != 0;
        let game = &mut *upvalue_game(state);
        match game.core_script.stored_game.take() {
            Some(stored) if restores => game.restore_stored_game(*stored),
            None if !restores => game.store_game(),
            stored => {
                let (what, how) = if restores {
                    ("restore", "not stored")
                } else {
                    ("save", "already stored")
                };
                game.core_script.stored_game = stored;
                game.impossible(&format!(
                    "nhl_gamestate: inconsistent state ({what} vs {how})"
                ));
            }
        }
        game.update_inventory();
        0
    })
}

/// C `nhl_pcall_handle(..., NHLpa_panic)`: a failed call ends the game.
///
/// # Safety
///
/// `state` is a live Lua state with the function and its arguments pushed.
unsafe fn protected_call_or_panic(
    state: *mut ffi::lua_State,
    argument_count: i32,
    result_count: i32,
    name: &str,
) {
    // SAFETY: as the caller promises.
    unsafe {
        if protected_call(state, argument_count, result_count) != LUA_OK {
            let message = error_text(state);
            game_panic(format_args!("Lua error in {name}: {message}"));
        }
    }
}

/// The text of the error at the top of `state`, if it has one.
///
/// # Safety
///
/// `state` is a live Lua state with a value on its stack.
unsafe fn error_text(state: *mut ffi::lua_State) -> String {
    // SAFETY: as the caller promises.
    unsafe {
        let mut length = 0;
        let text = ffi::lua_tolstring(state, -1, &mut length);
        if text.is_null() {
            String::new()
        } else {
            String::from_utf8_lossy(std::slice::from_raw_parts(text.cast::<u8>(), length))
                .into_owned()
        }
    }
}

/// The game's core state, for `nh.variable()` and `nh.callback()` called
/// from any state.
///
/// # Safety
///
/// `state` is running a native callback whose first upvalue is its game
/// cell, which holds a live game.
unsafe fn lua_core_of(state: *mut ffi::lua_State) -> *mut ffi::lua_State {
    // SAFETY: as the caller promises.
    unsafe {
        let game = upvalue_game(state);
        match &(*game).core_script.state {
            Some(core) => core.0.pointer,
            None => game_panic("nh luacore not inited"),
        }
    }
}

/// The string at `index` of `state`, as Lua gives it.
///
/// # Safety
///
/// `index` is a string or number on `state`'s stack.
unsafe fn to_cstring(state: *mut ffi::lua_State, index: i32) -> std::ffi::CString {
    // SAFETY: as the caller promises.
    unsafe {
        let mut length = 0;
        let text = ffi::lua_tolstring(state, index, &mut length);
        let bytes = std::slice::from_raw_parts(text.cast::<u8>(), length);
        std::ffi::CString::new(bytes).unwrap_or_default()
    }
}

/// Gets (one argument) or sets (two) a variable kept in the core state's
/// `nh_lua_variables`, which C saves with the game.
/// C: nhlua.c:nhl_variable()
pub(super) unsafe extern "C" fn variable_callback(state: *mut ffi::lua_State) -> i32 {
    // SAFETY: Lua calls this with its game cell as the first upvalue.
    super::guard(state, || unsafe {
        let argument_count = ffi::lua_gettop(state);
        let core = lua_core_of(state);
        ffi::lua_getglobal(core, c"nh_lua_variables".as_ptr());
        // A saved game's script of variables can set it to anything.
        if ffi::lua_type(core, -1) != LUA_TTABLE {
            (*upvalue_game(state)).impossible("nh_lua_variables is not a lua table");
            return 0;
        }
        if argument_count == 1 {
            let key = ffi::luaL_checklstring(state, 1, std::ptr::null_mut());
            ffi::lua_getfield(core, -1, key);
            match ffi::lua_type(core, -1) {
                LUA_TSTRING => {
                    let value = to_cstring(core, -1);
                    ffi::lua_pushstring(state, value.as_ptr());
                }
                LUA_TNIL => ffi::lua_pushnil(state),
                LUA_TBOOLEAN => ffi::lua_pushboolean(state, ffi::lua_toboolean(core, -1)),
                LUA_TNUMBER => {
                    ffi::lua_pushinteger(state, ffi::lua_tointegerx(core, -1, std::ptr::null_mut()))
                }
                LUA_TTABLE => {
                    ffi::lua_getglobal(core, c"nh_get_variables_string".as_ptr());
                    ffi::lua_pushvalue(core, -2);
                    protected_call_or_panic(core, 1, 1, "nhl_variable");
                    let source = to_cstring(core, -1);
                    ffi::luaL_loadstring(state, source.as_ptr());
                    protected_call_or_panic(state, 0, 1, "nhl_variable-1");
                }
                _ => return raise_error(state, "Cannot get variable of that type"),
            }
            1
        } else if argument_count == 2 {
            let key = ffi::luaL_checklstring(state, 1, std::ptr::null_mut());
            match ffi::lua_type(state, -1) {
                LUA_TSTRING => {
                    let value = to_cstring(state, -1);
                    ffi::lua_pushstring(core, value.as_ptr());
                    ffi::lua_setfield(core, -2, key);
                }
                LUA_TNIL => {
                    ffi::lua_pushnil(core);
                    ffi::lua_setfield(core, -2, key);
                }
                LUA_TBOOLEAN => {
                    ffi::lua_pushboolean(core, ffi::lua_toboolean(state, -1));
                    ffi::lua_setfield(core, -2, key);
                }
                LUA_TNUMBER => {
                    ffi::lua_pushinteger(
                        core,
                        ffi::lua_tointegerx(state, -1, std::ptr::null_mut()),
                    );
                    ffi::lua_setfield(core, -2, key);
                }
                LUA_TTABLE => {
                    ffi::lua_getglobal(state, c"nh_set_variables_string".as_ptr());
                    ffi::lua_pushstring(state, key);
                    ffi::lua_pushvalue(state, -3);
                    protected_call_or_panic(state, 2, 1, "nhl_variable-2");
                    let source = to_cstring(state, -1);
                    ffi::luaL_loadstring(core, source.as_ptr());
                    protected_call_or_panic(core, 0, 0, "nhl_variable-3");
                }
                _ => return raise_error(state, "Cannot set variable of that type"),
            }
            0
        } else {
            raise_error(state, "Wrong number of arguments")
        }
    })
}

/// Registers (or with a true third argument removes) core function `fn`
/// as a callback for event `callback`.
/// C: nhlua.c:nhl_callback()
pub(super) unsafe extern "C" fn callback_callback(state: *mut ffi::lua_State) -> i32 {
    // SAFETY: Lua calls this with its game cell as the first upvalue.
    super::guard(state, || unsafe {
        let argument_count = ffi::lua_gettop(state);
        let core = lua_core_of(state);
        if argument_count != 2 && argument_count != 3 {
            return 0;
        }
        let (rm, function, callback) = if argument_count == 2 {
            (
                false,
                ffi::luaL_checklstring(state, -1, std::ptr::null_mut()),
                ffi::luaL_checklstring(state, -2, std::ptr::null_mut()),
            )
        } else {
            (
                ffi::lua_toboolean(state, -1) != 0,
                ffi::luaL_checklstring(state, -2, std::ptr::null_mut()),
                ffi::luaL_checklstring(state, -3, std::ptr::null_mut()),
            )
        };
        let callback_name = std::ffi::CStr::from_ptr(callback).to_bytes();
        let Some(i) = NHCB_NAME.iter().position(|n| n.as_bytes() == callback_name) else {
            return 0;
        };
        let game = upvalue_game(state);
        if rm {
            (*game).core_script.callback_counts[i] -= 1;
            assert!(
                (*game).core_script.callback_counts[i] >= 0,
                "nh.callback counts are wrong"
            );
        } else {
            (*game).core_script.callback_counts[i] += 1;
        }
        let setter = if rm {
            c"nh_callback_rm"
        } else {
            c"nh_callback_set"
        };
        ffi::lua_getglobal(core, setter.as_ptr());
        ffi::lua_pushstring(core, callback);
        ffi::lua_pushstring(core, function);
        protected_call_or_panic(core, 2, 0, "nhl_callback");
        0
    })
}

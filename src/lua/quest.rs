// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from questpgr.c. The Git history records
// each change and its date.
//
// Copyright 1991, M. Stephenson
// NetHack may be freely redistributed.  See license for details.

//! Looking up quest and common texts in `quest.lua` for `show_quest_text()`.

use super::{
    LUA_TFUNCTION, LUA_TNIL, LUA_TSTRING, LUA_TTABLE, LuaEngine, LuaError, LuaState, LuaThemes, ffi,
};
use crate::end_of_game::game_panic;
use crate::game::Game;

/// The Lua state that keeps `quest.lua` loaded from the first text shown
/// until the game ends; it acts on no game between texts.
/// C: questpgr.c:questlua
pub(crate) struct QuestTextState(LuaState);

impl<'g> LuaEngine<'g> {
    /// Gives up the game, keeping the state for the next text.
    pub(crate) fn into_quest_texts(self) -> QuestTextState {
        QuestTextState(self.into_themes().0)
    }

    /// An engine for the kept quest-text state, acting on `game` from now on.
    pub(crate) fn resume_quest_texts(state: QuestTextState, game: &'g mut Game) -> Self {
        Self::resume(LuaThemes(state.0), game)
    }
}

/// One message of `quest.lua`, as `show_quest_text_core()` picks it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct QuestText {
    /// The text, before its `%` escapes are converted.
    pub(crate) text: String,
    /// The one-line summary kept in the message history, if any.
    pub(crate) synopsis: Option<String>,
    /// C's `howtoput2i[]` value: 0 default, 1 pline, 2 text window,
    /// 3 menu window.
    pub(crate) output: i32,
}

/// What `quest.lua` lacks for a text, where C reports it if asked to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum MissingText {
    /// `questtext` is not a table.
    QuestTable,
    /// `questtext[section]` is not a table.
    Section,
    /// `questtext[section][message_id]` is not a table, and it has no
    /// fallback.
    Message,
    /// Neither the message nor its fallback, named here, is a table.
    MessageAndFallback(String),
    /// The message (or the fallback, if one is named) has neither a text nor
    /// a list of at least two.
    NotAnArray(Option<String>),
}

impl MissingText {
    /// What C's impossible() says of it, for `message_id` of `section` in
    /// `file`.
    /// C: questpgr.c:com_pager_core()
    pub(crate) fn report(&self, section: &str, message_id: &str, file: &str) -> String {
        match self {
            Self::QuestTable => format!("com_pager: questtext in {file} is not a lua table"),
            Self::Section => {
                format!("com_pager: questtext[{section}] in {file} is not a lua table")
            }
            Self::Message => format!(
                "com_pager: questtext[{section}][{message_id}] in {file} is not a lua table"
            ),
            Self::MessageAndFallback(fallback) => format!(
                "com_pager: questtext[{section}][{message_id}] and [][{fallback}] in {file} \
                 are not lua tables"
            ),
            Self::NotAnArray(fallback) => format!(
                "com_pager: questtext[{section}][{}] in {file} is not an array of strings",
                fallback.as_deref().unwrap_or(message_id)
            ),
        }
    }
}

/// C `howtoput[]` and `howtoput2i[]` (`questpgr.c`).
const HOWTOPUT: [(&str, i32); 5] = [
    ("pline", 1),
    ("window", 2),
    ("text", 2),
    ("menu", 3),
    ("default", 0),
];

impl LuaEngine<'_> {
    /// `questtext[section][message_id]` (or its `msg_fallbacks` entry) from the
    /// loaded `quest.lua`: its text, picking one of a list at random, its
    /// synopsis and how to show it; what is missing where there is none.
    /// C: questpgr.c:com_pager_core()
    pub(crate) fn quest_text(
        &mut self,
        section: &str,
        message_id: &str,
    ) -> Result<Result<QuestText, MissingText>, LuaError> {
        let state = self.state.pointer;
        let section = super::c_string(section)?;
        let message_id = super::c_string(message_id)?;
        // SAFETY: the state is live; strings are copied before the stack
        // entries holding them are popped.
        unsafe {
            ffi::lua_settop(state, 0);
            ffi::lua_getglobal(state, c"questtext".as_ptr());
            if ffi::lua_type(state, -1) != LUA_TTABLE {
                return Ok(Err(MissingText::QuestTable));
            }
            ffi::lua_getfield(state, -1, section.as_ptr());
            if ffi::lua_type(state, -1) != LUA_TTABLE {
                return Ok(Err(MissingText::Section));
            }
            let mut fallback: Option<std::ffi::CString> = None;
            loop {
                let key = fallback.as_deref().unwrap_or(&message_id);
                ffi::lua_getfield(state, -1, key.as_ptr());
                if ffi::lua_type(state, -1) == LUA_TTABLE {
                    break;
                }
                if let Some(fallback) = fallback {
                    let fallback = fallback.to_string_lossy().into_owned();
                    return Ok(Err(MissingText::MessageAndFallback(fallback)));
                }
                ffi::lua_getfield(state, -3, c"msg_fallbacks".as_ptr());
                if ffi::lua_type(state, -1) != LUA_TTABLE {
                    return Ok(Err(MissingText::Message));
                }
                let found = table_string(state, &message_id)?;
                ffi::lua_settop(state, -3);
                match found {
                    Some(name) => fallback = Some(super::c_string(&name)?),
                    None => return Ok(Err(MissingText::Message)),
                }
            }
            let mut text = table_string(state, c"text")?;
            let synopsis = table_string(state, c"synopsis")?;
            ffi::lua_getfield(state, -1, c"output".as_ptr());
            let output = match ffi::lua_type(state, -1) {
                LUA_TNIL => 0,
                LUA_TSTRING => {
                    let name = to_string(state, -1);
                    match HOWTOPUT.iter().find(|(n, _)| *n == name) {
                        Some(&(_, value)) => value,
                        None => {
                            game_panic(format_args!("com_pager: invalid output option {name:?}"))
                        }
                    }
                }
                _ => game_panic("com_pager: output is not a string"),
            };
            ffi::lua_settop(state, -2);
            if text.is_none() {
                let element_count = ffi::lua_rawlen(state, -1) as i32;
                if element_count < 2 {
                    let fallback = fallback.map(|name| name.to_string_lossy().into_owned());
                    return Ok(Err(MissingText::NotAnArray(fallback)));
                }
                let pick = self.game_mut().rng.below(element_count) + 1;
                ffi::lua_rawgeti(state, -1, i64::from(pick));
                text = Some(to_string(state, -1));
                ffi::lua_settop(state, -2);
            }
            let text = text.expect("text was given, or was just picked from the list");
            Ok(Ok(QuestText {
                text,
                synopsis,
                output,
            }))
        }
    }
}

/// C `get_table_str_opt(L, name, NULL)` on the table at the top of the
/// stack. C also runs function values, which `quest.lua` does not have.
///
/// # Safety
///
/// The top of `state`'s stack is a table.
unsafe fn table_string(
    state: *mut ffi::lua_State,
    name: &std::ffi::CStr,
) -> Result<Option<String>, LuaError> {
    // SAFETY: as the caller promises.
    unsafe {
        ffi::lua_getfield(state, -1, name.as_ptr());
        let value = match ffi::lua_type(state, -1) {
            LUA_TNIL => None,
            LUA_TSTRING => Some(to_string(state, -1)),
            LUA_TFUNCTION => unreachable!(
                "the installed quest.lua (just check-data) has no functions for C to call"
            ),
            _ => {
                ffi::lua_settop(state, -2);
                return Err(LuaError::Runtime("get_table_str_opt: no string".to_owned()));
            }
        };
        ffi::lua_settop(state, -2);
        Ok(value)
    }
}

/// The string at `index` of `state`'s stack.
///
/// # Safety
///
/// `index` holds a string or a number.
unsafe fn to_string(state: *mut ffi::lua_State, index: i32) -> String {
    // SAFETY: as the caller promises.
    unsafe {
        let mut length = 0;
        let text = ffi::lua_tolstring(state, index, &mut length);
        String::from_utf8_lossy(std::slice::from_raw_parts(text.cast::<u8>(), length)).into_owned()
    }
}

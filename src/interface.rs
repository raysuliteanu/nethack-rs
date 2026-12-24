// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from decl.h. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2007.
// NetHack may be freely redistributed.  See license for details.

//! How the game talks to the player: the window ports and the terminal,
//! messages, the status lines, menus, picking a position, key bindings, colors
//! and the dumplog.

pub(crate) mod colors;
pub(crate) mod dump_log;
pub(crate) mod key_bindings;
pub(crate) mod menu_styles;
pub(crate) mod message;
pub(crate) mod pick_position;
pub(crate) mod status_line;
pub(crate) mod terminal;
pub mod window;
pub(crate) mod window_helpers;

/// What the game keeps for talking to the player beside the window port: the
/// ids of its windows, the hooks the program sets, the message and status line
/// state, the window inventory picks use, the position picker's state and the
/// dumplog being written.
pub struct Interface {
    /// The ids of the game's windows.
    /// C: WIN_MESSAGE, WIN_STATUS, WIN_MAP, WIN_INVEN
    pub(crate) windows: crate::game::GameWindows,
    /// Called each time the game is about to read a key, and again while
    /// the window port's input has ended inside a prompt; the hook may give
    /// the port more input or end the process (ADR 0011).
    pub input_hook: Option<crate::game::InputHook>,
    /// `input_hook` is being called because the window port's input ended
    /// inside a prompt.
    pub prompt_waits: bool,
    /// Called when the game is over, after the last of its output; the hook
    /// is to end the process, as C exits there (ADR 0011); if it returns,
    /// the game panics.
    pub end_hook: Option<crate::game::EndHook>,
    /// The dumplog being written, once the game has ended.
    pub(crate) dump_log: Option<crate::interface::dump_log::DumpLog>,
    /// The message state (`pline.c`).
    pub(crate) message_state: crate::interface::message::MessageState,
    /// The status lines' state (`botl.c`).
    pub(crate) status_lines: Box<crate::interface::status_line::StatusLines>,
    /// The menu window inventory picks use.
    /// C: gc.cached_pickinv_win
    pub(crate) cached_pick_inventory_window: crate::interface::window::WindowId,
    /// `getpos.c`'s state.
    pub(crate) position_picker: crate::interface::pick_position::PositionPickerState,
    /// Called each time the game has written a save file or a bones file,
    /// with the description of what the file holds.
    pub saved_file_hook: Option<crate::game::SavedFileHook>,
}

impl Default for Interface {
    fn default() -> Self {
        Self {
            windows: crate::game::GameWindows::default(),
            input_hook: None,
            prompt_waits: false,
            end_hook: None,
            dump_log: None,
            message_state: Default::default(),
            status_lines: Box::default(),
            cached_pick_inventory_window: crate::interface::window::WindowId::ERROR,
            position_picker: Default::default(),
            saved_file_hook: None,
        }
    }
}

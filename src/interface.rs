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

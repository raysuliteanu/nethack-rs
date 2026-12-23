//! How the game talks to the player: the window ports and the terminal,
//! messages, the status lines, menus, picking a position, key bindings, colors
//! and the dumplog.

pub mod colors;
pub mod dump_log;
pub mod key_bindings;
pub(crate) mod menu_styles;
pub mod message;
pub mod pick_position;
pub mod status_line;
pub mod terminal;
pub mod window;
pub mod window_helpers;

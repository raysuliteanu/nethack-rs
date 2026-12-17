//! The core's window helpers (`windows.c`): menu lines, and text with
//! encoded glyphs. The window port interface itself is in `window.rs`.
//!
//! C: windows.c

use crate::display::NO_GLYPH;
use crate::game::Game;
use crate::window::{TextAttribute, WindowId};

/// C: PICK_NONE, PICK_ONE
pub const PICK_NONE: i32 = 0;
pub const PICK_ONE: i32 = 1;
/// C: PICK_ANY
pub const PICK_ANY: i32 = 2;

/// C: MENU_BEHAVE_STANDARD
pub const MENU_BEHAVE_STANDARD: u64 = 0;
/// C: NO_COLOR
pub const NO_COLOR: i32 = 8;
/// C: MENU_ITEMFLAGS_NONE, MENU_ITEMFLAGS_SKIPMENUCOLORS
pub const MENU_ITEMFLAGS_NONE: u32 = 0;
const MENU_ITEMFLAGS_SKIPMENUCOLORS: u32 = 4;

/// Each hex digit in both cases.
/// C: hexdd[]
const HEXDD: &[u8] = b"00112233445566778899aAbBcCdDeEfF";

impl Game {
    /// Text that stands for `glyph` in a message, for [`Game::put_mixed`].
    /// C: windows.c:encglyph()
    pub fn encode_glyph(&self, glyph: i32) -> String {
        format!(
            "\\G{:04X}{:04X}",
            self.action_context.random_encoding, glyph
        )
    }

    /// Reads the glyph after "\G" in `s`: how many hex digits it read
    /// (0 if the game's code does not match) and the glyph.
    /// C: windows.c:decode_glyph()
    pub(crate) fn decode_glyph(&self, s: &[u8]) -> (usize, i32) {
        let hex = |c: u8| HEXDD.iter().position(|&d| d == c).map(|p| (p / 2) as i32);
        let mut return_value = 0;
        let mut random_check = 0;
        let mut i = 0;
        while i < s.len() && i < 4 {
            let Some(d) = hex(s[i]) else { break };
            return_value += 1;
            random_check = random_check * 16 + d;
            i += 1;
        }
        if random_check != self.action_context.random_encoding {
            return (0, 0);
        }
        let mut glyph = 0;
        let mut j = 0;
        while i < s.len() && j < 4 {
            let Some(d) = hex(s[i]) else { break };
            return_value += 1;
            glyph = glyph * 16 + d;
            i += 1;
            j += 1;
        }
        (return_value, glyph)
    }

    /// `s` with each encoded glyph replaced by its map symbol (the default
    /// symbol set's).
    /// C: windows.c:decode_mixed()
    pub fn decode_mixed(&self, s: &str) -> String {
        let s = s.as_bytes();
        let mut out = Vec::with_capacity(s.len());
        let mut i = 0;
        while i < s.len() {
            if s[i] == b'\\' {
                let save = i;
                i += 1;
                match s.get(i) {
                    Some(b'G') => {
                        let (digit_count, glyph_value) = self.decode_glyph(&s[i + 1..]);
                        if digit_count != 0 {
                            i += digit_count + 1;
                            let info = self.glyph_info(0, 0, glyph_value, 0);
                            out.push(
                                self.symbols.shown_symbols[info.glyph_map.symbol_index as usize],
                            );
                            continue;
                        }
                        // A possible forgery: leave it as it is.
                        i = save;
                    }
                    Some(b'\\') => {}
                    None => i = save,
                    Some(_) => {}
                }
            }
            out.push(s[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    /// Shows text that may hold encoded glyphs in window `win`.
    /// C: windows.c:genl_putmixed()
    pub fn put_mixed(&mut self, win: WindowId, attribute: TextAttribute, s: &str) {
        let text = self.decode_mixed(s);
        self.window.put_string(win, attribute, &text);
    }

    /// Adds a heading line to menu `win`.
    /// C: windows.c:add_menu_heading()
    pub fn add_menu_heading(&mut self, win: WindowId, text: &str) {
        let (mut attribute, mut color) = (
            self.instance_flags.menu_headings.attribute,
            self.instance_flags.menu_headings.color,
        );
        if self.program_state.game_over {
            attribute = TextAttribute::NONE.0;
            color = NO_COLOR;
        }
        self.add_menu(
            win,
            NO_GLYPH,
            0,
            0,
            attribute,
            color,
            text,
            MENU_ITEMFLAGS_SKIPMENUCOLORS,
            false,
        );
    }

    /// Adds a line of text to menu `win`.
    /// C: windows.c:add_menu_str()
    pub fn add_menu_text(&mut self, win: WindowId, text: &str) {
        self.add_menu(
            win,
            NO_GLYPH,
            0,
            0,
            TextAttribute::NONE.0,
            NO_COLOR,
            text,
            MENU_ITEMFLAGS_NONE,
            false,
        );
    }

    /// Adds an item to menu `win`, which the player can pick if it is
    /// `selectable` (C gives it a nonzero identifier). The `menucolors` option's patterns
    /// are not ported, and it is off by default.
    /// C: windows.c:add_menu()
    #[allow(clippy::too_many_arguments)]
    pub fn add_menu(
        &mut self,
        win: WindowId,
        glyph: i32,
        accelerator: u8,
        group: u8,
        attribute: i32,
        color: i32,
        text: &str,
        item_flags: u32,
        selectable: bool,
    ) {
        assert!(
            !self.instance_flags.use_menu_color,
            "the menucolors option is not ported yet"
        );
        let item_flags = item_flags & !MENU_ITEMFLAGS_SKIPMENUCOLORS;
        self.window.add_menu(
            win,
            glyph,
            accelerator,
            group,
            attribute,
            color,
            text,
            item_flags,
            selectable,
        );
    }
}

/// The longest question.
/// C: QBUFSZ
pub const QBUFSZ: usize = 128;
/// Already picked.
/// C: MENU_ITEMFLAGS_SELECTED
pub const MENU_ITEMFLAGS_SELECTED: u32 = 1;
/// C: MENU_ITEMFLAGS_SKIPINVERT
pub const MENU_ITEMFLAGS_SKIPINVERT: u32 = 2;

/// How key `c` reads in the dumplog after a question.
/// C: cmd.c:key2txt()
pub fn key_text(c: u8) -> String {
    match c {
        b' ' => "<space>".to_owned(),
        0x1b => "<esc>".to_owned(),
        b'\n' => "<enter>".to_owned(),
        0x7f => "<del>".to_owned(),
        _ => crate::command::visible_control(c),
    }
}

impl Game {
    /// Asks the window port with `ask` until it has an answer. When its input
    /// ends inside the prompt, the driver's hook ends the run (ADR 0011) or
    /// gives more input.
    pub(crate) fn ask_window<T>(
        &mut self,
        mut ask: impl FnMut(&mut dyn crate::window::WindowPort) -> Result<T, crate::window::InputEnded>,
    ) -> T {
        // A driver that gives no input must not hang the game.
        const TRIES: usize = 10_000;
        for _ in 0..TRIES {
            if let Ok(answer) = ask(&mut *self.window) {
                return answer;
            }
            if let Some(mut hook) = self.input_hook.take() {
                self.prompt_waits = true;
                hook(self);
                self.prompt_waits = false;
                self.input_hook = Some(hook);
            } else {
                break;
            }
        }
        panic!("the input ended inside a prompt");
    }

    /// Asks `query` for a line of text. C first takes queued keys (for
    /// Lua, Phase 11); the status line is not redrawn
    /// meanwhile.
    /// C: windows.c:getlin()
    pub fn ask_line(&mut self, query: &str) -> String {
        // A queue of keys answers, up to a newline or something else; but any
        // question takes a queued command out of the queue (UB-061,
        // bug-compatible with C).
        let mut queued: Option<Vec<u8>> = None;
        while let Some(crate::command::QueuedCommand::Key(key)) = self.pop_queued_command() {
            let line = queued.get_or_insert_default();
            if key == b'\n' {
                break;
            }
            line.push(key);
        }
        if let Some(line) = queued {
            let line = String::from_utf8_lossy(&line).into_owned();
            self.print_message(&format!("{query} {line}"));
            return line;
        }
        self.program_state.in_get_line = true;
        let old = self.status_lines.disabled;
        self.status_lines.disabled = true;
        let s = self.ask_window(|window| window.get_line(query));
        self.status_lines.disabled = old;
        self.program_state.in_get_line = false;
        s
    }

    /// Asks the player to pick from menu `window` (C `PICK_*` mode
    /// `how`), with the status line held back meanwhile: the items picked,
    /// in menu order, or `None` (C -1) if the menu was cancelled.
    /// C: windows.c:select_menu()
    pub fn select_menu(
        &mut self,
        window: WindowId,
        how: i32,
    ) -> Option<Vec<crate::window::MenuPick>> {
        let old = self.status_lines.disabled;
        self.status_lines.disabled = true;
        let n = self.ask_window(|port| port.select_menu(window, how));
        self.status_lines.disabled = old;
        n
    }

    /// Asks `query` with single-key answers `choices` (default `fallback`): the
    /// answer, or ESC. With `queue_answer`, a queued key answers, and the
    /// answer is kept for `^A`. C can ask through a menu with the `query_menu` option (off
    /// by default); the dumplog keeps the question and answer.
    /// C: cmd.c:yn_function()
    pub fn ask_yes_no(
        &mut self,
        query: &str,
        choices: &str,
        fallback: u8,
        queue_answer: bool,
    ) -> u8 {
        self.instance_flags.last_msg = crate::message::PLNMSG_UNKNOWN;
        let index = self.message_state.saved_message_index;
        let query = if query.len() >= QBUFSZ {
            self.log_trouble("Query truncated: ", query);
            format!("{}...", &query[..QBUFSZ - 1 - 3])
        } else {
            query.to_owned()
        };
        assert!(
            !self.instance_flags.query_menu,
            "the query_menu option is not ported yet"
        );
        let queued = if queue_answer {
            self.pop_queued_command()
        } else {
            None
        };
        let mut result = match queued {
            Some(crate::command::QueuedCommand::Key(key)) => key,
            None | Some(crate::command::QueuedCommand::UserInput) => {
                let result = self.ask_window(|window| window.ask_yes_no(&query, choices, fallback));
                if queue_answer {
                    self.loop_state
                        .repeat_queue
                        .push_back(crate::command::QueuedCommand::Key(result));
                }
                result
            }
            Some(_) => {
                self.loop_state.canned_queue.clear();
                0x1b
            }
        };
        if index == self.message_state.saved_message_index {
            let s = format!("{query} {}", key_text(result));
            self.dumplog_message(&s);
        }
        if !choices.is_empty() && result != 0 && !choices.as_bytes().contains(&result) {
            let default_answer = if fallback != 0 { fallback } else { 0x1b };
            self.impossible(&format!(
                "yn_function() returned '{}'; using '{}' instead",
                crate::command::visible_control(result),
                crate::command::visible_control(default_answer)
            ));
            result = default_answer;
        }
        result
    }

    /// The window ports' `message_menu` fallback: shows `message`.
    /// C: windows.c:genl_message_menu()
    pub fn generic_message_menu(&mut self, _let: u8, _how: i32, message: &str) -> u8 {
        self.print_message(message);
        0
    }

    /// The `put_message_history` fallback: shows a message that is not being
    /// restored.
    /// C: windows.c:genl_putmsghistory()
    pub fn generic_put_message_history(&mut self, msg: &str, is_restoring: bool) {
        if !is_restoring {
            self.print_message(msg);
        }
    }

    /// The map symbol `glyph` shows.
    /// C: windows.c:glyph2ttychar()
    pub fn glyph_tty_char(&self, glyph: i32) -> u8 {
        self.glyph_info(0, 0, glyph, 0).tty_char
    }

    /// The symbol index `glyph` shows.
    /// C: windows.c:glyph2symidx()
    pub fn glyph_symbol_index(&self, glyph: i32) -> u16 {
        self.glyph_info(0, 0, glyph, 0).glyph_map.symbol_index
    }

    /// If `s` starts with an encoded glyph, how it is drawn and the rest
    /// of `s`; else `s` unchanged.
    /// C: windows.c:mixed_to_glyphinfo()
    pub fn mixed_to_glyph_info<'s>(
        &self,
        s: &'s str,
    ) -> (Option<crate::display::GlyphInfo>, &'s str) {
        if let Some(rest) = s.strip_prefix("\\G") {
            let (digit_count, glyph_value) = self.decode_glyph(rest.as_bytes());
            if digit_count != 0 {
                return (
                    Some(self.glyph_info(0, 0, glyph_value, 0)),
                    &rest[digit_count..],
                );
            }
        }
        (None, s)
    }

    /// Whether a menu item may be inverted (selected by a group key):
    /// one flagged to skip it only by the `menuinvertmode` option.
    /// C: windows.c:menuitem_invert_test()
    pub fn menu_item_invert_test(&self, _mode: i32, item_flags: u32, is_selected: bool) -> bool {
        if item_flags & MENU_ITEMFLAGS_SKIPINVERT == 0 {
            return true;
        }
        match self.instance_flags.menuinvertmode {
            2 => false,
            1 => is_selected,
            _ => true,
        }
    }
}

/// The `preference_update` fallback: nothing to update.
/// C: windows.c:genl_preference_update()
pub fn generic_preference_update(_preference: &str) {}

/// The `get_message_history` fallback: no history to save.
/// C: windows.c:genl_getmsghistory()
pub fn generic_get_message_history(_init: bool) -> Option<String> {
    None
}

/// The `wait_synch` default: nothing to wait for.
/// C: windows.c:def_wait_synch()
pub fn default_wait_sync() {}

/// The `can_suspend` answers of ports that cannot and can suspend.
/// C: windows.c:genl_can_suspend_no()
pub fn generic_can_suspend_no() -> bool {
    false
}

/// C: windows.c:genl_can_suspend_yes()
pub fn generic_can_suspend_yes() -> bool {
    true
}

/// Whether the window port shows color `color`: the ported ports
/// (headless and the shim) have all sixteen, so with the `color`
/// option on, every color but those past `CLR_MAX`.
/// C: windows.c:has_color()
pub fn has_color(use_color: bool, color: i32) -> bool {
    use_color && (0..16).contains(&color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ask_yes_no_takes_the_ports_answer_and_logs_it() {
        let mut game = Game::new(1, 1);
        game.window = Box::new(crate::window::HeadlessWindowPort::new());
        game.instance_flags.window_initialized = true;
        assert_eq!(game.ask_yes_no("Really quit?", "yn", b'n', false), b'n');
        assert_eq!(
            game.message_state.saved_messages[0].as_deref(),
            Some("Really quit? n")
        );
        // An answer outside the choices falls back to the default.
        assert_eq!(game.ask_yes_no("Pick?", "ab", b'z', false), b'z');
        assert!(game.ask_line("Call it:").is_empty());
        assert!(!game.status_lines.disabled && !game.program_state.in_get_line);
    }

    #[test]
    fn mixed_text_starts_with_a_glyph_or_not() {
        let mut game = Game::new(1, 1);
        game.reset_glyph_map(crate::display::GlyphMapTrigger::NewGame);
        game.action_context.random_encoding = 7;
        let encoded = format!(
            "{}:42",
            game.encode_glyph(crate::tables::ids::GLYPH_MON_OFF)
        );
        let (info, rest) = game.mixed_to_glyph_info(&encoded);
        assert_eq!(info.map(|g| g.tty_char), Some(b'a'));
        assert_eq!(rest, ":42");
        assert_eq!(game.mixed_to_glyph_info("plain").1, "plain");
    }

    #[test]
    fn decode_mixed_replaces_glyphs_with_the_right_code_only() {
        let mut game = Game::new(1, 1);
        game.reset_glyph_map(crate::display::GlyphMapTrigger::NewGame);
        game.action_context.random_encoding = 0x1234;
        let hero = crate::tables::ids::GLYPH_MON_OFF; // a giant ant
        let encoded = game.encode_glyph(hero);
        assert_eq!(game.decode_mixed(&format!("{encoded}  x")), "a  x");
        // A wrong code is left as it is.
        assert_eq!(game.decode_mixed("\\G00000001y"), "\\G00000001y");
        // An escaped backslash becomes one; a trailing one stays.
        assert_eq!(game.decode_mixed("a\\\\b\\"), "a\\b\\");
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from windows.c, cmd.c, utf8map.c and topl.c.
// The Git history records each change and its date.
//
// Copyright (c) D. Cohrs, 1993.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Michael Allison, 2021.
// Copyright (c) Michael Allison, 2009.
// NetHack may be freely redistributed.  See license for details.

//! The core's window helpers (`windows.c`): menu lines, and text with
//! encoded glyphs. The window port interface itself is in `window.rs`.
//!
//! C: windows.c
//! C: cmd.c

use crate::display::symbols::SymbolHandling;
use crate::display::{GlyphInfo, NO_GLYPH};
use crate::game::{Context, Game, Options};
use crate::interface::message::{OVERRIDE_MSGTYPE, SUPPRESS_HISTORY};
use crate::interface::window::{PortSettings, Redraw, TextAttribute, WindowId, WindowKind};

/// C: PICK_NONE, PICK_ONE
pub const PICK_NONE: i32 = 0;
pub const PICK_ONE: i32 = 1;
/// C: PICK_ANY
pub const PICK_ANY: i32 = 2;

/// C: MENU_BEHAVE_STANDARD
pub(crate) const MENU_BEHAVE_STANDARD: u64 = 0;
/// C: NO_COLOR
pub const NO_COLOR: i32 = 8;
/// C: MENU_ITEMFLAGS_NONE, MENU_ITEMFLAGS_SKIPMENUCOLORS
pub(crate) const MENU_ITEMFLAGS_NONE: u32 = 0;
const MENU_ITEMFLAGS_SKIPMENUCOLORS: u32 = 4;

/// Each hex digit in both cases.
/// C: hexdd[]
const HEXDD: &[u8] = b"00112233445566778899aAbBcCdDeEfF";

/// A line of a menu that asks for a choice.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MenuChoice<'a> {
    /// The key that picks it, or 0 for one that the window port gives it.
    pub(crate) key: u8,
    pub(crate) group: u8,
    pub(crate) text: &'a str,
    pub(crate) attribute: i32,
    /// Picked already.
    pub(crate) selected: bool,
    pub(crate) selectable: bool,
    pub(crate) heading: bool,
    /// More `MENU_ITEMFLAGS_*`.
    pub(crate) flags: u32,
}

impl<'a> MenuChoice<'a> {
    /// A line that the player can pick.
    pub(crate) fn new(key: u8, text: &'a str) -> Self {
        Self {
            key,
            group: 0,
            text,
            attribute: TextAttribute::NONE.0,
            selected: false,
            selectable: true,
            heading: false,
            flags: MENU_ITEMFLAGS_NONE,
        }
    }

    /// A line that only says something.
    pub(crate) fn text(text: &'a str) -> Self {
        Self {
            selectable: false,
            ..Self::new(0, text)
        }
    }

    pub(crate) fn heading(text: &'a str) -> Self {
        Self {
            heading: true,
            ..Self::text(text)
        }
    }
}

impl Game {
    /// `s` with each encoded glyph replaced by its map symbol (the default
    /// symbol set's).
    /// C: windows.c:decode_mixed()
    pub(crate) fn decode_mixed(&self, s: &str) -> String {
        String::from_utf8_lossy(&self.decode_symbols(s)).into_owned()
    }

    /// As `decode_mixed()`, with the symbols as the bytes that the map shows.
    /// C: windows.c:decode_mixed()
    fn decode_symbols(&self, s: &str) -> Vec<u8> {
        let set = self.display.symbols.current_graphics;
        let is_utf8 = self.display.symbols.sets[set as usize].handling == SymbolHandling::Utf8;
        let s = s.as_bytes();
        let mut out = Vec::with_capacity(s.len());
        let mut i = 0;
        while i < s.len() {
            if s[i] == b'\\' {
                let save = i;
                i += 1;
                match s.get(i) {
                    Some(b'G') => {
                        let (digit_count, glyph_value) = self.context.decode_glyph(&s[i + 1..]);
                        if digit_count != 0 {
                            i += digit_count + 1;
                            let info = self.glyph_info(0, 0, glyph_value, 0);
                            match info.glyph_map.character {
                                Some(character) if is_utf8 => {
                                    out.extend(character.encode_utf8(&mut [0; 4]).bytes());
                                }
                                _ => out.push(
                                    self.display.symbols.shown_symbols
                                        [info.glyph_map.symbol_index as usize],
                                ),
                            }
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
        out
    }

    /// Shows text that may hold encoded glyphs in window `win`.
    /// C: windows.c:genl_putmixed()
    /// C: utf8map.c:mixed_to_utf8()
    pub(crate) fn put_mixed(&mut self, win: WindowId, attribute: TextAttribute, s: &str) {
        let text = self.decode_symbols(s);
        self.window.put_symbols(win, attribute, &text);
    }

    /// Tells a port that asks its own questions what it has to know now.
    pub(crate) fn tell_port_settings(&mut self) {
        if !self.window.asks_itself() {
            return;
        }
        let set = self.display.symbols.current_graphics;
        let flags = &self.flags;
        let session = &self.options.instance_flags;
        let settings = PortSettings {
            standout: flags.standout,
            cbreak: true,
            silent: flags.silent,
            naps: flags.nap,
            pads: flags.null,
            message_history: session.message_history as i32,
            message_history_style: session.previous_message_window as u8,
            status_lines: session.wc2_statuslines,
            menu_overlay: session.menu_overlay,
            menu_object_symbols: session.menu_object_symbols,
            use_menu_glyphs: session.use_menu_glyphs,
            menu_invert_mode: session.menuinvertmode,
            use_color: session.wc_color,
            use_inverse: session.wc_inverse,
            dark_gray: session.wc2_darkgray,
            highlights_pets: session.wc_hilite_pet,
            pet_attribute: session.wc2_petattr,
            highlights_piles: session.hilite_pile,
            marks_females: self.options.wizard_mode && session.wizmgender,
            eight_bit: session.wc_eight_bit_input,
            handling: self.display.symbols.sets[set as usize].handling,
            num_pad: self.options.key_bindings.num_pad,
            highlights_status: session.highlight_delta != 0,
            shows_hit_point_bar: session.wc2_hitpointbar,
            is_hero_dying: self.hero.hit_points_are_critical(true),
            gold_symbol: self.glyph_tty_char(
                nethack_data::tables::ids::GLYPH_OBJ_OFF
                    + nethack_data::tables::ids::GOLD_PIECE.0 as i32,
            ),
            in_role_selection: self.program.state.in_role_selection,
            hero_position: (self.hero.position.x != 0)
                .then_some((self.hero.position.x, self.hero.position.y)),
            command_prompt: key_text(
                self.options
                    .key_bindings
                    .command_by_function(crate::command::command_function("#")),
            ),
            data_directory: self.program.data_dir.clone(),
        };
        self.window.update_settings(&settings);
    }

    /// Draws again what the window port asks for.
    pub(crate) fn redraw_for_port(&mut self) {
        match self.window.take_redraw() {
            Redraw::None => {}
            Redraw::StatusLater => self.display.state.redraw_status = true,
            Redraw::Status => {
                self.display.state.redraw_status = true;
                // C's bot() waits for the hero too.
                if self.interface.status_lines.initialized && self.hero.position.x != 0 {
                    self.update_status_lines();
                }
            }
            Redraw::Map => self.redraw_map(true),
            Redraw::Screen => {
                self.redraw_screen();
                self.flush_screen(true);
                // Clearing the screen asked for the status lines, which came with
                // this.
                self.window.take_redraw();
            }
        }
    }

    /// C macro: winprocs.h:destroy_nhwindow()
    pub(crate) fn destroy_window(&mut self, id: WindowId) {
        self.window.destroy_window(id);
        self.redraw_for_port();
    }

    /// C macro: winprocs.h:clear_nhwindow()
    pub(crate) fn clear_window(&mut self, id: WindowId) {
        self.window.clear_window(id);
        self.redraw_for_port();
    }

    /// Keeps (`x`, `y`) of the map in view.
    /// C macro: winprocs.h:cliparound()
    pub(crate) fn bring_into_view(&mut self, x: i16, y: i16) {
        self.window.bring_into_view(x, y);
        self.redraw_for_port();
    }

    /// Shows the game's text file `name`.
    /// C macro: winprocs.h:display_file()
    pub(crate) fn show_file(&mut self, name: &str) {
        self.tell_port_settings();
        self.window.show_file(name);
        self.redraw_for_port();
    }

    /// Shows a question on the message line, for a port that reads the answer
    /// there.
    fn show_prompt(&mut self, prompt: &str) {
        if self.window.asks_itself() {
            self.tell_port_settings();
            self.window.begin_prompt();
            self.custom_message(OVERRIDE_MSGTYPE | SUPPRESS_HISTORY, prompt);
        }
    }

    /// Reads the name of an extended command.
    /// C macro: winprocs.h:get_ext_cmd()
    /// C: cmd.c:extcmd_initiator()
    pub(crate) fn ask_extended_command(&mut self) -> Option<String> {
        if self.window.asks_itself() && self.options.instance_flags.extmenu {
            return self.extended_command_menu();
        }
        if self.window.asks_itself() {
            let commands = self.options.known_extended_commands();
            self.window.set_extended_commands(commands);
            let key = self
                .options
                .key_bindings
                .command_by_function(crate::command::command_function("#"));
            self.show_prompt(&format!("{} ", key_text(key)));
        }
        self.ask_window(|window| window.get_extended_command())
    }

    /// Adds a heading line to menu `win`.
    /// C: windows.c:add_menu_heading()
    pub(crate) fn add_menu_heading(&mut self, win: WindowId, text: &str) {
        let (mut attribute, mut color) = (
            self.options.instance_flags.menu_headings.attribute,
            self.options.instance_flags.menu_headings.color,
        );
        if self.program.state.game_over {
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

    /// Makes a menu of `choices`, with `prompt` at its end.
    pub(super) fn build_choice_menu(
        &mut self,
        choices: &[MenuChoice<'_>],
        prompt: &str,
    ) -> WindowId {
        let window = self.window.create_window(WindowKind::Menu);
        self.fill_choice_menu(window, choices, Some(prompt));
        window
    }

    /// Puts `choices` in menu `window`.
    pub(crate) fn fill_choice_menu(
        &mut self,
        window: WindowId,
        choices: &[MenuChoice<'_>],
        prompt: Option<&str>,
    ) {
        self.window.start_menu(window, MENU_BEHAVE_STANDARD);
        for choice in choices {
            if choice.heading {
                self.add_menu_heading(window, choice.text);
                continue;
            }
            let selected = if choice.selected {
                MENU_ITEMFLAGS_SELECTED
            } else {
                MENU_ITEMFLAGS_NONE
            };
            self.add_menu(
                window,
                NO_GLYPH,
                choice.key,
                choice.group,
                choice.attribute,
                NO_COLOR,
                choice.text,
                choice.flags | selected,
                choice.selectable,
            );
        }
        self.window.end_menu(window, prompt);
    }

    /// Asks which of `choices` the player picks: their places, or `None` if
    /// the player gives up. The menu stays until the caller destroys it.
    pub(crate) fn open_choice_menu(
        &mut self,
        choices: &[MenuChoice<'_>],
        prompt: &str,
        how: i32,
    ) -> (WindowId, Option<Vec<usize>>) {
        let window = self.build_choice_menu(choices, prompt);
        let picks = self.select_menu(window, how);
        let places = picks.map(|picks| picks.iter().map(|pick| pick.line).collect());
        (window, places)
    }

    /// Asks which of `choices` the player picks: their places, or `None` if
    /// the player gives up.
    pub(crate) fn choose_from_menu(
        &mut self,
        choices: &[MenuChoice<'_>],
        prompt: &str,
        how: i32,
    ) -> Option<Vec<usize>> {
        let (window, picks) = self.open_choice_menu(choices, prompt, how);
        self.window.destroy_window(window);
        picks
    }

    /// Adds a line of text to menu `win`.
    /// C: windows.c:add_menu_str()
    pub(crate) fn add_menu_text(&mut self, win: WindowId, text: &str) {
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
    /// `selectable` (C gives it a nonzero identifier). The player's patterns
    /// for menu colors can change how it looks.
    /// C: windows.c:add_menu()
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn add_menu(
        &mut self,
        win: WindowId,
        glyph: i32,
        accelerator: u8,
        group: u8,
        mut attribute: i32,
        mut color: i32,
        text: &str,
        item_flags: u32,
        selectable: bool,
    ) {
        if self.options.instance_flags.use_menu_color
            && item_flags & MENU_ITEMFLAGS_SKIPMENUCOLORS == 0
            && let Some(style) = self.options.menu_line_style(text)
        {
            (attribute, color) = (style.attribute, style.color);
        }
        let item_flags = item_flags & !MENU_ITEMFLAGS_SKIPMENUCOLORS;
        let glyph = if glyph == NO_GLYPH {
            GlyphInfo {
                glyph,
                tty_char: b' ',
                glyph_map: Default::default(),
            }
        } else {
            self.glyph_info(0, 0, glyph, 0)
        };
        self.window.add_menu(
            win,
            &glyph,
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

impl Context {
    /// Text that stands for `glyph` in a message, for [`Game::put_mixed`].
    /// C: windows.c:encglyph()
    pub(crate) fn encode_glyph(&self, glyph: i32) -> String {
        format!("\\G{:04X}{:04X}", self.action.random_encoding, glyph)
    }

    /// Reads the glyph after "\G" in `s`: how many hex digits it read
    /// (0 if the game's code does not match) and the glyph.
    /// C: windows.c:decode_glyph()
    fn decode_glyph(&self, s: &[u8]) -> (usize, i32) {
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
        if random_check != self.action.random_encoding {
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
        // The glyph comes from the player's text: one past the glyphs is
        // shown as the text itself.
        if !(0..nethack_data::tables::ids::MAX_GLYPH).contains(&glyph) {
            return (0, glyph);
        }
        (return_value, glyph)
    }
}

/// The longest question.
/// C: QBUFSZ
pub(crate) const QBUFSZ: usize = 128;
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
    /// ends inside the prompt, the input hook ends the run (ADR 0011) or
    /// gives more input.
    fn ask_window<T>(
        &mut self,
        mut ask: impl FnMut(
            &mut dyn crate::interface::window::WindowPort,
        ) -> Result<T, crate::interface::window::InputEnded>,
    ) -> T {
        // A hook that gives no input must not hang the game.
        const TRIES: usize = 10_000;
        for _ in 0..TRIES {
            if let Ok(answer) = ask(&mut *self.window) {
                return answer;
            }
            if let Some(mut hook) = self.interface.input_hook.take() {
                self.interface.prompt_waits = true;
                hook(self);
                self.interface.prompt_waits = false;
                self.interface.input_hook = Some(hook);
            } else {
                break;
            }
        }
        unreachable!(
            "the input ended inside a prompt: a session's input hook or script gives every answer \
             (ADR 0011)"
        );
    }

    /// Asks a question with a few known answers with a menu, if option
    /// `query_menu` is on.
    /// C: cmd.c:yn_function_menu()
    /// C: cmd.c:yn_func_menu_opt()
    /// C: cmd.c:yn_menuable_resp()
    fn ask_with_menu(&mut self, query: &str, choices: &str, default: u8) -> Option<u8> {
        if !self.options.instance_flags.query_menu
            || !self.options.instance_flags.window_initialized
        {
            return None;
        }
        let answers: &[(u8, &str)] = match choices {
            "yn" => &[(b'y', "Yes"), (b'n', "No")],
            "ynq" => &[(b'y', "Yes"), (b'n', "No"), (b'q', "Quit")],
            "ynaq" => &[(b'y', "Yes"), (b'n', "No"), (b'a', "All"), (b'q', "Quit")],
            "rl" => &[(b'r', "Right"), (b'l', "Left")],
            "hsq" => &[(b'h', "Hide"), (b's', "Spin a web"), (b'q', "Quit")],
            _ => return None,
        };
        let window = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(window, MENU_BEHAVE_STANDARD);
        for &(key, text) in answers {
            let flags = if key == default {
                MENU_ITEMFLAGS_SELECTED
            } else {
                MENU_ITEMFLAGS_NONE
            };
            self.add_choice(window, key, text, flags);
        }
        self.window.end_menu(window, Some(query));
        let picks = self.select_menu(window, PICK_ONE).unwrap_or_default();
        self.window.destroy_window(window);
        // The default may come along with what the player picked.
        let mut keys = picks.iter().map(|pick| answers[pick.line].0);
        let answer = keys.find(|&key| key != default).unwrap_or(default);
        self.print_message(&format!("{query} {}", key_text(answer)));
        let messages = self.interface.windows.message;
        self.window.clear_window(messages);
        Some(answer)
    }

    /// Asks `query` for a line of text, or takes it from queued keys; the
    /// status line is not redrawn meanwhile.
    /// C: windows.c:getlin()
    pub(crate) fn ask_line(&mut self, query: &str) -> String {
        // A queue of keys answers, up to a newline or something else; but any
        // question takes a queued command out of the queue (UB-061,
        // bug-compatible with C).
        let mut queued: Option<Vec<u8>> = None;
        while let Some(crate::command::QueuedCommand::Key(key)) = self.context.pop_queued_command()
        {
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
        self.program.state.in_get_line = true;
        let old = self.interface.status_lines.disabled;
        self.interface.status_lines.disabled = true;
        self.show_prompt(&format!("{query} "));
        let s = self.ask_window(|window| window.get_line(query));
        self.interface.status_lines.disabled = old;
        self.program.state.in_get_line = false;
        s
    }

    /// Asks the player to pick from menu `window` (C `PICK_*` mode
    /// `how`), with the status line held back meanwhile: the items picked,
    /// in menu order, or `None` (C -1) if the menu was cancelled.
    /// C: windows.c:select_menu()
    pub(crate) fn select_menu(
        &mut self,
        window: WindowId,
        how: i32,
    ) -> Option<Vec<crate::interface::window::MenuPick>> {
        let old = self.interface.status_lines.disabled;
        self.interface.status_lines.disabled = true;
        self.tell_port_settings();
        let n = self.ask_window(|port| port.select_menu(window, how));
        // As in C, the status lines wait while the screen is drawn again.
        self.redraw_for_port();
        self.interface.status_lines.disabled = old;
        n
    }

    /// Asks `query` with single-key answers `choices` (default `fallback`): the
    /// answer, or ESC. With `queue_answer`, a queued key answers, and the
    /// answer is kept for `^A`. C can ask through a menu with the `query_menu` option (off
    /// by default); the dumplog keeps the question and answer.
    /// C: cmd.c:yn_function()
    pub(crate) fn ask_yes_no(
        &mut self,
        query: &str,
        choices: &str,
        fallback: u8,
        queue_answer: bool,
    ) -> u8 {
        self.ask_for_key(query, choices, fallback, queue_answer, true)
    }

    /// As [`Self::ask_yes_no`], but without a menu even if option `query_menu`
    /// is on: C offers one only for its own copies of the usual choices, and
    /// some callers use others.
    /// C: cmd.c:yn_function()
    pub(crate) fn ask_yes_no_without_menu(
        &mut self,
        query: &str,
        choices: &str,
        fallback: u8,
    ) -> u8 {
        self.ask_for_key(query, choices, fallback, true, false)
    }

    /// C: cmd.c:yn_function()
    fn ask_for_key(
        &mut self,
        query: &str,
        choices: &str,
        fallback: u8,
        queue_answer: bool,
        may_use_menu: bool,
    ) -> u8 {
        self.options.instance_flags.last_msg = crate::interface::message::PLNMSG_UNKNOWN;
        let index = self.interface.message_state.saved_message_index;
        let query = if query.len() >= QBUFSZ {
            self.log_trouble("Query truncated: ", query);
            format!("{}...", &query[..QBUFSZ - 1 - 3])
        } else {
            query.to_owned()
        };
        let queued = if queue_answer {
            self.context.pop_queued_command()
        } else {
            None
        };
        let mut result = match queued {
            Some(crate::command::QueuedCommand::Key(key)) => key,
            None | Some(crate::command::QueuedCommand::UserInput) => {
                let menu = may_use_menu
                    .then(|| self.ask_with_menu(&query, choices, fallback))
                    .flatten();
                let result = match menu {
                    Some(result) => result,
                    None => {
                        self.show_prompt(&prompt_text(&query, choices, fallback));
                        self.ask_window(|window| window.ask_yes_no(&query, choices, fallback))
                    }
                };
                if queue_answer {
                    self.context
                        .loop_state
                        .repeat_queue
                        .push_back(crate::command::QueuedCommand::Key(result));
                }
                result
            }
            Some(_) => {
                self.context.loop_state.canned_queue.clear();
                0x1b
            }
        };
        if index == self.interface.message_state.saved_message_index {
            let s = format!("{query} {}", key_text(result));
            self.interface.dumplog_message(&s);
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
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn generic_message_menu(&mut self, _let: u8, _how: i32, message: &str) -> u8 {
        self.print_message(message);
        0
    }

    /// The `put_message_history` fallback: shows a message that is not being
    /// restored.
    /// C: windows.c:genl_putmsghistory()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn generic_put_message_history(&mut self, msg: &str, is_restoring: bool) {
        if !is_restoring {
            self.print_message(msg);
        }
    }

    /// The map symbol `glyph` shows.
    /// C: windows.c:glyph2ttychar()
    fn glyph_tty_char(&self, glyph: i32) -> u8 {
        self.glyph_info(0, 0, glyph, 0).tty_char
    }

    /// The symbol index `glyph` shows.
    /// C: windows.c:glyph2symidx()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn glyph_symbol_index(&self, glyph: i32) -> u16 {
        self.glyph_info(0, 0, glyph, 0).glyph_map.symbol_index
    }

    /// If `s` starts with an encoded glyph, how it is drawn and the rest
    /// of `s`; else `s` unchanged.
    /// C: windows.c:mixed_to_glyphinfo()
    #[cfg(test)]
    fn mixed_to_glyph_info<'s>(&self, s: &'s str) -> (Option<crate::display::GlyphInfo>, &'s str) {
        if let Some(rest) = s.strip_prefix("\\G") {
            let (digit_count, glyph_value) = self.context.decode_glyph(rest.as_bytes());
            if digit_count != 0 {
                return (
                    Some(self.glyph_info(0, 0, glyph_value, 0)),
                    &rest[digit_count..],
                );
            }
        }
        (None, s)
    }

    /// C macro: hack.h:y_n()
    pub(crate) fn ask_yes_or_no(&mut self, query: &str) -> u8 {
        self.ask_yes_no(query, "yn", b'n', true)
    }

    /// Asks a question, which the player has to answer in full if `careful`.
    /// C: cmd.c:paranoid_query()
    pub(crate) fn ask_carefully(&mut self, careful: bool, question: &str) -> bool {
        self.ask_or_quit(careful, question, false) == b'y'
    }

    /// Asks a question, which the player has to answer in full if option
    /// `paranoid_confirmation` has `bit`.
    /// C: cmd.c:paranoid_query()
    pub(crate) fn ask_if(
        &mut self,
        bit: crate::flags::ParanoidConfirmations,
        question: &str,
    ) -> bool {
        self.ask_carefully(self.flags.is_careful(bit), question)
    }
}

impl Options {
    /// Whether a menu item may be inverted (selected by a group key):
    /// one flagged to skip it only by the `menuinvertmode` option.
    /// C: windows.c:menuitem_invert_test()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn menu_item_invert_test(&self, _mode: i32, item_flags: u32, is_selected: bool) -> bool {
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
#[expect(dead_code, reason = "ported from C, not called yet")]
fn generic_preference_update(_preference: &str) {}

/// The `get_message_history` fallback: no history to save.
/// C: windows.c:genl_getmsghistory()
#[expect(dead_code, reason = "ported from C, not called yet")]
fn generic_get_message_history(_init: bool) -> Option<String> {
    None
}

/// The `wait_synch` default: nothing to wait for.
/// C: windows.c:def_wait_synch()
#[expect(dead_code, reason = "ported from C, not called yet")]
fn default_wait_sync() {}

/// The `can_suspend` answers of ports that cannot and can suspend.
/// C: windows.c:genl_can_suspend_no()
#[expect(dead_code, reason = "ported from C, not called yet")]
fn generic_can_suspend_no() -> bool {
    false
}

/// C: windows.c:genl_can_suspend_yes()
#[expect(dead_code, reason = "ported from C, not called yet")]
fn generic_can_suspend_yes() -> bool {
    true
}

/// Whether the window port shows color `color`: the ported ports
/// (headless and the shim) have all sixteen, so with the `color`
/// option on, every color but those past `CLR_MAX`.
/// C: windows.c:has_color()
#[expect(dead_code, reason = "ported from C, not called yet")]
fn has_color(use_color: bool, color: i32) -> bool {
    use_color && (0..16).contains(&color)
}

/// A question with the answers that it allows, except those after ESC, and the
/// default.
/// C: topl.c:tty_yn_function()
pub fn prompt_text(query: &str, choices: &str, default: u8) -> String {
    if choices.is_empty() {
        return format!("{query} ");
    }
    let shown = choices.split('\x1b').next().unwrap_or_default();
    let query = &query[..query.floor_char_boundary(QBUFSZ - 1)];
    let mut text = format!("{query} [{shown}] ");
    if default != 0 {
        text.push_str(&format!("({}) ", char::from(default)));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_answers_are_not_in_the_prompt() {
        assert_eq!(prompt_text("Really?", "yn", b'n'), "Really? [yn] (n) ");
        assert_eq!(prompt_text("See?", "ynq\x1ba", b'n'), "See? [ynq] (n) ");
        assert_eq!(prompt_text("What?", "", 0), "What? ");
    }

    /// C's tty_yn_function() in topl.c: the query is cut to QBUFSZ - 1
    /// characters, the answers after ESC are not shown, and no default shows
    /// none.
    #[test]
    fn long_questions_are_cut_and_hidden_answers_left_out() {
        let long = "q".repeat(200);
        assert_eq!(
            prompt_text(&long, "yn", b'y'),
            format!("{} [yn] (y) ", "q".repeat(QBUFSZ - 1))
        );
        assert_eq!(prompt_text("Pick?", "\x1bab", 0), "Pick? [] ");
        assert_eq!(prompt_text("Pick?", "abc", 0), "Pick? [abc] ");
    }

    /// C's key2txt() in cmd.c: names for space, ESC, newline and DEL, and
    /// visctrl() for the rest.
    #[test]
    fn keys_in_the_dumplog_have_names_or_visible_forms() {
        for (key, text) in [
            (b' ', "<space>"),
            (0x1b, "<esc>"),
            (b'\n', "<enter>"),
            (0x7f, "<del>"),
            (b'y', "y"),
            (0x01, "^A"),
            (b'\r', "^M"),
            (0xe1, "M-a"),
            (0xff, "M-^?"),
        ] {
            assert_eq!(key_text(key), text, "{key:#x}");
        }
    }

    #[test]
    fn ask_yes_no_takes_the_ports_answer_and_logs_it() {
        let mut game = Game::new(1, 1);
        game.window = Box::new(crate::interface::window::HeadlessWindowPort::new());
        game.options.instance_flags.window_initialized = true;
        assert_eq!(game.ask_yes_no("Really quit?", "yn", b'n', false), b'n');
        assert_eq!(
            game.interface.message_state.saved_messages[0].as_deref(),
            Some("Really quit? n")
        );
        // An answer outside the choices falls back to the default.
        assert_eq!(game.ask_yes_no("Pick?", "ab", b'z', false), b'z');
        assert!(game.ask_line("Call it:").is_empty());
        assert!(!game.interface.status_lines.disabled && !game.program.state.in_get_line);
    }

    #[test]
    fn mixed_text_starts_with_a_glyph_or_not() {
        let mut game = Game::new(1, 1);
        game.reset_glyph_map(crate::display::GlyphMapTrigger::NewGame);
        game.context.action.random_encoding = 7;
        let encoded = format!(
            "{}:42",
            game.context
                .encode_glyph(nethack_data::tables::ids::GLYPH_MON_OFF)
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
        game.context.action.random_encoding = 0x1234;
        let hero = nethack_data::tables::ids::GLYPH_MON_OFF; // a giant ant
        let encoded = game.context.encode_glyph(hero);
        assert_eq!(game.decode_mixed(&format!("{encoded}  x")), "a  x");
        // A wrong code is left as it is.
        assert_eq!(game.decode_mixed("\\G00000001y"), "\\G00000001y");
        // An escaped backslash becomes one; a trailing one stays.
        assert_eq!(game.decode_mixed("a\\\\b\\"), "a\\b\\");
    }
}

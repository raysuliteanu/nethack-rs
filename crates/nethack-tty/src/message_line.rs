// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from topl.c, getline.c, wintty.c and
// pline.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2009.
// Copyright (c) Michael Allison, 2006.
// Copyright (c) David Cohrs, 1991
// Copyright (c) Robert Patrick Rankin, 2018.
// NetHack may be freely redistributed.  See license for details.

//! The message line: messages, their history, and the questions asked there.
//! C: topl.c
//! C: getline.c

use super::{BASE, CTRL_P, ESC, Kind, MORE, QUIT_KEYS, TerminalWindowPort, TopLine};
use nethack_rs::dungeon::level::COLNO;
use nethack_rs::interface::window::TextAttribute;
use nethack_rs::interface::window_helpers::prompt_text;

/// The longest message.
/// C: TBUFSZ
const MESSAGE_SIZE: usize = 300;
/// The longest line that the player can type.
/// C: BUFSZ
const LINE_SIZE: usize = 256;

/// The history as it was when the game began to save it, or before the messages
/// of an older session went in front of it.
/// C: snapshot_mesgs
#[derive(Debug, Default)]
pub(super) struct HistoryCopy {
    messages: Option<Vec<Vec<u8>>>,
    next: usize,
    is_restoring: bool,
}

impl TerminalWindowPort {
    fn message_window(&self) -> usize {
        self.message.expect("there is a message window")
    }

    /// C: wintty.c:tty_putstr()
    pub(super) fn put_message(&mut self, id: usize, attribute: TextAttribute, text: &[u8]) {
        if attribute.0 & TextAttribute::URGENT.0 != 0 {
            // It is shown even if ESC stopped messages, and can't be skipped.
            if self.window(id).stopped {
                self.clear(id);
                self.window(id).stopped = false;
            }
            self.window(id).is_urgent = true;
        }
        if attribute.0 & TextAttribute::NOHISTORY.0 == 0 {
            self.add_message(text);
        } else {
            self.remember_message();
            self.show_message(text);
        }
        self.window(id).is_urgent = false;
    }

    /// Whether messages are not shown for now.
    fn skips_messages(&mut self) -> bool {
        let id = self.message_window();
        let window = self.window(id);
        window.stopped && !window.is_urgent
    }

    /// Shows `text` on a line of its own, without remembering it.
    /// C: topl.c:show_topl()
    fn show_message(&mut self, text: &[u8]) {
        let id = self.message_window();
        if self.skips_messages() {
            return;
        }
        self.window(id).stopped = false;
        self.window(id).is_urgent = false;
        if self.y != 0 && self.top_line == TopLine::Seen {
            self.clear(id);
        }
        let window = self.window(id);
        (window.x, window.y) = (0, 0);
        self.go_home();
        self.clear_line();
        self.add_to_top_line(text);
        if self.y != 0 && self.top_line != TopLine::Prompt {
            self.top_line = TopLine::Seen;
        }
    }

    /// Adds `text` to the message line if there is room, or else shows it next.
    /// C: topl.c:update_topl()
    fn add_message(&mut self, text: &[u8]) {
        let id = self.message_window();
        let mut skips = self.skips_messages();
        let is_death = text.starts_with(b"You die");
        let length = (text.len() + self.top_text.len() + 3) as i32;
        let has_room = length < (self.columns - MORE.len() as i32).min(MESSAGE_SIZE as i32);
        if (self.top_line == TopLine::Unseen || skips)
            && self.window(id).y == 0
            && has_room
            && !is_death
        {
            self.top_text.extend(b"  ");
            self.top_text.extend(text);
            self.window(id).x += 2;
            if !skips {
                self.add_to_top_line(text);
            }
            return;
        }
        if !skips {
            if self.top_line == TopLine::Unseen {
                self.ask_for_more();
            } else if self.window(id).y != 0 {
                let rows = self.window(id).y;
                self.uncover_corner(1, rows + 1, None);
                let window = self.window(id);
                (window.x, window.y) = (0, 0);
            }
        }
        self.remember_message();
        self.top_text = text[..text.len().min(MESSAGE_SIZE - 1)].to_vec();
        self.wrap_message();
        if is_death {
            self.window(id).stopped = false;
            skips = false;
        }
        if !skips {
            let text = self.top_text.clone();
            self.show_again(&text);
        }
    }

    /// Breaks the message at blanks, so that it fits the screen.
    /// C: topl.c:update_topl()
    fn wrap_message(&mut self) {
        let columns = self.columns as usize;
        let text = &mut self.top_text;
        let mut start = 0;
        while text.len() - start >= columns {
            let blanks = text[start + 1..start + columns]
                .iter()
                .rposition(|&c| c == b' ');
            let at = match blanks {
                Some(at) => start + 1 + at,
                // A very long word: try after it.
                None => match text[start..].iter().position(|&c| c == b' ') {
                    Some(at) => start + at,
                    None => break,
                },
            };
            text[at] = b'\n';
            start = at + 1;
        }
    }

    /// Writes `text` on the message line, and waits if it takes more than one.
    /// C: topl.c:redotoplin()
    fn show_again(&mut self, text: &[u8]) {
        let before = self.top_line;
        self.go_home();
        let mut text = text;
        if let Some((&symbol, rest)) = text.split_first()
            && symbol & 0x80 != 0
            && self.settings.handling != nethack_rs::display::symbols::SymbolHandling::Utf8
        {
            // Looking at something shows its symbol.
            self.put_symbol(symbol);
            self.x += 1;
            text = rest;
        }
        self.end_glyphs();
        self.write(text);
        self.clear_line();
        self.top_line = TopLine::Unseen;
        if self.y != 0 && before != TopLine::Prompt {
            self.ask_for_more();
        }
    }

    /// Moves the message to the history.
    /// C: topl.c:remember_topl()
    fn remember_message(&mut self) {
        let id = self.message_window();
        if self.top_text.is_empty() {
            return;
        }
        let text = std::mem::take(&mut self.top_text);
        let window = self.window(id);
        window.lines[window.used_rows as usize] = Some((TextAttribute::NONE, text));
        window.used_rows = (window.used_rows + 1) % window.rows;
        window.used_columns = window.used_rows;
    }

    /// Writes `text` after what is on the message line.
    /// C: topl.c:addtopl()
    pub(super) fn add_to_top_line(&mut self, text: &[u8]) {
        let id = self.message_window();
        let (x, y) = (self.window(id).x, self.window(id).y);
        self.move_cursor(BASE, x + 1, y);
        self.write(text);
        self.clear_line();
        self.top_line = TopLine::Unseen;
    }

    /// Shows "--More--" and waits for a key.
    /// C: topl.c:more()
    pub(super) fn ask_for_more(&mut self) {
        // Only an interrupt could do this twice.
        if self.in_more || self.is_cut_off() {
            return;
        }
        self.in_more = true;
        let id = self.message_window();
        if self.top_line != TopLine::Empty {
            let (x, y) = (self.window(id).x, self.window(id).y);
            self.move_cursor(BASE, x + 1, y);
            if x >= self.columns - 8 {
                self.write_byte(b'\n');
            }
        }
        self.stand_out(true);
        self.write(MORE);
        self.stand_out(false);
        self.wait_for_key(b"\x1b ");
        let is_stopped = self.closing_key == ESC;
        if is_stopped && !self.window(id).is_urgent {
            self.window(id).stopped = true;
        }
        let rows = self.window(id).y;
        if self.top_line != TopLine::Empty && rows != 0 {
            self.uncover_corner(1, rows + 1, None);
            let window = self.window(id);
            (window.x, window.y) = (0, 0);
            self.go_home();
        } else if is_stopped {
            let window = self.window(id);
            (window.x, window.y) = (0, 0);
            self.go_home();
            self.clear_line();
        }
        self.top_line = TopLine::Empty;
        self.in_more = false;
    }

    /// C: topl.c:topl_putsym()
    fn write_byte(&mut self, byte: u8) {
        let id = self.message_window();
        match byte {
            0x08 => {
                if self.x == 0 && self.y > 0 {
                    self.move_cursor(BASE, self.columns, self.y - 1);
                }
                self.backspace();
                self.x -= 1;
                self.window(id).x = self.x;
                return;
            }
            b'\n' => {
                self.clear_line();
                self.x = 0;
                self.y += 1;
                self.window(id).y = self.y;
            }
            _ => {
                if self.x == self.columns - 1 {
                    self.write_byte(b'\n');
                }
                self.x += 1;
            }
        }
        self.window(id).x = self.x;
        if self.x == 0 {
            self.clear_line();
        }
        self.put(byte);
    }

    /// C: topl.c:putsyms()
    fn write(&mut self, text: &[u8]) {
        for &byte in text {
            self.write_byte(byte);
        }
    }

    /// Erases `count` characters in front of the cursor.
    /// C: topl.c:removetopl()
    fn erase_before(&mut self, count: usize) {
        for _ in 0..count {
            self.write(b"\x08 \x08");
        }
    }

    // Older messages.

    /// Makes `^P` show one message further back next time.
    fn step_back(&mut self) {
        let id = self.message_window();
        let window = self.window(id);
        window.used_columns -= 1;
        if window.used_columns < 0 {
            window.used_columns = window.rows - 1;
        }
        if window.lines[window.used_columns as usize].is_none() {
            window.used_columns = window.used_rows;
        }
    }

    /// The message that `^P` shows next.
    fn older_message(&mut self) -> Vec<u8> {
        let id = self.message_window();
        let window = self.window(id);
        if window.used_columns == window.used_rows {
            return self.top_text.clone();
        }
        let line = window.lines[window.used_columns as usize].clone();
        line.map_or_else(Vec::new, |(_, text)| text)
    }

    /// Shows `messages` in a window.
    fn show_message_list(&mut self, messages: Vec<Vec<u8>>) {
        let window = self.create(Kind::Menu);
        self.put_text(window, TextAttribute::NONE, b"Message History");
        self.put_text(window, TextAttribute::NONE, b"");
        for message in messages {
            self.put_text(window, TextAttribute::NONE, &message);
        }
        self.display(window, true);
        self.destroy(window);
    }

    /// Every message of the history, the oldest first, and the current one.
    fn all_messages(&mut self) -> Vec<Vec<u8>> {
        let id = self.message_window();
        let window = self.window(id);
        let (newer, older) = window.lines.split_at(window.used_rows as usize);
        let lines = older.iter().chain(newer).flatten();
        let mut messages: Vec<Vec<u8>> = lines.map(|(_, text)| text.clone()).collect();
        messages.retain(|text| !text.is_empty());
        messages
    }

    /// Shows messages again, in the way that option `msg_window` says.
    /// C: topl.c:tty_doprev_message()
    pub(super) fn show_older_messages(&mut self) {
        let id = self.message_window();
        let way = self.settings.message_history_style;
        if way == b's' || self.reading != 0 {
            if way != b's' {
                return;
            }
            self.extra_key = CTRL_P;
            loop {
                self.closing_key = 0;
                let text = self.older_message();
                self.show_again(&text);
                self.step_back();
                if self.closing_key != CTRL_P {
                    break;
                }
            }
            self.extra_key = 0;
            return;
        }
        match way {
            b'f' => {
                let mut messages = self.all_messages();
                messages.push(self.top_text.clone());
                let window = self.window(id);
                window.used_columns = window.used_rows;
                self.show_message_list(messages);
            }
            b'c' => {
                loop {
                    self.closing_key = 0;
                    let window = self.window(id);
                    let (next, newest) = (window.used_columns, window.used_rows);
                    if next == newest || next == newest - 1 {
                        self.extra_key = CTRL_P;
                        let text = self.older_message();
                        self.show_again(&text);
                        self.step_back();
                    } else {
                        window.used_columns = newest;
                        let mut messages = self.all_messages();
                        messages.push(self.top_text.clone());
                        self.show_message_list(messages);
                    }
                    if self.closing_key != CTRL_P {
                        break;
                    }
                }
                self.extra_key = 0;
            }
            _ => {
                // The newest first, back to the slot after the oldest: C leaves
                // that slot, the oldest message, out, and keeps empty ones.
                let mut messages = vec![self.top_text.clone()];
                let window = self.window(id);
                let rows = window.lines.len();
                let oldest = window.used_rows as usize;
                let before = |at: usize| if at == 0 { rows - 1 } else { at - 1 };
                let mut at = before(oldest);
                loop {
                    if let Some((_, text)) = &window.lines[at] {
                        messages.push(text.clone());
                    }
                    at = before(at);
                    if window.lines[at].is_none() || at == oldest {
                        break;
                    }
                }
                self.closing_key = 0;
                self.show_message_list(messages);
                let window = self.window(id);
                window.used_columns = window.used_rows;
                self.extra_key = 0;
            }
        }
    }

    /// The next message to save, the oldest first.
    /// C: topl.c:tty_getmsghistory()
    /// C: topl.c:msghistory_snapshot()
    /// C: topl.c:free_msghistory_snapshot()
    pub(super) fn next_of_history(&mut self, init: bool) -> Option<Vec<u8>> {
        if init && self.message.is_some() {
            // The current message stays where it is: this may be just a copy of
            // the game for emergencies.
            let mut messages = self.all_messages();
            messages.extend(Some(self.top_text.clone()).filter(|text| !text.is_empty()));
            self.history.messages = Some(messages);
            self.history.next = 0;
        }
        let text = self
            .history
            .messages
            .as_ref()?
            .get(self.history.next)
            .cloned();
        self.history.next += 1;
        if text.is_none() {
            self.history.messages = None;
        }
        text
    }

    /// Puts a message in the history without showing it. Messages of an older
    /// session go in front of those of this one.
    /// C: topl.c:tty_putmsghistory()
    pub(super) fn add_to_history(&mut self, text: Option<&[u8]>, restoring: bool) {
        let Some(id) = self.message else {
            return;
        };
        if restoring && !self.history.is_restoring {
            self.remember_message();
            self.history.messages = Some(self.all_messages());
            let window = self.window(id);
            window.lines.fill(None);
            (window.used_rows, window.used_columns) = (0, 0);
            self.history.is_restoring = true;
        }
        if let Some(text) = text {
            self.remember_message();
            self.top_text = text[..text.len().min(MESSAGE_SIZE - 1)].to_vec();
        } else if let Some(messages) = self.history.messages.take() {
            for message in messages {
                self.remember_message();
                self.top_text = message;
            }
            self.history.is_restoring = false;
        }
    }

    // Questions.

    /// Makes the message line ready for a question, which the game then shows as
    /// a message.
    /// C: topl.c:tty_yn_function()
    /// C: getline.c:hooked_tty_getlin()
    pub(super) fn start_prompt(&mut self) {
        let id = self.message_window();
        if self.top_line == TopLine::Unseen && !self.skips_messages() {
            self.ask_for_more();
        }
        self.window(id).stopped = false;
        self.window(id).is_urgent = false;
        self.top_line = TopLine::Prompt;
        self.reading += 1;
    }

    /// Shows the question again.
    /// C: topl.c:tty_yn_function()
    fn repeat_prompt(&mut self, prompt: &[u8]) {
        let id = self.message_window();
        self.clear(id);
        self.settle_redraw();
        let window = self.window(id);
        window.used_columns = window.used_rows;
        self.add_to_top_line(prompt);
    }

    /// Shows the question of a line being typed again, with what was typed so
    /// far. `prompt` is the question and a space, which C adds one after the
    /// other, and then what was typed, even nothing: each clears the rest of
    /// the line.
    /// C: getline.c:hooked_tty_getlin()
    fn repeat_line_prompt(&mut self, prompt: &[u8], typed: &[u8]) {
        let (query, space) = prompt.split_at(prompt.len() - 1);
        self.repeat_prompt(query);
        self.add_to_top_line(space);
        self.add_to_top_line(typed);
    }

    /// Shows older messages during a question.
    fn show_older_during_prompt(&mut self) {
        let reading = std::mem::take(&mut self.reading);
        self.show_older_messages();
        self.reading = reading;
        self.settle_redraw();
    }

    /// Reads a one-key answer to `query`, which is on the message line.
    /// C: topl.c:tty_yn_function()
    pub(super) fn read_answer(&mut self, query: &str, choices: &str, default: u8) -> u8 {
        self.number = 0;
        let prompt = prompt_text(query, choices, default).into_bytes();
        let choices = choices.as_bytes();
        let key = if choices.is_empty() {
            self.next_key()
        } else {
            self.read_allowed_key(&prompt, choices, default)
        };
        let answer = if self.number != 0 {
            format!("#{}", self.number)
        } else {
            nethack_rs::interface::window_helpers::key_text(key)
        };
        self.top_text = prompt;
        self.top_text.extend(answer.bytes());
        self.top_text.truncate(MESSAGE_SIZE - 1);
        self.reading -= 1;
        self.top_line = TopLine::Seen;
        let id = self.message_window();
        if self.window(id).y != 0 {
            self.clear(id);
        }
        key
    }

    /// C: topl.c:tty_yn_function()
    fn read_allowed_key(&mut self, prompt: &[u8], choices: &[u8], default: u8) -> u8 {
        let preserves_case = choices.iter().any(u8::is_ascii_uppercase);
        let allows_number = choices.contains(&b'#');
        let mut shows_older = false;
        loop {
            let mut key = self.next_key();
            if !preserves_case {
                key = key.to_ascii_lowercase();
            }
            if key == CTRL_P {
                if self.settings.message_history_style != b's' {
                    self.show_older_during_prompt();
                    self.repeat_prompt(prompt);
                } else {
                    if !shows_older {
                        self.show_older_messages(); // The first is this question.
                    }
                    self.show_older_messages();
                    shows_older = true;
                }
                continue;
            }
            if std::mem::take(&mut shows_older) {
                self.repeat_prompt(prompt);
                continue;
            }
            if key == ESC {
                return b"qn"
                    .iter()
                    .copied()
                    .find(|key| choices.contains(key))
                    .unwrap_or(default);
            }
            if QUIT_KEYS.contains(&key) {
                return default;
            }
            let is_digit = allows_number && key.is_ascii_digit();
            if !choices.contains(&key) && !is_digit {
                nethack_rs::interface::window::WindowPort::ring_bell(self);
                continue;
            }
            if key != b'#' && !is_digit {
                return key;
            }
            match self.read_number(key, preserves_case) {
                0 => return b'n',
                number if number > 0 => {
                    self.number = number;
                    return b'#';
                }
                _ => {}
            }
        }
    }

    /// Reads the number that `first`, "#" or a digit, begins; negative if the
    /// player gives up or makes a mistake.
    /// C: topl.c:tty_yn_function()
    fn read_number(&mut self, first: u8, preserves_case: bool) -> i64 {
        self.add_to_top_line(b"#");
        let mut length = 1;
        let mut value = 0i64;
        if first != b'#' {
            self.add_to_top_line(&[first]);
            length += 1;
            value = i64::from(first - b'0');
        }
        let erase = self.modes.map_or(0x08, |modes| modes.erase);
        loop {
            let mut key = self.next_key();
            if !preserves_case {
                key = key.to_ascii_lowercase();
            }
            if key.is_ascii_digit() {
                let next = value.checked_mul(10);
                let next = next.and_then(|value| value.checked_add(i64::from(key - b'0')));
                let Some(next) = next else {
                    value = -1;
                    break;
                };
                value = next;
                self.add_to_top_line(&[key]);
                length += 1;
            } else if key == b'y' || QUIT_KEYS.contains(&key) {
                if key == ESC {
                    value = -1;
                }
                break;
            } else if key == erase || key == 0x08 {
                if length <= 1 {
                    value = -1;
                    break;
                }
                value /= 10;
                self.erase_before(1);
                length -= 1;
            } else {
                value = -1;
                nethack_rs::interface::window::WindowPort::ring_bell(self);
                break;
            }
        }
        if value < 0 {
            self.erase_before(length);
        }
        value
    }

    /// Asks `query` from inside the port. C shows it as a message, whose
    /// flush_screen() first puts the cursor on the hero.
    /// C: pline.c:vpline()
    pub(super) fn ask_in_port(&mut self, query: &str) -> String {
        if let (Some(map), Some((x, y))) = (self.map, self.settings.hero_position) {
            self.move_cursor(map, i32::from(x), i32::from(y));
        }
        let id = self.message_window();
        self.put_message(id, TextAttribute::NOHISTORY, format!("{query} ").as_bytes());
        self.read_line(query, false)
    }

    /// Reads a line of text after `query`, which is on the message line; ESC
    /// alone if the player gives up. For a command, the rest of its name appears
    /// as soon as that is clear.
    /// C: getline.c:tty_getlin()
    /// C: getline.c:hooked_tty_getlin()
    pub(super) fn read_line(&mut self, query: &str, is_command: bool) -> String {
        let id = self.message_window();
        let prompt = format!("{query} ").into_bytes();
        let (erase, kill) = self
            .modes
            .map_or((0x08, 0x15), |modes| (modes.erase, modes.kill));
        // What was typed, and a guess at the rest behind the cursor.
        let mut line: Vec<u8> = Vec::new();
        let mut guess: Vec<u8> = Vec::new();
        let mut shows_older = false;
        loop {
            self.top_text = prompt.clone();
            self.top_text.extend(&line);
            self.top_text.extend(&guess);
            self.top_text.truncate(MESSAGE_SIZE - 1);
            let key = self.next_key();
            if key == ESC {
                if (line.is_empty() && guess.is_empty()) || self.is_cut_off() {
                    line = vec![ESC];
                    guess.clear();
                    break;
                }
                line.clear();
                guess.clear();
                self.repeat_line_prompt(&prompt, b"");
                continue;
            }
            if key == CTRL_P {
                let way = self.settings.message_history_style;
                if way == b's' || (way == b'c' && !shows_older) {
                    if !shows_older {
                        self.show_older_during_prompt();
                    }
                    self.show_older_during_prompt();
                    shows_older = true;
                } else {
                    self.show_older_during_prompt();
                    shows_older = false;
                    guess.clear();
                    self.repeat_line_prompt(&prompt, &line);
                }
                continue;
            }
            if std::mem::take(&mut shows_older) {
                guess.clear();
                self.repeat_line_prompt(&prompt, &line);
            }
            if key == erase || key == 0x08 {
                if line.pop().is_some() {
                    self.write(b"\x08");
                    let length = guess.len() + 1;
                    self.write(&vec![b' '; length]);
                    self.write(&vec![0x08; length]);
                    guess.clear();
                } else {
                    nethack_rs::interface::window::WindowPort::ring_bell(self);
                }
            } else if key == b'\n' || key == b'\r' {
                break;
            } else if key >= b' ' && key != 0x7f && line.len() < LINE_SIZE - 1 && line.len() < COLNO
            {
                let old_length = guess.len();
                line.push(key);
                self.write(&[key]);
                let name = is_command.then(|| self.only_command(&line)).flatten();
                match name {
                    Some(name) => {
                        // What was typed takes the command's spelling, though
                        // the screen keeps it.
                        let rest = name[line.len()..].to_vec();
                        line = name[..line.len()].to_vec();
                        self.write(&rest);
                        self.write(&vec![0x08; rest.len()]);
                        guess = rest;
                    }
                    None => {
                        // Erase the rest of the old guess.
                        let length = old_length.saturating_sub(1);
                        self.write(&vec![b' '; length]);
                        self.write(&vec![0x08; length]);
                        guess.clear();
                    }
                }
            } else if key == kill || key == 0x7f {
                self.write(&vec![b' '; guess.len()]);
                self.erase_before(guess.len() + line.len());
                line.clear();
                guess.clear();
            } else {
                nethack_rs::interface::window::WindowPort::ring_bell(self);
            }
        }
        line.extend(guess);
        self.top_text = prompt;
        self.top_text.extend(&line);
        self.top_text.truncate(MESSAGE_SIZE - 1);
        self.top_line = TopLine::Seen;
        self.reading -= 1;
        self.clear(id);
        self.settle_redraw();
        if is_command {
            self.top_text.clear(); // It is not for the history.
        }
        nethack_rs::program::configuration::decode_text(&line)
    }

    /// The only command that `start` is the start of.
    /// C: getline.c:ext_cmd_getlin_hook()
    fn only_command(&self, start: &[u8]) -> Option<Vec<u8>> {
        let mut matches = self.commands.iter().filter(|(name, completes)| {
            let name = name.as_bytes();
            *completes
                && name
                    .get(..start.len())
                    .is_some_and(|first| first.eq_ignore_ascii_case(start))
        });
        let (name, _) = matches.next()?;
        matches.next().is_none().then(|| name.as_bytes().to_vec())
    }
}

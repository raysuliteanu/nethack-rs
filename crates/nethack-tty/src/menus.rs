// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from wintty.c, options.c and windows.c. The
// Git history records each change and its date.
//
// Copyright (c) David Cohrs, 1991
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2008.
// Copyright (c) D. Cohrs, 1993.
// NetHack may be freely redistributed.  See license for details.

//! Menus on a text terminal.
//! C: wintty.c

use super::{ESC, MORE, TerminalWindowPort, TopLine};
use nethack_rs::interface::window::{MenuPick, TextAttribute};
use nethack_rs::interface::window_helpers::{
    MENU_ITEMFLAGS_SKIPINVERT, NO_COLOR, PICK_ANY, PICK_NONE, PICK_ONE,
};
use nethack_rs::options::{
    MENU_FIRST_PAGE, MENU_INVERT_ALL, MENU_INVERT_PAGE, MENU_LAST_PAGE, MENU_NEXT_PAGE,
    MENU_PREVIOUS_PAGE, MENU_SEARCH, MENU_SELECT_ALL, MENU_SELECT_PAGE, MENU_SHIFT_LEFT,
    MENU_SHIFT_RIGHT, MENU_UNSELECT_ALL, MENU_UNSELECT_PAGE,
};

/// How many keys menus can give commands to.
/// C: MAX_MENU_MAPPED_CMDS
pub(super) const MOST_MENU_COMMANDS: usize = 32;

/// The commands of menus, each named by its standard key, in the order that C
/// gives them their keys.
/// C: default_menu_cmd_info[]
const MENU_COMMANDS: [u8; 13] = [
    MENU_NEXT_PAGE,
    MENU_PREVIOUS_PAGE,
    MENU_FIRST_PAGE,
    MENU_LAST_PAGE,
    MENU_SELECT_ALL,
    MENU_INVERT_ALL,
    MENU_UNSELECT_ALL,
    MENU_SELECT_PAGE,
    MENU_INVERT_PAGE,
    MENU_UNSELECT_PAGE,
    MENU_SEARCH,
    MENU_SHIFT_RIGHT,
    MENU_SHIFT_LEFT,
];

/// One line of a menu.
/// C: tty_menu_item
#[derive(Clone, Debug)]
pub(super) struct MenuItem {
    pub(crate) selectable: bool,
    /// How many of it, or -1 for all.
    pub(crate) count: i64,
    pub(crate) selected: bool,
    /// C: itemflags
    pub(crate) flags: u32,
    pub(crate) selector: u8,
    pub(crate) group: u8,
    pub(crate) attribute: TextAttribute,
    pub(crate) color: i32,
    /// With the selector in front.
    pub(crate) text: Vec<u8>,
    /// What the map shows for it, and in which color.
    pub(crate) symbol: Option<(u8, i32)>,
    /// Which of the lines that the game added it is.
    pub(crate) line: Option<usize>,
}

/// What to do with the items of a page or a menu.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Change {
    Select,
    Unselect,
    Invert,
}

impl TerminalWindowPort {
    /// The keys of the menu commands, each with its command: the standard
    /// keys, each replaced by the last key that the player gave its command.
    /// C: gm.mapped_menu_cmds
    /// C: options.c:init_default_menu_keys()
    fn menu_command_keys(&self) -> Vec<(u8, u8)> {
        let mut keys: Vec<(u8, u8)> = MENU_COMMANDS
            .iter()
            .map(|&command| (command, command))
            .collect();
        for &(key, command) in &self.menu_keys {
            if let Some(entry) = keys.iter_mut().find(|(_, known)| *known == command) {
                entry.0 = key;
            } else if keys.len() < MOST_MENU_COMMANDS {
                keys.push((key, command));
            }
        }
        keys
    }

    /// The command that `key` gives in menus.
    /// C: options.c:get_menu_key_cmd()
    fn menu_command_of(keys: &[(u8, u8)], key: u8) -> Option<u8> {
        keys.iter()
            .find(|&&(known, _)| known == key)
            .map(|&(_, command)| command)
    }

    /// Where `key` is among the menu commands; for no key, the first unused
    /// place; else [`MOST_MENU_COMMANDS`].
    /// C: options.c:get_menu_key_cmd_idx_by_key()
    fn menu_command_place_of_key(keys: &[(u8, u8)], key: u8) -> usize {
        match keys.iter().position(|&(known, _)| known == key) {
            Some(place) => place,
            None if key == 0 => keys.len(),
            None => MOST_MENU_COMMANDS,
        }
    }

    /// Where `command` is among the menu commands, or
    /// [`MOST_MENU_COMMANDS`].
    /// C: options.c:get_menu_key_cmd_idx_by_cmd()
    fn menu_command_place(keys: &[(u8, u8)], command: u8) -> usize {
        keys.iter()
            .position(|&(_, known)| known == command)
            .unwrap_or(MOST_MENU_COMMANDS)
    }

    /// C: wintty.c:tty_add_menu()
    pub(super) fn add_item(&mut self, id: usize, mut item: MenuItem) {
        if self.is_cut_off() {
            return;
        }
        // An item's own key takes the place of the menu command that has it.
        let place = Self::menu_command_place_of_key(&self.menu_command_keys(), item.selector);
        if place < MOST_MENU_COMMANDS {
            self.window(id).command_overrides[place] = true;
        }
        if item.selectable {
            let key = if item.selector != 0 {
                item.selector
            } else {
                b'?'
            };
            let mut text = vec![key];
            text.extend(b" - ");
            text.extend(&item.text);
            item.text = text;
        }
        let items = &mut self.window(id).items;
        item.line = Some(items.len());
        items.push(item);
    }

    /// Divides a menu into pages, gives its items letters and finds out how large
    /// it is.
    /// C: wintty.c:tty_end_menu()
    pub(super) fn lay_out_menu(&mut self, id: usize, prompt: Option<&str>) {
        /// Letters are not to repeat on a page.
        const LETTERS: i32 = 52;
        let (rows, columns) = (self.rows, self.columns);
        let style = self.prompt_style.clone();
        let window = self.window(id);
        if let Some(prompt) = prompt {
            let line = |text: &str, attribute, color| MenuItem {
                selectable: false,
                count: -1,
                selected: false,
                flags: 0,
                selector: 0,
                group: 0,
                attribute,
                color,
                text: text.as_bytes().to_vec(),
                symbol: None,
                line: None,
            };
            let prompt = line(prompt, TextAttribute(style.attribute), style.color);
            let blank = line("", TextAttribute::NONE, NO_COLOR);
            window.items.splice(0..0, [prompt, blank]);
        }
        let page_rows = LETTERS.min(rows - 1);
        window.pages = (0..window.items.len())
            .step_by(page_rows as usize)
            .collect();
        let mut width = 0;
        let mut letter = b'a';
        for (i, item) in window.items.iter_mut().enumerate() {
            if i % page_rows as usize == 0 {
                letter = b'a';
            }
            if item.selectable && item.selector == 0 {
                item.selector = letter;
                item.text[0] = letter;
                letter = if letter == b'z' { b'A' } else { letter + 1 };
            }
            item.text.truncate((columns - 2) as usize);
            width = width.max(item.text.len() as i32 + 2);
        }
        let pages = window.pages.len();
        let end_length = if pages > 1 {
            format!("({pages} of {pages}) ").len()
        } else {
            window.end_text = Some(b"(end) ".to_vec());
            "(end) ".len()
        };
        window.columns = width.max((end_length as i32).min(columns));
        window.used_columns = window.columns;
        window.used_rows = if pages > 1 {
            page_rows + 1
        } else {
            window.items.len() as i32 + 1
        };
        window.rows = window.used_rows;
    }

    /// C: wintty.c:tty_select_menu()
    pub(super) fn pick_from_menu(&mut self, id: usize, how: i32) -> Option<Vec<MenuPick>> {
        self.window(id).how = how;
        self.closing_key = 0;
        self.display(id, true);
        let is_cancelled = self.window(id).stopped || self.is_cut_off();
        self.dismiss(id);
        if is_cancelled {
            return None;
        }
        let picks = self.window(id).items.iter().filter(|item| item.selected);
        let picks = picks.filter_map(|item| {
            item.line.map(|line| MenuPick {
                line,
                count: item.count,
            })
        });
        Some(picks.collect())
    }

    /// Whether `change` applies to an item, when made to many at once.
    /// C: windows.c:menuitem_invert_test()
    fn may_change(&self, item: &MenuItem) -> bool {
        item.flags & MENU_ITEMFLAGS_SKIPINVERT == 0
            || match self.settings.menu_invert_mode {
                2 => false,
                1 => item.selected,
                _ => true,
            }
    }

    /// Shows whether item `at`, in row `row`, is selected.
    /// C: wintty.c:set_item_state()
    fn show_selection(&mut self, id: usize, row: i32, at: usize) {
        if self.is_cut_off() {
            return;
        }
        let item = self.window(id).items[at].clone();
        self.move_cursor(id, 4, row);
        self.start_attribute(item.attribute);
        if item.color != NO_COLOR {
            self.start_color(item.color);
        }
        self.put(match (item.selected, item.count) {
            (false, _) => b'-',
            (true, -1) => b'+',
            (true, _) => b'#',
        });
        self.x += 1;
        if item.color != NO_COLOR {
            self.end_color();
        }
        self.end_attribute(item.attribute);
    }

    /// Changes all items of `page`, and with `everywhere` the others too; only
    /// those of group `group`, unless that is 0.
    /// C: wintty.c:set_all_on_page()
    /// C: wintty.c:unset_all_on_page()
    /// C: wintty.c:invert_all_on_page()
    /// C: wintty.c:invert_all()
    fn change_many(
        &mut self,
        id: usize,
        page: &std::ops::Range<usize>,
        everywhere: bool,
        change: Change,
        group: u8,
        count: i64,
    ) {
        let others = (0..self.window(id).items.len()).filter(|at| everywhere && !page.contains(at));
        for at in page.clone().chain(others) {
            let item = &self.windows[id].as_ref().expect("the menu is open").items[at];
            let applies = match change {
                Change::Select => !item.selected,
                Change::Unselect => item.selected,
                Change::Invert => true,
            };
            let allowed = if group != 0 {
                item.group == group
            } else {
                self.may_change(item)
            };
            if !item.selectable || !applies || !allowed {
                continue;
            }
            let item = &mut self.window(id).items[at];
            item.selected = !item.selected;
            if !item.selected {
                item.count = -1;
            } else if count > 0 {
                item.count = count;
            }
            if page.contains(&at) {
                self.show_selection(id, (at - page.start) as i32, at);
            }
        }
    }

    /// Selects or unselects item `at`, with the count typed before, if any.
    /// C: wintty.c:toggle_menu_curr()
    fn toggle(&mut self, id: usize, at: usize, row: Option<i32>, count: Option<i64>) {
        let item = &mut self.window(id).items[at];
        match count {
            Some(count) if count > 0 => {
                item.count = count;
                item.selected = true;
            }
            _ if item.selected => {
                item.selected = false;
                item.count = -1;
            }
            None => item.selected = true,
            Some(_) => return,
        }
        if let Some(row) = row {
            self.show_selection(id, row, at);
        }
    }

    /// The keys that pick a group of items.
    /// C: wintty.c:process_menu_window()
    fn group_keys(&self, items: &[MenuItem], how: i32) -> Vec<u8> {
        let mut keys = Vec::new();
        if how == PICK_NONE
            || !items
                .iter()
                .any(|it| it.group != 0 && it.group != it.selector)
        {
            return keys;
        }
        for item in items {
            let key = item.group;
            // '$' is both the letter of gold and its group. It is in here so that
            // gold can be picked from another page.
            if key == 0 || (key == item.selector && key != b'$') || keys.contains(&key) {
                continue;
            }
            let members = items
                .iter()
                .filter(|it| it.group == key && it.group != it.selector);
            if how == PICK_ANY || members.count() == 1 {
                keys.push(key);
            }
        }
        keys
    }

    /// Writes the items of a page.
    /// C: wintty.c:process_menu_window()
    /// C: wintty.c:toggle_menu_attr()
    fn draw_page(&mut self, id: usize, page: std::ops::Range<usize>, shows_symbols: bool) {
        let items = self.window(id).items[page].to_vec();
        let in_corner = self.window(id).left != 0;
        for (row, item) in items.iter().enumerate() {
            self.move_cursor(id, 1, row as i32);
            if in_corner {
                self.clear_line();
            }
            self.put(b' ');
            self.x += 1;
            // The colors of an item start after "a - ".
            let text = &item.text;
            let has_selector = matches!(text[..], [_, b' ', b'-' | b'+' | b'#', b' ', ..]);
            let style_start = if has_selector { 4 } else { 0 };
            let has_style = item.color != NO_COLOR || item.attribute != TextAttribute::NONE;
            let mut written = 0;
            for (i, &byte) in text.iter().enumerate() {
                self.x += 1;
                if self.x >= self.columns {
                    break;
                }
                if i == style_start && has_style {
                    self.start_attribute(item.attribute);
                    if item.color != NO_COLOR {
                        self.start_color(item.color);
                    }
                }
                written = i + 1;
                match item.symbol {
                    _ if i != 2 || !item.selectable => self.put(byte),
                    _ if item.selected => self.put(if item.count == -1 { b'*' } else { b'#' }),
                    Some((symbol, color)) if shows_symbols => {
                        if color != NO_COLOR {
                            self.start_color(color);
                        }
                        self.put(symbol);
                        if color != NO_COLOR {
                            self.end_color();
                        }
                    }
                    _ => self.put(byte),
                }
            }
            if written > style_start && has_style {
                if item.color != NO_COLOR {
                    self.end_color();
                }
                self.end_attribute(item.attribute);
            }
        }
    }

    /// Shows a menu, and lets the player pick from it.
    /// C: wintty.c:process_menu_window()
    pub(super) fn run_menu(&mut self, id: usize) {
        let (how, left, top, rows) = {
            let window = self.window(id);
            (window.how, window.left, window.top, window.used_rows)
        };
        let usual_end = self.window(id).end_text.take();
        let items = self.window(id).items.clone();
        let groups = self.group_keys(&items, how);
        let starts = self.window(id).pages.clone();
        let mut shows_symbols = self.settings.use_menu_glyphs;
        if self.settings.menu_object_symbols & 4 != 0 {
            shows_symbols &= items.iter().all(|item| item.selectable);
        }
        let mut page_number = 0;
        let mut drawn: Option<std::ops::Range<usize>> = None;
        let mut page = 0..0;
        let mut previous_rows = 0;
        let mut keys: Vec<u8> = Vec::new();
        let mut explicit = 0;
        let mut count = 0i64;
        let mut is_counting = false;
        let commands = self.menu_command_keys();
        let overrides = self.window(id).command_overrides;
        loop {
            if self.is_cut_off() {
                self.closing_key = ESC;
                break;
            }
            if drawn.is_none() {
                if left == 0 {
                    if top != 0 {
                        self.move_cursor(id, 1, 0);
                        self.clear_below();
                    } else {
                        self.erase_screen();
                    }
                }
                page = match starts.get(page_number) {
                    Some(&start) => {
                        start..starts.get(page_number + 1).copied().unwrap_or(items.len())
                    }
                    None => 0..0,
                };
                self.draw_page(id, page.clone(), shows_symbols);
                drawn = Some(page.clone());
                let page_rows = page.len() as i32;
                if left != 0 {
                    // Clear what the last page leaves.
                    for row in page_rows + 1..rows {
                        self.move_cursor(id, 1, row);
                        self.clear_line();
                    }
                    if previous_rows != 0 && page_rows < previous_rows {
                        // With a few blank rows below the menu.
                        let first = (page_rows + 3).min(rows - 1);
                        self.uncover_corner(left, rows + 1, Some(first));
                    }
                }
                keys = items[page.clone()]
                    .iter()
                    .map(|item| item.selector)
                    .filter(|&key| key != 0)
                    .collect();
                explicit = keys.len();
                keys.extend(&groups);
                if how == PICK_ONE && !groups.is_empty() {
                    explicit = keys.len();
                }
                keys.extend(b" 0123456789\x1b\n\r");
                keys.extend(commands.iter().map(|&(key, _)| key));
                let end = if starts.len() > 1 {
                    format!("({} of {})", page_number + 1, starts.len()).into_bytes()
                } else {
                    usual_end.clone().unwrap_or(MORE.to_vec())
                };
                self.window(id).end_text = Some(end);
                self.move_cursor(id, 1, page_rows);
                self.clear_line();
                self.redraws_menu = self.settings.in_role_selection;
                self.ask_at_end(id, &keys);
            } else {
                let length = self.window(id).end_text.as_ref().map_or(0, Vec::len);
                self.move_cursor(id, length as i32 + 2, page.len() as i32);
                let keys = keys.clone();
                self.redraws_menu = self.settings.in_role_selection;
                self.wait_for_key(&keys);
            }
            self.redraws_menu = false;
            if std::mem::take(&mut self.menu_resized) {
                drawn = None;
                continue;
            }

            // A key of an item on the page skips the keys that do something
            // else.
            let typed = self.closing_key;
            let is_item = keys
                .iter()
                .position(|&key| key == typed)
                .is_some_and(|at| at < explicit);
            let key = typed;
            let counted = is_counting.then_some(count);
            let mut keeps_count = false;
            let mut picks_item = false;
            let mut turns_to = None;
            let last = starts.len().saturating_sub(1);
            let mut is_other = is_item;
            if !is_item {
                match key {
                    b'0'..=b'9' if is_counting || !groups.contains(&key) => {
                        count = count
                            .checked_mul(10)
                            .and_then(|count| count.checked_add(i64::from(key - b'0')))
                            .unwrap_or(0);
                        keeps_count = count != 0; // Not for zeros in front.
                    }
                    ESC => {
                        if !is_counting {
                            for item in &mut self.window(id).items {
                                item.selected = false;
                                item.count = -1;
                            }
                            self.window(id).stopped = true;
                            break;
                        }
                    }
                    0 | b'\n' | b'\r' => break,
                    _ => is_other = true,
                }
            }
            if is_other {
                // A command that an item's own key has taken is no command
                // here; the space bar always turns the page.
                let mut command = Self::menu_command_of(&commands, key).filter(|&command| {
                    let place = Self::menu_command_place(&commands, command);
                    !(place < MOST_MENU_COMMANDS && overrides[place])
                });
                if key == b' ' {
                    command = Some(MENU_NEXT_PAGE);
                }
                match command {
                    None => picks_item = true,
                    Some(MENU_NEXT_PAGE) => {
                        if page_number < last {
                            previous_rows = page.len() as i32;
                            turns_to = Some(page_number + 1);
                        } else if key == b' ' {
                            break;
                        }
                    }
                    Some(MENU_PREVIOUS_PAGE) => turns_to = page_number.checked_sub(1),
                    Some(MENU_FIRST_PAGE) => turns_to = (page_number != 0).then_some(0),
                    Some(MENU_LAST_PAGE) => turns_to = (page_number != last).then_some(last),
                    Some(command @ (MENU_SELECT_PAGE | MENU_SELECT_ALL)) => {
                        if how == PICK_ANY {
                            let all = command == MENU_SELECT_ALL;
                            self.change_many(id, &page, all, Change::Select, 0, -1);
                        }
                    }
                    Some(command @ (MENU_UNSELECT_PAGE | MENU_UNSELECT_ALL)) => {
                        let all = command == MENU_UNSELECT_ALL;
                        self.change_many(id, &page, all, Change::Unselect, 0, -1);
                    }
                    Some(command @ (MENU_INVERT_PAGE | MENU_INVERT_ALL)) => {
                        if how == PICK_ANY {
                            let all = command == MENU_INVERT_ALL;
                            self.change_many(id, &page, all, Change::Invert, 0, -1);
                        }
                    }
                    Some(MENU_SEARCH) => {
                        if how == PICK_NONE {
                            self.ring_menu_bell();
                        } else if self.search_menu(id, &page, how, counted) {
                            break;
                        }
                    }
                    // Shifting is for a permanent inventory window.
                    Some(_) => {}
                }
            }
            if picks_item {
                if how == PICK_NONE || !keys.contains(&key) {
                    self.ring_menu_bell();
                } else if groups.contains(&key) {
                    let count = counted.unwrap_or(-1);
                    self.change_many(id, &page, true, Change::Invert, key, count);
                    if how == PICK_ONE {
                        break;
                    }
                } else if let Some(at) = page.clone().find(|&at| items[at].selector == key) {
                    self.toggle(id, at, Some((at - page.start) as i32), counted);
                    if how == PICK_ONE {
                        break;
                    }
                }
            }
            if let Some(number) = turns_to {
                page_number = number;
                drawn = None;
            }
            is_counting = keeps_count;
            if !keeps_count {
                count = 0;
            }
        }
        self.window(id).end_text = usual_end;
    }

    fn ring_menu_bell(&mut self) {
        nethack_rs::interface::window::WindowPort::ring_bell(self);
    }

    /// Selects the items that match what the player types; true if that closes
    /// the menu.
    /// C: wintty.c:process_menu_window()
    fn search_menu(
        &mut self,
        id: usize,
        page: &std::ops::Range<usize>,
        how: i32,
        count: Option<i64>,
    ) -> bool {
        self.start_prompt();
        let text = self.ask_in_port("Search for:");
        if text.is_empty() || text.starts_with('\x1b') {
            return false;
        }
        let pattern = format!("*{text}*");
        for at in 0..self.window(id).items.len() {
            let item = &self.window(id).items[at];
            if item.selectable
                && nethack_data::support::string_util::pattern_match_ignore_case(
                    pattern.as_bytes(),
                    &item.text,
                )
            {
                let row = page.contains(&at).then(|| (at - page.start) as i32);
                self.toggle(id, at, row, count);
                if how == PICK_ONE {
                    return true;
                }
            }
        }
        false
    }

    /// Shows the only choice of a menu as a message that waits for a key.
    /// C: wintty.c:tty_message_menu()
    pub(super) fn show_message_menu(&mut self, letter: u8, how: i32, message: &[u8]) -> u8 {
        if self.is_cut_off() {
            return ESC;
        }
        let Some(id) = self.message else {
            return 0;
        };
        self.extra_key = letter;
        self.closing_key = 0;
        self.put_text(id, TextAttribute::NONE, message);
        if self.top_line == TopLine::Unseen {
            self.ask_for_more();
            self.top_line = TopLine::Unseen; // This was reset.
            self.clear(id);
        }
        // ESC was for this question; it is not to stop other messages.
        self.window(id).stopped = false;
        self.extra_key = 0;
        let key = self.closing_key;
        if (how == PICK_ONE && key == letter) || key == ESC {
            key
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_key_takes_the_place_of_the_standard_one() {
        let mut port = TerminalWindowPort::new(Default::default());
        port.menu_keys = vec![(b'n', MENU_NEXT_PAGE), (b'}', MENU_PREVIOUS_PAGE)];
        let keys = port.menu_command_keys();
        assert_eq!(keys.len(), MENU_COMMANDS.len());
        assert_eq!(keys[0], (b'n', MENU_NEXT_PAGE));
        // The first command on a key is the one it gives.
        assert_eq!(
            TerminalWindowPort::menu_command_of(&keys, b'}'),
            Some(MENU_PREVIOUS_PAGE)
        );
        assert_eq!(
            TerminalWindowPort::menu_command_of(&keys, MENU_NEXT_PAGE),
            None
        );
        assert_eq!(
            TerminalWindowPort::menu_command_of(&keys, MENU_SHIFT_LEFT),
            Some(MENU_SHIFT_LEFT)
        );
        assert_eq!(
            TerminalWindowPort::menu_command_place_of_key(&keys, 0),
            keys.len()
        );
    }
}

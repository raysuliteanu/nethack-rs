// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from pager.c, cmd.c and options.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Michael Allison, 2008.
// NetHack may be freely redistributed.  See license for details.

//! The help commands, and the lists of commands and their keys.
//!
//! C: pager.c
//! C: cmd.c
//! C: options.c

use crate::command::{
    CMD_M_PREFIX, CMD_NOT_AVAILABLE, CommandResult, ESC, GENERALCMD, INTERNALCMD, MOVE_CMDS,
    MOVEMENTCMD, MV_RUN, MV_RUSH, MV_WALK, WIZMODECMD, command_function, visible_control,
};
use crate::display::NO_GLYPH;
use crate::flags::Flags;
use crate::game::Hero;
use crate::game::{Game, Options};
use crate::interface::key_bindings::{SpecialKey, command_info};
use crate::interface::window::{TextAttribute, WindowId, WindowKind};
use crate::interface::window_helpers::{
    MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, NO_COLOR, PICK_ONE, key_text,
};
use nethack_data::support::string_util::pattern_match_ignore_case;
use nethack_data::support::util::find_substring_ignore_case;
use nethack_data::tables::{Command, EXTCMDLIST};

/// What a line of the help menu shows.
#[derive(Clone, Copy)]
enum HelpTopic {
    Version,
    File(&'static str),
    WhatIs,
    WhatDoes,
    OptionList,
    KeyList,
    ExtendedCommands,
    MenuControls,
    Contact,
}

/// The help menu; `%s` stands for the keys that set options.
/// C: help_menu_items
const HELP_MENU: [(HelpTopic, &str); 16] = [
    (HelpTopic::Version, "About NetHack (version information)."),
    (
        HelpTopic::File("help"),
        "Long description of the game and commands.",
    ),
    (HelpTopic::File("hh"), "List of game commands."),
    (HelpTopic::File("history"), "Concise history of NetHack."),
    (
        HelpTopic::WhatIs,
        "Info on a character in the game display.",
    ),
    (HelpTopic::WhatDoes, "Info on what a given key does."),
    (HelpTopic::OptionList, "List of game options."),
    (
        HelpTopic::File("opthelp"),
        "Longer explanation of game options.",
    ),
    (
        HelpTopic::File(OPTION_MENU_HELP),
        "Using the %s command to set options.",
    ),
    (HelpTopic::KeyList, "Full list of keyboard commands."),
    (HelpTopic::ExtendedCommands, "List of extended commands."),
    (HelpTopic::MenuControls, "List menu control keys."),
    (
        HelpTopic::File(USAGE_HELP),
        "Description of NetHack's command line.",
    ),
    (HelpTopic::File("license"), "The NetHack license."),
    (HelpTopic::Contact, "Support information."),
    (
        HelpTopic::File(WIZARD_HELP),
        "List of wizard-mode commands.",
    ),
];

/// The file that explains the options menu.
/// C: OPTMENUHELP
const OPTION_MENU_HELP: &str = "optmenu";

/// The file about the command line.
/// C: USAGEHELP
const USAGE_HELP: &str = "usagehlp";

/// The file that lists the wizard-mode commands.
/// C: DEBUGHELP
const WIZARD_HELP: &str = "wizhelp";

/// The keys menus take: each with what it does. C leaves out those that pan
/// the permanent inventory unless the window port can.
/// C: default_menu_cmd_info
const MENU_KEYS: [(u8, &str); 11] = [
    (b'>', "Go to next page"),
    (b'<', "Go to previous page"),
    (b'^', "Go to first page"),
    (b'|', "Go to last page"),
    (b'.', "Select all items in entire menu"),
    (b'@', "Invert selection for all items"),
    (b'-', "Unselect all items in entire menu"),
    (b',', "Select all items on current page"),
    (b'~', "Invert current page's selections"),
    (b'\\', "Unselect all items on current page"),
    (b':', "Search and invert matching items"),
];

/// The keys menus take that nothing can change.
const FIXED_MENU_KEYS: [(&str, &str); 5] = [
    ("Return", "Accept current choice(s) and dismiss menu"),
    ("Enter", "Same as Return"),
    ("Space", "If not on last page, advance one page;"),
    ("     ", "when on last page, treat like Return"),
    ("Escape", "Cancel menu without making any choice(s)"),
];

/// What the escape key does.
/// C: misc_keys
const ESCAPE_HELP: &str = "cancel current prompt or pending prefix";

/// What the key that starts a count does.
/// C: misc_keys
const COUNT_HELP: &str = "Prefix: for digits when preceding a command with a count";

/// `^C`, which interrupts the game.
const INTERRUPT_KEY: u8 = 0x03;

impl Game {
    /// The `?` command.
    /// C: pager.c:dohelp()
    /// C: pager.c:hmenu_doextversion()
    /// C: pager.c:hmenu_dohistory()
    /// C: pager.c:hmenu_dowhatis()
    /// C: pager.c:hmenu_dowhatdoes()
    /// C: pager.c:hmenu_doextlist()
    /// C: pager.c:dispfile_help()
    /// C: pager.c:dispfile_shelp()
    /// C: pager.c:dispfile_optionfile()
    /// C: pager.c:dispfile_optmenu()
    /// C: pager.c:dispfile_license()
    /// C: pager.c:dispfile_debughelp()
    /// C: pager.c:dispfile_usagehelp()
    pub(super) fn help_command(&mut self) -> CommandResult {
        let window = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(window, MENU_BEHAVE_STANDARD);
        let mut topics = Vec::new();
        for (topic, text) in HELP_MENU {
            let text = match topic {
                HelpTopic::File(WIZARD_HELP) if !self.options.wizard_mode => continue,
                HelpTopic::File(USAGE_HELP) if self.options.system.hides_usage => continue,
                HelpTopic::File(OPTION_MENU_HELP) => {
                    text.replace("%s", &self.options.option_keys())
                }
                _ => text.to_owned(),
            };
            self.add_choice(window, 0, &text, MENU_ITEMFLAGS_NONE);
            topics.push(topic);
        }
        self.window.end_menu(window, Some("Select one item:"));
        let picks = self.select_menu(window, PICK_ONE);
        self.destroy_window(window);
        let Some(pick) = picks.and_then(|p| p.first().copied()) else {
            return CommandResult::OK;
        };
        match topics[pick.line] {
            HelpTopic::Version => {
                self.build_options_command();
            }
            HelpTopic::OptionList => self.show_option_list(),
            HelpTopic::File(name) => self.show_file(name),
            HelpTopic::WhatIs => {
                self.what_is_command();
            }
            HelpTopic::WhatDoes => {
                self.what_does_command();
            }
            HelpTopic::KeyList => self.list_keys(),
            HelpTopic::ExtendedCommands => {
                self.extended_command_list();
            }
            HelpTopic::MenuControls => {
                let window = self.window.create_window(WindowKind::Text);
                self.put_menu_controls(window, false);
                self.window.display_window(window, false);
                self.destroy_window(window);
            }
            HelpTopic::Contact => self.show_contact(),
        }
        CommandResult::OK
    }

    /// The `#history` command.
    /// C: pager.c:dohistory()
    pub(super) fn history_command(&mut self) -> CommandResult {
        self.show_file("history");
        CommandResult::OK
    }

    /// Whom to ask for support: first the local one, if the system configuration
    /// has any.
    /// C: pager.c:docontact()
    fn show_contact(&mut self) {
        let window = self.window.create_window(WindowKind::Text);
        let system = &self.options.system;
        let local = match (&system.support, system.formatted_wizards.clone()) {
            (Some(support), _) => Some(support.clone()),
            (None, Some(wizards)) => Some(format!("contact {wizards}.")),
            (None, None) => None,
        };
        if let Some(local) = local {
            let line = format!("To contact local support, {local}");
            self.window.put_string(window, TextAttribute::NONE, &line);
            self.window.put_string(window, TextAttribute::NONE, "");
        }
        for line in [
            "To contact the NetHack development team directly,",
            "see the 'Contact' form on our website or email <devteam@nethack.org>.",
            "",
            "For more information on NetHack, or to report a bug,",
            "visit our website \"https://www.nethack.org/\".",
        ] {
            self.window.put_string(window, TextAttribute::NONE, line);
        }
        self.window.display_window(window, false);
        self.destroy_window(window);
    }

    /// Lists the keys that menus take: as `list`, for the list of all keys,
    /// or as a page of its own.
    /// C: options.c:show_menu_controls()
    /// C: pager.c:domenucontrols()
    fn put_menu_controls(&mut self, window: WindowId, list: bool) {
        let key_of = |key| visible_control(self.options.menu_key_for(key));
        let mut lines = vec!["Menu control keys:".to_owned()];
        if list {
            lines.extend(
                MENU_KEYS
                    .iter()
                    .map(|&(key, text)| format!("{:<7} {text}", key_of(key))),
            );
            lines.extend(
                FIXED_MENU_KEYS
                    .iter()
                    .map(|(key, text)| format!("{key:<7} {text}")),
            );
        } else {
            let [
                next,
                previous,
                first,
                last,
                all,
                invert_all,
                none,
                page,
                invert_page,
                no_page,
                search,
            ] = MENU_KEYS.map(|(key, _)| key_of(key));
            let row = |what: &str, key: &str, text: &str| format!("{what:>8}     {key:<6} {text}");
            let heading = |menu: &str, page: &str| format!("{:>9}  {menu:<6} {page}", "");
            lines.extend([
                String::new(),
                heading("Whole", "Current"),
                heading(" Menu", " Page"),
                row("Select", &all, &page),
                row("Invert", &invert_all, &invert_page),
                row("Deselect", &none, &no_page),
                String::new(),
                row("Go to", &next, "Next page"),
                row("", &previous, "Previous page"),
                row("", &first, "First page"),
                row("", &last, "Last page"),
                String::new(),
                row(
                    "Search",
                    &search,
                    "Enter a target string and invert all matching entries",
                ),
                String::new(),
            ]);
            lines.extend(FIXED_MENU_KEYS.iter().enumerate().map(|(i, (key, text))| {
                let other = if i == 0 { "Other " } else { "" };
                format!("{other:>9}  {key:<8} {text}")
            }));
        }
        for line in lines {
            self.window.put_string(window, TextAttribute::NONE, &line);
        }
    }

    /// Draws the direction keys around `center`; `straight` leaves out the
    /// diagonals.
    /// C: cmd.c:show_direction_keys()
    pub(super) fn put_direction_keys(&mut self, window: WindowId, center: char, straight: bool) {
        let [h, y, k, u, l, n, j, b]: [String; 8] = std::array::from_fn(|direction| {
            let walk = command_function(MOVE_CMDS[direction][MV_WALK]);
            visible_control(self.options.key_bindings.command_by_function(walk))
        });
        let lines = if straight {
            [
                format!("             {k}   "),
                "             |   ".to_owned(),
                format!("          {h}- {center} -{l}"),
                "             |   ".to_owned(),
                format!("             {j}   "),
            ]
        } else {
            [
                format!("          {y}  {k}  {u}"),
                "           \\ | / ".to_owned(),
                format!("          {h}- {center} -{l}"),
                "           / | \\ ".to_owned(),
                format!("          {b}  {j}  {n}"),
            ]
        };
        for line in lines {
            self.window.put_string(window, TextAttribute::NONE, &line);
        }
    }

    /// The `#whatdoes` command: what a key does.
    /// C: pager.c:dowhatdoes()
    pub(super) fn what_does_command(&mut self) -> CommandResult {
        if !self.context.loop_state.explained_key_help {
            self.print_message("Ask about '&' or '?' to get more info.");
            self.context.loop_state.explained_key_help = true;
        }
        let key = self.ask_yes_no("What command?", "", 0, true);
        let Some(text) = self.hero.key_help(&self.options, key) else {
            self.print_message(&format!(
                "No such command '{}', char code {key} (0{key:03o} or 0x{key:02x}).",
                visible_control(key)
            ));
            return CommandResult::OK;
        };
        if key == b'&' || key == b'?' {
            self.explain_keys();
        }
        match text.split_once('\n') {
            None => self.print_message(&text),
            // The 'm' prefix has two lines.
            Some((first, second)) => {
                self.print_message(&format!("{first},"));
                let key = text.get(..8).unwrap_or(&text);
                self.print_message(&format!("{key}{second}"));
            }
        }
        CommandResult::OK
    }

    /// Shows the file that explains how keys are written.
    /// C: pager.c:whatdoes_help()
    fn explain_keys(&mut self) {
        let Some(text) = self.program.read_data_text("keyhelp") else {
            self.print_message("Cannot open \"keyhelp\" data file!");
            return;
        };
        let window = self.window.create_window(WindowKind::Text);
        for line in text.split_inclusive('\n') {
            if !line.starts_with('#') {
                let line = line.trim_start_matches([' ', '\t']);
                self.window.put_string(window, TextAttribute::NONE, line);
            }
        }
        self.window.display_window(window, true);
        self.destroy_window(window);
    }

    /// Lists every key and what it does, then the commands without keys.
    /// C: cmd.c:dokeylist()
    fn list_keys(&mut self) {
        let mut used = [false; 256];
        used[usize::from(INTERRUPT_KEY)] = true;
        // Two of the keys may be the same, or not be set.
        let (mut shown, mut missing) = (Vec::new(), Vec::new());
        for (special, text) in self.options.miscellaneous_keys() {
            let key = self.options.key_bindings.special_key(special);
            if key != 0 && !used[usize::from(key)] {
                used[usize::from(key)] = true;
                shown.push((key, text));
            } else {
                missing.push((special, text));
            }
        }
        let window = self.window.create_window(WindowKind::Text);
        let put = |g: &mut Game, text: &str| g.window.put_string(window, TextAttribute::NONE, text);
        let indented = |text: &str| format!("{:7} {text}", "");
        put(self, "");
        put(self, &indented("    Full Current Key Bindings List"));
        if !missing.is_empty()
            || (0..EXTCMDLIST.len()).any(|c| !self.options.command_has_key(c, &used))
        {
            put(self, &indented("(also commands with no key assignment)"));
        }
        put(self, "");
        put(self, "Directional keys:");
        self.put_direction_keys(window, '.', false);
        put(self, "");
        let shift = if self.options.instance_flags.num_pad {
            "Meta"
        } else {
            put(
                self,
                "Ctrl+<direction> will run in specified direction until something very",
            );
            put(self, &indented("interesting is seen."));
            "Shift"
        };
        let text = "+<direction> will run in specified direction until you encounter";
        put(self, &format!("{shift}{text}"));
        put(self, &indented("an obstacle."));
        put(self, "");
        put(self, "Miscellaneous keys:");
        for (key, text) in shown {
            put(self, &format!("{:<7} {text}", key_text(key)));
        }
        put(
            self,
            &format!(
                "{:<7} interrupt: break out of NetHack (SIGINT)",
                key_text(INTERRUPT_KEY)
            ),
        );
        for (special, text) in missing {
            let name = format!("[{}]", special.name());
            put(self, &format!("{name:<21} {text}"));
        }
        put(self, "");
        self.put_menu_controls(window, true);
        let ignored = WIZMODECMD | INTERNALCMD | MOVEMENTCMD;
        let mut sections = vec![
            ("General commands:", GENERALCMD, ignored),
            ("Game commands:", 0, GENERALCMD | ignored),
        ];
        if self.options.wizard_mode {
            sections.push(("Debug mode commands:", WIZMODECMD, INTERNALCMD));
        }
        for (heading, wanted, excluded) in sections {
            let lines = self
                .options
                .command_lines(&self.flags, wanted, excluded, &mut used);
            if !lines.is_empty() {
                put(self, "");
                put(self, heading);
                for line in lines {
                    put(self, &line);
                }
            }
        }
        self.window.display_window(window, false);
        self.destroy_window(window);
    }

    /// The `#?` command: lists the extended commands.
    /// C: cmd.c:doextlist()
    /// C: cmd.c:doc_extcmd_flagstr()
    /// C: cmd.c:accept_menu_prefix()
    pub(super) fn extended_command_list(&mut self) -> CommandResult {
        /// What a line of the menu does.
        #[derive(Clone, Copy)]
        enum Choice {
            SwitchAutocomplete,
            StartSearch,
            EndSearch,
            SwitchSections,
        }
        let window = self.window.create_window(WindowKind::Menu);
        let mut only_autocompleted = false;
        let mut one_list = false;
        let mut search = String::new();
        loop {
            self.window.start_menu(window, MENU_BEHAVE_STANDARD);
            self.add_menu_text(window, "Extended Commands List");
            self.add_menu_text(window, "");
            let mut choices = vec![(
                b'a',
                0,
                format!(
                    "Switch to {} commands that don't autocomplete",
                    if only_autocompleted {
                        "including"
                    } else {
                        "excluding"
                    }
                ),
                Choice::SwitchAutocomplete,
            )];
            choices.push(if search.is_empty() {
                let text = "Search extended commands".to_owned();
                (b':', b's', text, Choice::StartSearch)
            } else {
                let mut text = "Switch back from search".to_owned();
                if text.len() + search.len() + " (\"\")".len()
                    < crate::interface::window_helpers::QBUFSZ
                {
                    text.push_str(&format!(" (\"{search}\")"));
                }
                (b's', b':', text, Choice::EndSearch)
            });
            if self.options.wizard_mode {
                let text = if one_list {
                    "Switch to showing debugging commands in separate section"
                } else {
                    "Switch to showing all alphabetically, including debugging commands"
                };
                choices.push((b'z', 0, text.to_owned(), Choice::SwitchSections));
            }
            for (key, group, text, _) in &choices {
                self.add_menu(
                    window,
                    NO_GLYPH,
                    *key,
                    *group,
                    TextAttribute::NONE.0,
                    NO_COLOR,
                    text,
                    MENU_ITEMFLAGS_NONE,
                    true,
                );
            }
            self.add_menu_text(window, "");
            let mut shown = 0;
            for (debugging, heading) in [
                (false, "Extended commands"),
                (true, "Debugging Extended Commands"),
            ] {
                if debugging && (one_list || !self.options.wizard_mode) {
                    break;
                }
                let mut headed = false;
                for (at, command) in EXTCMDLIST.iter().enumerate() {
                    let completes = self.options.key_bindings.completes(at);
                    let for_wizards = command.flags & WIZMODECMD != 0;
                    if command.flags & (CMD_NOT_AVAILABLE | INTERNALCMD) != 0
                        || (only_autocompleted && !completes)
                        || (for_wizards && !self.options.wizard_mode)
                        || (!one_list && debugging != for_wizards)
                    {
                        continue;
                    }
                    let mut text = command.description.unwrap_or("(null)").to_owned();
                    if !self.options.wizard_mode
                        && !self.flags.explore
                        && command.flags & GENERALCMD != 0
                    {
                        text = text.replacen(
                            " been genocided or become extinct",
                            " been genocided",
                            1,
                        );
                    }
                    let matches = |s: &str| {
                        find_substring_ignore_case(s.as_bytes(), search.as_bytes()).is_some()
                            || pattern_match_ignore_case(search.as_bytes(), s.as_bytes())
                    };
                    if !search.is_empty() && !matches(command.name) && !matches(&text) {
                        continue;
                    }
                    if !headed {
                        self.add_menu_heading(window, heading);
                        headed = true;
                    }
                    let flags = match (command.flags & CMD_M_PREFIX != 0, completes) {
                        (true, true) => "[mA]",
                        (true, false) => "[m]",
                        (false, true) => "[A]",
                        (false, false) => "",
                    };
                    let line = if self.options.instance_flags.menu_tab_sep {
                        format!(" {}\t{flags}\t{text}", command.name)
                    } else {
                        format!(" {:<14} {flags:>4} {text}", command.name)
                    };
                    self.add_menu_text(window, &line);
                    shown += 1;
                }
                if shown != 0 {
                    self.add_menu_text(window, "");
                }
            }
            if !search.is_empty() && shown == 0 {
                self.add_menu_text(window, "no matches");
            } else {
                self.add_menu_text(window, "[A] Command autocompletes");
                let request = command_function("reqmenu");
                let key = visible_control(self.options.key_bindings.command_by_function(request));
                self.add_menu_text(window, &format!("[m] Command accepts '{key}' prefix"));
            }
            self.window.end_menu(window, None);
            let pick = self
                .select_menu(window, PICK_ONE)
                .and_then(|p| p.first().copied());
            // Two lines of text come before the choices.
            match pick.map(|p| choices[p.line - 2].3) {
                Some(Choice::SwitchAutocomplete) => only_autocompleted = !only_autocompleted,
                Some(Choice::StartSearch) => {
                    let line = self.ask_line("Extended command list search phrase?");
                    let line = nethack_data::support::util::collapse_spaces(line.as_bytes());
                    if line.is_empty() || line[0] == ESC {
                        break;
                    }
                    search = String::from_utf8_lossy(&line).into_owned();
                }
                Some(Choice::EndSearch) => search.clear(),
                Some(Choice::SwitchSections) => {
                    search.clear();
                    one_list = !one_list;
                }
                None => break,
            }
        }
        self.destroy_window(window);
        CommandResult::OK
    }
}

impl Options {
    /// A line for each key in order whose command has one of the flags
    /// `wanted` (if any) and none of `excluded`, marking the key in `used`;
    /// then one for each such command without a key.
    /// C: cmd.c:keylist_putcmds()
    fn command_lines(
        &self,
        flags: &Flags,
        wanted: u32,
        excluded: u32,
        used: &mut [bool; 256],
    ) -> Vec<String> {
        let listed = |command: &Command| {
            (wanted == 0 || command.flags & wanted != 0) && command.flags & excluded == 0
        };
        let used_before = *used;
        let mut lines = Vec::new();
        for key in 0..=u8::MAX {
            if used[usize::from(key)] || (key == b' ' && !flags.rest_on_space) {
                continue;
            }
            let bound = self
                .key_bindings
                .get(key)
                .and_then(|b| self.key_bindings.bindings[b].command);
            let Some(command) = bound.map(command_info).filter(|c| listed(c)) else {
                continue;
            };
            lines.push(format!(
                "{:<7} {:<13} {}",
                key_text(key),
                command.name,
                command.description.unwrap_or("(null)")
            ));
            used[usize::from(key)] = true;
        }
        for (index, command) in EXTCMDLIST.iter().enumerate() {
            if listed(command) && !self.command_has_key(index, &used_before) {
                let text = command.description.unwrap_or("(null)");
                lines.push(format!("#{:<20} {text}", command.name));
            }
        }
        lines
    }
}

impl Hero {
    /// Key `key` and what it does, if anything.
    /// C: pager.c:dowhatdoes_core()
    pub(super) fn key_help(&mut self, options: &Options, key: u8) -> Option<String> {
        let what = self.key_description(options, key)?;
        Some(format!("{:<8}{what}.", key_text(key)))
    }

    /// What key `key` does, if anything.
    /// C: cmd.c:key2extcmddesc()
    fn key_description(&mut self, options: &Options, key: u8) -> Option<String> {
        // As in C, this sets the hero's direction if `key` is for moving.
        for mode in [MV_WALK, MV_RUSH, MV_RUN] {
            if self.movement_command(options, key, mode) {
                break;
            }
        }
        if !options.key_bindings.num_pad {
            if key.is_ascii_digit() {
                return Some("start of, or continuation of, a count".to_owned());
            }
        } else {
            let is_meta = key & 0x80 != 0;
            let compatible = options.key_bindings.hack_compatible;
            match key & 0x7f {
                b'5' => {
                    let how = if compatible != is_meta { "run" } else { "rush" };
                    return Some(format!("{how} prefix"));
                }
                b'0' if !is_meta || compatible => return Some("synonym for 'i'".to_owned()),
                _ => {}
            }
        }
        let special = options.miscellaneous_keys();
        if let Some((_, what)) = special
            .iter()
            .find(|(it, _)| options.key_bindings.special_key(*it) == key)
        {
            return Some((*what).to_owned());
        }
        let bound = options.key_bindings.get(key)?;
        let command = command_info(options.key_bindings.bindings[bound].command?);
        let mut text = command.description.unwrap_or("(null)").to_owned();
        if command.name == "reqmenu" {
            text = text.replacen(
                "prefix:",
                "movement prefix: move without autopickup and without attacking\n\
                 non-movement prefix:",
                1,
            );
        }
        // "perform an extended command (##)" would look silly.
        if command.name != "#" {
            text.push_str(&format!(" (#{})", command.name));
        }
        Some(text)
    }
}

impl Options {
    /// The keys that show all options, in quotes.
    /// C: pager.c:setopt_cmd()
    /// C: cmd.c:cmdname_from_func()
    fn option_keys(&self) -> String {
        let keys = |name: &str| {
            let key = self
                .key_bindings
                .command_by_function(command_function(name));
            (key != 0).then(|| visible_control(key))
        };
        let named = |name: &str| keys(name).unwrap_or_else(|| format!("#{name}"));
        match keys("optionsfull") {
            Some(key) => format!("'{key}'"),
            // There's no key bound to #optionsfull, so include 'm O'.
            None => format!(
                "'#optionsfull' or '{} {}'",
                named("reqmenu"),
                named("options")
            ),
        }
    }

    /// The keys that are no commands, and what they do. The number pad needs one
    /// that starts a count.
    /// C: misc_keys[]
    fn miscellaneous_keys(&self) -> Vec<(SpecialKey, &'static str)> {
        let mut keys = vec![(SpecialKey::Escape, ESCAPE_HELP)];
        if self.instance_flags.num_pad {
            keys.push((SpecialKey::Count, COUNT_HELP));
        }
        keys
    }

    /// Whether a key that is not in `skipped` is bound to command `command`.
    /// C: cmd.c:keylist_func_has_key()
    fn command_has_key(&self, command: usize, skipped: &[bool; 256]) -> bool {
        self.key_bindings
            .bindings
            .iter()
            .any(|b| b.command == Some(command) && !skipped[usize::from(b.key)])
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from options.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2008.
// NetHack may be freely redistributed.  See license for details.

//! The commands that change options: `#options` with the options that most
//! players want, and `#optionsfull` with all.
//! C: options.c

use super::{ChangedBy, OPTIONS, OptionId, OptionKind, OptionPhase, Section, Term};
use crate::command::CommandResult;
use crate::game::{Game, Options};
use crate::interface::message::BUFSZ;
use crate::interface::window_helpers::{MENU_ITEMFLAGS_SKIPINVERT, MenuChoice, PICK_ANY, PICK_ONE};

impl Game {
    /// The length of the longest name of the options that a menu lists, from
    /// `first` through `last`.
    /// C: options.c:longest_option_name()
    fn longest_option_name(&self, first: ChangedBy, last: ChangedBy) -> usize {
        // C looks at all of them in its second pass, so that its first does not
        // matter.
        (OPTIONS.iter().zip(&self.options.state.status))
            .filter(|(info, status)| {
                (first..=last).contains(&status.changed_by) && !self.is_unsupported(info.name)
            })
            .map(|(info, _)| info.name.len())
            .max()
            .unwrap_or(0)
    }

    /// Whether option `id` is now on, if it is one that can be.
    fn is_on(&mut self, id: OptionId) -> Option<bool> {
        id.info().flag.map(|flag| *flag(self))
    }

    /// `option`'s value for a menu.
    fn shown_value(&mut self, id: OptionId) -> String {
        let value = self.option_text(id, false);
        if value.is_empty() {
            "unknown".to_owned()
        } else {
            value
        }
    }

    /// Toggles option `id`, or asks for its new value. False if the player
    /// gives up.
    /// C: options.c:doset_simple_menu()
    /// C: options.c:doset()
    fn change_option(&mut self, id: OptionId) -> bool {
        let info = id.info();
        if info.kind == OptionKind::Boolean {
            let not = if self.is_on(id) == Some(true) {
                "!"
            } else {
                ""
            };
            self.parse_options(&format!("{not}{}", info.name), false, false);
        } else if info.has_editor {
            if self.edit_option(id) == super::OptionResult::Ok && id != OptionId::CondPrefix {
                self.options.state.status[id as usize].set_by_player = true;
            }
        } else {
            let answer = self.ask_line(&format!("Set {} to what?", info.name));
            if answer.starts_with('\x1b') {
                return false;
            }
            let text = format!("{}:{answer}", info.name);
            let text = &text[..text.floor_char_boundary(BUFSZ - 1)];
            self.parse_options(text, false, false);
        }
        self.note_changed_preference(info.name);
        true
    }

    /// Shows the simple options menu, and changes the option picked; false if
    /// none was.
    /// C: options.c:doset_simple_menu()
    fn simple_options_menu(&mut self) -> bool {
        let width = self.longest_option_name(ChangedBy::ShownInGame, ChangedBy::InGame);
        let tabs = self.options.instance_flags.menu_tab_sep;
        loop {
            let help = self.options.state.simple_menu_help;
            // Each line, and the option it changes; none for "?" and text.
            let mut lines: Vec<(String, Option<OptionId>, bool)> = Vec::new();
            for (section, title) in [
                (Section::General, "General"),
                (Section::Behavior, "Behavior"),
                (Section::Map, "Map"),
                (Section::Status, "Status"),
            ] {
                lines.push((String::new(), None, false));
                lines.push((format!(" {title:<30} "), None, true));
                for info in OPTIONS.iter().filter(|info| info.section == section) {
                    if self.is_unsupported(info.name) {
                        continue;
                    }
                    let (id, value) = if info.kind == OptionKind::Boolean {
                        let Some(on) = self.is_on(info.id) else {
                            continue;
                        };
                        if self.options.instance_flags.wc_tiled_map && info.id == OptionId::Color {
                            continue;
                        }
                        (info.id, if on { "X" } else { " " }.to_owned())
                    } else {
                        let id = if info.id == OptionId::Symset
                            && self.hero.is_on_rogue_level(&self.topology)
                        {
                            OptionId::Roguesymset
                        } else {
                            info.id
                        };
                        (id, self.shown_value(id))
                    };
                    let name = id.name();
                    let mut line = if tabs {
                        format!("{name}\t[{value}]")
                    } else {
                        format!("{name:<width$} [{value}]")
                    };
                    if matches!(
                        info.id,
                        OptionId::PickupTypes
                            | OptionId::PickupThrown
                            | OptionId::PickupStolen
                            | OptionId::DroppedNopick
                    ) {
                        line.push_str("  (for autopickup)");
                    }
                    lines.push((line, Some(id), false));
                    if help && let Some(description) = info.description {
                        lines.push((format!("    {description}"), None, false));
                        lines.push((String::new(), None, false));
                    }
                }
            }
            let mut choices = Vec::new();
            if help {
                choices.push(MenuChoice::text(
                    "Use command '#optionsfull' to get the complete options list.",
                ));
            }
            let help_line = choices.len();
            let label = if help { "hide help" } else { "show help" };
            choices.push(MenuChoice::new(b'?', label));
            let first = choices.len();
            choices.extend(lines.iter().map(|(line, id, heading)| match id {
                Some(_) => MenuChoice::new(0, line),
                None if *heading => MenuChoice::heading(line),
                None => MenuChoice::text(line),
            }));
            self.options.forget_needed_visuals();
            // C takes the menu down only after changing the option.
            let (window, picks) = self.open_choice_menu(&choices, "Options", PICK_ONE);
            let Some(&line) = picks.as_deref().and_then(<[usize]>::first) else {
                self.destroy_window(window);
                return false;
            };
            if line == help_line {
                self.options.state.simple_menu_help = !help;
                self.destroy_window(window);
                continue;
            }
            let id = lines[line - first].1.expect("only options can be picked");
            self.change_option(id);
            self.destroy_window(window);
            return true;
        }
    }

    /// The `#options` command: changes one option at a time from a short list;
    /// after the menu prefix, from the full one.
    /// C: options.c:doset_simple()
    pub(crate) fn options_command(&mut self) -> CommandResult {
        if self.options.instance_flags.menu_requested {
            self.options.instance_flags.menu_requested = false;
            return self.all_options_command();
        }
        self.options.state.phase = OptionPhase::Play;
        self.options.state.tells_changes = false;
        loop {
            let picked = self.simple_options_menu();
            let flush = self.options.state.needs_redraw;
            self.reset_needed_visuals();
            if flush {
                self.flush_screen(true);
            }
            if !picked {
                break;
            }
        }
        self.options.state.tells_changes = true;
        CommandResult::OK
    }

    /// The `#optionsfull` command: changes any options from a list of all.
    /// C: options.c:doset()
    /// C: options.c:enhance_menu_text()
    pub(crate) fn all_options_command(&mut self) -> CommandResult {
        if self.options.instance_flags.menu_requested {
            self.options.instance_flags.menu_requested = false;
            return self.options_command();
        }
        self.options.state.phase = OptionPhase::Play;
        let mut skip_help = !self.options.instance_flags.cmdassist;
        loop {
            let (picked_help, count) = self.all_options_menu(skip_help);
            if !(picked_help && count == 1) {
                break;
            }
            // Only the help was picked: start again without it.
            skip_help = true;
        }
        self.reset_needed_visuals();
        CommandResult::OK
    }

    /// Shows the full menu and changes what is picked: whether that was also
    /// the help, and how many lines.
    /// C: options.c:doset()
    fn all_options_menu(&mut self, skip_help: bool) -> (bool, usize) {
        let first = ChangedBy::ShownInGame;
        let last = if self.options.wizard_mode {
            ChangedBy::WizardOnlyNoFuzzer
        } else {
            ChangedBy::InGame
        };
        let width = self.longest_option_name(first, last);
        let tabs = self.options.instance_flags.menu_tab_sep;
        let mut lines: Vec<(String, Option<OptionId>, bool)> = vec![(
            "Booleans (selecting will toggle value):".to_owned(),
            None,
            true,
        )];
        // Those that can't be changed come first.
        for can_change in [false, true] {
            for (at, info) in OPTIONS.iter().enumerate() {
                let changed_by = self.options.state.status[at].changed_by;
                if info.kind != OptionKind::Boolean
                    || (changed_by >= ChangedBy::InGame) != can_change
                    || info.id == OptionId::Female
                    || (changed_by >= ChangedBy::WizardOnly && !self.options.wizard_mode)
                    || self.is_unsupported(info.name)
                {
                    continue;
                }
                let Some(on) = self.is_on(info.id) else {
                    continue;
                };
                // C's format indents these only without tabs.
                let word = word_for(info.term, on);
                let line = if can_change || tabs {
                    self.options.option_line(info.name, word, width, false)
                } else {
                    self.options.option_line(info.name, word, width, true)
                };
                lines.push((line, can_change.then_some(info.id), false));
            }
        }
        for (kind, title) in [
            (
                OptionKind::Compound,
                "Compounds (selecting will prompt for new value):",
            ),
            (OptionKind::Other, "Other settings:"),
        ] {
            lines.push((String::new(), None, false));
            lines.push((title.to_owned(), None, true));
            for group in [
                ChangedBy::ShownInGame,
                ChangedBy::InGame,
                ChangedBy::WizardOnly,
                ChangedBy::WizardOnlyNoFuzzer,
            ] {
                if group > last {
                    break;
                }
                for (at, info) in OPTIONS.iter().enumerate() {
                    if info.kind != kind
                        || self.options.state.status[at].changed_by != group
                        || self.is_unsupported(info.name)
                    {
                        continue;
                    }
                    let is_fixed = group == ChangedBy::ShownInGame;
                    let value = self.shown_value(info.id);
                    let line = self.options.option_line(info.name, &value, width, is_fixed);
                    lines.push((line, (!is_fixed).then_some(info.id), false));
                }
            }
        }

        if crate::program::playground::PREFIXES_IN_USE {
            lines.push((String::new(), None, false));
            lines.push(("Variable playground locations:".to_owned(), None, true));
            let prefixes = self.program.playground.prefixes();
            for kind in crate::program::playground::FileKind::ALL {
                let value = prefixes.get(kind).unwrap_or("unknown");
                lines.push((
                    self.options.option_line(kind.name(), value, width, true),
                    None,
                    false,
                ));
            }
        }
        let mut choices = Vec::new();
        if !skip_help {
            choices.extend([
                MenuChoice::text(
                    "    For a brief explanation of how this works, type '?' to select",
                ),
                MenuChoice::text("    the next menu choice, then press <enter> or <return>."),
                MenuChoice {
                    group: b'?',
                    flags: MENU_ITEMFLAGS_SKIPINVERT,
                    ..MenuChoice::new(b'?', "view help for options menu")
                },
                MenuChoice::text(
                    "    [To suppress this menu help, toggle off the 'cmdassist' option.]",
                ),
                MenuChoice::text("    "),
            ]);
        }
        let first_line = choices.len();
        choices.extend(lines.iter().map(|(line, id, heading)| {
            if *heading {
                MenuChoice::heading(line)
            } else if line.is_empty() {
                MenuChoice::text(line)
            } else {
                MenuChoice {
                    selectable: id.is_some(),
                    flags: MENU_ITEMFLAGS_SKIPINVERT,
                    ..MenuChoice::new(0, line)
                }
            }
        }));
        let (window, picks) = self.open_choice_menu(&choices, "Set what options?", PICK_ANY);
        self.options.state.needs_redraw = false;
        self.options.state.needs_glyph_reset = false;
        let picks = picks.unwrap_or_default();
        let mut picked_help = false;
        for &line in &picks {
            if line < first_line {
                self.show_file("optmenu");
                picked_help = true;
                continue;
            }
            let id = lines[line - first_line]
                .1
                .expect("only options can be picked");
            self.change_option(id);
        }
        self.destroy_window(window);
        (picked_help, picks.len())
    }

    /// Redoes what the options changed since the last time need.
    /// C: options.c:reset_needed_visuals()
    fn reset_needed_visuals(&mut self) {
        if self.options.state.needs_glyph_reset {
            self.reset_glyph_map(crate::display::GlyphMapTrigger::OptionChange);
        }
        let options = &self.options.state;
        if options.reset_custom_colors || options.reset_custom_symbols || options.needs_redraw {
            if options.reset_custom_colors {
                self.display.reset_custom_colors(&mut self.options);
            }
            if self.options.state.reset_custom_symbols {
                self.display.reset_custom_symbols(&mut self.options);
            }
            if self.options.state.needs_redraw {
                self.options.check_gold_symbol(&self.display);
                self.reglyph_dark_room();
            }
            self.redraw_screen();
        }
        if self.options.state.needs_prompt_style {
            self.adjust_menu_prompt_style();
        }
        if self.display.state.update_status || self.display.state.redraw_status {
            self.update_status_lines();
        }
        self.options.forget_needed_visuals();
    }

    /// Toggles the boolean options whose names start with `name`, as commands
    /// that toggle an option do.
    /// C: options.c:toggle_bool_option()
    pub(crate) fn toggle_option(&mut self, name: &str) -> CommandResult {
        let mut result = CommandResult::FAIL;
        for (at, info) in OPTIONS.iter().enumerate() {
            if super::abbreviates(name, info.name)
                && info.kind == OptionKind::Boolean
                && self.options.state.status[at].changed_by == ChangedBy::InGame
                && let Some(on) = self.is_on(info.id)
            {
                let not = if on { "!" } else { "" };
                if self.parse_options(&format!("{not}{}", info.name), false, false) {
                    result = CommandResult::OK;
                }
                self.reset_needed_visuals();
            }
        }
        result
    }
}

impl Options {
    /// A line of the full options menu; `is_fixed` if it can't be picked.
    /// C: options.c:doset_add_menu()
    fn option_line(&self, name: &str, value: &str, width: usize, is_fixed: bool) -> String {
        // The spaces are where other lines have "a - ".
        let indent = if is_fixed { "    " } else { "" };
        if self.instance_flags.menu_tab_sep {
            format!("{indent}{name}\t[{value}]")
        } else {
            format!("{indent}{name:<width$} [{value}]")
        }
    }

    fn forget_needed_visuals(&mut self) {
        let options = &mut self.state;
        options.needs_redraw = false;
        options.needs_glyph_reset = false;
        options.reset_custom_colors = false;
        options.reset_custom_symbols = false;
    }
}

/// C: options.c:term_for_boolean()
fn word_for(term: Term, on: bool) -> &'static str {
    match (term, on) {
        (Term::False, false) => "false",
        (Term::False, true) => "true",
        (Term::Off, false) => "off",
        (Term::Off, true) => "on",
        (Term::Disabled, false) => "disabled",
        (Term::Disabled, true) => "enabled",
        (Term::Excluded, false) => "excluded from build",
        (Term::Excluded, true) => "included",
    }
}

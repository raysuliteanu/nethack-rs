// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from options.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2008.
// NetHack may be freely redistributed.  See license for details.

//! The list of options in the help, and all options as a configuration file.
//! C: options.c

use std::fmt::Write as _;

use super::editors::{message_type_name, rule_style_text};
use super::{ChangedBy, OPTIONS, OptionId, OptionInfo, OptionKind};
use crate::game::Game;
use crate::interface::Interface;
use crate::interface::message::BUFSZ;
use crate::interface::window::{TextAttribute, WindowKind};

impl Game {
    /// Whether the help lists option `info`.
    fn is_listed(&self, info: &OptionInfo) -> bool {
        let changed_by = self.options.state.status[info.id as usize].changed_by;
        let for_wizards = [ChangedBy::WizardOnly, ChangedBy::WizardOnlyNoFuzzer];
        (self.options.wizard_mode || !for_wizards.contains(&changed_by))
            && !self.is_unsupported(info.name)
    }

    /// Lists all options and how to set them.
    /// C: options.c:option_help()
    pub(crate) fn show_option_list(&mut self) {
        let window = self.window.create_window(WindowKind::Text);
        let file = &self.options.config.file_name;
        let mut lines: Vec<String> = [
            "",
            "                 NetHack Options Help:",
            "",
            &format!("Set options as OPTIONS=<options> in {file}"),
            "or use `NETHACKOPTIONS=\"<options>\"' in your environment",
            "(<options> is a list of options separated by commas)",
            "or press \"O\" while playing and use the menu.",
            "",
            "Boolean options (which can be negated by prefixing them with '!' or \"no\"):",
        ]
        .map(str::to_owned)
        .to_vec();
        let names: Vec<&str> = (OPTIONS.iter())
            .filter(|info| {
                info.kind == OptionKind::Boolean && info.flag.is_some() && self.is_listed(info)
            })
            .map(|info| info.name)
            .collect();
        lines.extend(wrapped_names(&names));
        lines.push("Compound options:".to_owned());
        for (at, info) in OPTIONS.iter().enumerate() {
            if info.kind == OptionKind::Compound && self.is_listed(info) {
                let end = if at + 1 < OPTIONS.len() { ',' } else { '.' };
                let name = format!("`{}'", info.name);
                let description = info.description.unwrap_or_default();
                lines.push(format!("{name:<20} - {description}{end}"));
            }
        }
        lines.push(String::new());
        lines.push("Other settings:".to_owned());
        let others = OPTIONS.iter().filter(|info| info.kind == OptionKind::Other);
        lines.extend(others.map(|info| format!(" {}", info.name)));
        lines.push(String::new());
        lines.extend(
            [
                "",
                "Some of the options can only be set before the game is started;",
                "those items will not be selectable in the 'O' command's menu.",
                "Some options are stored in a game's save file, and will keep saved",
                "values when restoring that game even if you have updated your config-",
                "uration file to change them.  Such changes will matter for new games.",
                "The \"other settings\" can be set with 'O', but when set within the",
                "configuration file they use their own directives rather than OPTIONS.",
                "See NetHack's \"Guidebook\" for details.",
            ]
            .map(str::to_owned),
        );
        for line in lines {
            self.window.put_string(window, TextAttribute::NONE, &line);
        }
        self.window.display_window(window, false);
        self.destroy_window(window);
    }

    /// All options that the player has changed, as a configuration file.
    /// C: options.c:all_options_strbuf()
    /// C: options.c:get_option_value()
    /// C: options.c:all_options_menucolors()
    /// C: options.c:all_options_msgtypes()
    /// C: options.c:all_options_apes()
    // C 5.0.1 still compiles all_options_strbuf(), but its only caller,
    // `#saveoptions`, needs SAVECONFIG, which the build leaves undefined.
    #[allow(dead_code)]
    pub(crate) fn options_file(&mut self) -> String {
        let now = nethack_data::support::calendar::LocalTime::from_epoch(self.clock.now);
        let mut file = format!(
            "# NetHack config, saved {}\n#\n",
            nethack_data::support::calendar::yyyymmddhhmmss(&now)
        );
        for info in &OPTIONS {
            let status = self.options.state.status[info.id as usize];
            if !status.set_by_player {
                continue;
            }
            match info.kind {
                OptionKind::Boolean if info.id != OptionId::Female => {
                    if let Some(flag) = info.flag {
                        let on = *flag(self);
                        if on != info.initial {
                            let not = if on { "" } else { "!" };
                            let _ = writeln!(file, "OPTIONS={not}{}", info.name);
                        }
                    }
                }
                OptionKind::Compound
                    if matches!(
                        status.changed_by,
                        ChangedBy::InConfig | ChangedBy::ShownInGame | ChangedBy::InGame
                    ) =>
                {
                    let value = self.option_text(info.id, true);
                    if !value.is_empty() {
                        let line = format!("OPTIONS={}:{value}", info.name);
                        let line = &line[..line.floor_char_boundary(BUFSZ - 2)];
                        let _ = writeln!(file, "{line}");
                    }
                }
                _ => {}
            }
        }
        if self.options.state.status[OptionId::CondPrefix as usize].set_by_player {
            file.push_str(&self.interface.condition_options());
        }
        file.push_str(&self.options.changed_key_bindings());
        file.push_str(&self.display.symbol_settings());
        // The oldest come first, so that reading them gives the same order;
        // C does that for no other list (UB-085, bug-compatible with C).
        for rule in self.options.state.menu_color_rules.iter().rev() {
            let style = rule_style_text(&rule.style);
            let _ = writeln!(file, "MENUCOLOR=\"{}\"={style}", rule.pattern.text);
        }
        for rule in &self.options.state.message_rules {
            let name = message_type_name(rule.message_type);
            let _ = writeln!(file, "MSGTYPE={name} \"{}\"", rule.pattern.text);
        }
        for exception in &self.options.state.autopickup_exceptions {
            let sign = if exception.pick_up { '<' } else { '>' };
            let pattern = &exception.pattern.text;
            let _ = writeln!(file, "autopickup_exception=\"{sign}{pattern}\"");
        }
        file.push_str(&self.options.completion_settings());
        file.push_str(&self.interface.status_highlight_settings());
        if !self.options.state.wizard_kit.is_empty() {
            let _ = writeln!(file, "WIZKIT={}", self.options.state.wizard_kit);
        }
        file
    }
}

impl Interface {
    /// The conditions on the status line that are not as they are by default,
    /// as one statement over as many lines as it needs.
    /// C: options.c:all_options_conds()
    fn condition_options(&self) -> String {
        const START: &str = "OPTIONS=";
        let mut text = String::new();
        let mut line = START.to_owned();
        let mut has_one = false;
        // C asks for every condition; those at their default are empty.
        for (at, option) in self.condition_settings().into_iter().enumerate() {
            if at != 0 {
                // Leave room to insert some "!".
                if line.len() + 1 + option.len() >= 75 {
                    text.push_str(&line);
                    text.push_str(",\\\n");
                    line = " ".repeat(START.len());
                } else if !option.is_empty() && has_one {
                    line.push(',');
                }
            }
            if !option.is_empty() {
                has_one = true;
                line.push_str(&option);
            }
        }
        if line != START {
            text.push_str(&line);
            text.push('\n');
        }
        text
    }
}

/// `names` with commas, as lines for a window of 80 columns, then an empty
/// line.
/// C: options.c:next_opt()
fn wrapped_names(names: &[&str]) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for name in names {
        if line.len() + name.len() + 2 > crate::dungeon::level::COLNO - 2 {
            lines.push(std::mem::take(&mut line));
        }
        line.push_str(name);
        line.push_str(", ");
    }
    if line.len() > 2 {
        line.truncate(line.len() - 2);
        line.push('.');
    }
    lines.push(line);
    lines.push(String::new());
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_fill_lines_and_end_with_a_period() {
        let names = vec!["autodescribe"; 8];
        let lines = wrapped_names(&names);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].len(), 5 * 14);
        assert!(lines[1].ends_with("autodescribe."));
        assert_eq!(lines[2], "");
    }
}

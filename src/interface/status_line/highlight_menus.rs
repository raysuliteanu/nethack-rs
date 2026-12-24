// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from botl.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2006.
// NetHack may be freely redistributed.  See license for details.

//! The menus that change the rules for highlighting status fields.
//! C: botl.c

use super::highlights::{
    ALIGNMENT_NAMES, HIGHLIGHT_TURNS, HUNGER_NAMES, HighlightLine, HighlightRule, Relation, When,
    condition_names, field_number, style_text,
};
use super::{
    BL_AC, BL_ALIGN, BL_CAP, BL_CONDITION, BL_HP, BL_HUNGER, BL_SCORE, BL_TIME, BL_TITLE, BL_VERS,
    CONDITIONS, ENC_STAT, NO_COLOR, STATUS_FIELDS, StatusValueKind,
};
use crate::game::Game;
use crate::interface::Interface;
use crate::interface::window::{TextAttribute, WindowKind};
use crate::interface::window_helpers::{MENU_ITEMFLAGS_SKIPINVERT, MenuChoice, PICK_ANY, PICK_ONE};

/// The kinds of rules that the menu offers.
/// C: BL_TH_*
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Behavior {
    Always,
    Conditions,
    Changed,
    Number,
    Percent,
    CriticalHitPoints,
    Text,
}

/// What the player entered for a rule: when it applies, and how the prompts
/// for its color and attributes end.
enum Chosen {
    Rule(When, String),
    /// Ask again, or go back to the menu of behaviors.
    Again,
    Back,
    GiveUp,
}

impl Game {
    /// Lists `names` in a menu and returns the place of the one picked; empty
    /// names are left out.
    /// C: botl.c:query_arrayvalue()
    fn choose_name(&mut self, prompt: &str, names: &[&str]) -> Option<usize> {
        let places: Vec<usize> = (0..names.len())
            .filter(|&at| !names[at].is_empty())
            .collect();
        let choices: Vec<_> = places
            .iter()
            .map(|&at| MenuChoice::new(0, names[at]))
            .collect();
        let picks = self.choose_from_menu(&choices, prompt, PICK_ONE)?;
        picks.first().map(|&line| places[line])
    }

    /// Asks for conditions, as a mask.
    /// C: botl.c:query_conditions()
    fn choose_conditions(&mut self) -> u64 {
        let choices = CONDITIONS
            .each_ref()
            .map(|c| MenuChoice::new(0, c.names[0]));
        let picks = self.choose_from_menu(&choices, "Choose status conditions", PICK_ANY);
        let picks = picks.unwrap_or_default();
        picks.iter().fold(0, |mask, &at| mask | 1 << at)
    }

    /// Asks what kind of rule to add for `field`.
    /// C: botl.c:status_hilite_menu_choose_behavior()
    fn choose_highlight_behavior(&mut self, field: usize) -> Option<Behavior> {
        let info = &STATUS_FIELDS[field];
        let name = info.name;
        let has_names = field == BL_CAP || field == BL_HUNGER;
        let is_number = matches!(info.kind, StatusValueKind::Int | StatusValueKind::Long);
        let offers = [
            (
                field != BL_CONDITION,
                b'a',
                format!("Always highlight {name}"),
                Behavior::Always,
            ),
            (
                field == BL_CONDITION,
                b'b',
                "Bitmask of conditions".to_owned(),
                Behavior::Conditions,
            ),
            (
                field != BL_CONDITION && field != BL_VERS,
                b'c',
                format!("{name} value changes"),
                Behavior::Changed,
            ),
            (
                !has_names && is_number,
                b'n',
                "Number threshold".to_owned(),
                Behavior::Number,
            ),
            (
                info.whole.is_some(),
                b'p',
                "Percentage threshold".to_owned(),
                Behavior::Percent,
            ),
            (
                field == BL_HP,
                b'C',
                format!("Highlight critically low {name}"),
                Behavior::CriticalHitPoints,
            ),
            (
                info.kind == StatusValueKind::Str || has_names,
                b't',
                format!("{name} text match"),
                Behavior::Text,
            ),
        ];
        let offers: Vec<_> = offers
            .into_iter()
            .filter(|(offered, ..)| *offered)
            .collect();
        let choices: Vec<_> = offers
            .iter()
            .map(|(_, key, text, _)| MenuChoice::new(*key, text))
            .collect();
        let prompt = format!("Select {name} field hilite behavior:");
        if let [(.., only)] = offers[..] {
            // C makes the menu, but does not show it.
            let window = self.build_choice_menu(&choices, &prompt);
            self.destroy_window(window);
            return Some(only);
        }
        let picks = self.choose_from_menu(&choices, &prompt, PICK_ONE)?;
        picks.first().map(|&line| offers[line].3)
    }

    /// Asks how the value of `field` compares: with `number`, or, without one,
    /// with what it was.
    /// C: botl.c:status_hilite_menu_choose_updownboth()
    fn choose_relation(
        &mut self,
        field: usize,
        number: Option<&str>,
        less: bool,
        more: bool,
    ) -> Option<Relation> {
        let is_armor = field == BL_AC;
        let mut offers = Vec::new();
        match number {
            Some(number) => {
                if less {
                    let word = if is_armor { "Better (lower)" } else { "Less" };
                    offers.push((format!("{word} than {number}"), Relation::Less));
                    let word = if is_armor { "better (lower)" } else { "less" };
                    offers.push((format!("{number} or {word}"), Relation::LessOrEqual));
                }
                offers.push((format!("Exactly {number}"), Relation::Equal));
                if more {
                    let word = if is_armor { "worse (higher)" } else { "more" };
                    offers.push((format!("{number} or {word}"), Relation::GreaterOrEqual));
                    let word = if is_armor { "Worse (higher)" } else { "More" };
                    offers.push((format!("{word} than {number}"), Relation::Greater));
                }
            }
            None => {
                if less {
                    offers.push(("Value goes down".to_owned(), Relation::Less));
                }
                offers.push(("Value changes".to_owned(), Relation::Equal));
                if more {
                    offers.push(("Value goes up".to_owned(), Relation::Greater));
                }
            }
        }
        let choices: Vec<_> = offers
            .iter()
            .map(|(text, _)| MenuChoice::new(0, text))
            .collect();
        let prompt = format!("Select field {} value:", STATUS_FIELDS[field].name);
        let picks = self.choose_from_menu(&choices, &prompt, PICK_ONE)?;
        picks.first().map(|&line| offers[line].1)
    }

    /// Asks for a number or a percentage, perhaps with a relation.
    /// C: botl.c:status_hilite_menu_add()
    fn ask_threshold(&mut self, field: usize, is_percent: bool) -> Chosen {
        let info = &STATUS_FIELDS[field];
        let name = info.name;
        let kind = if is_percent {
            StatusValueKind::Int
        } else {
            info.kind
        };
        let percentage = if is_percent { "percentage " } else { "" };
        let typed = self.ask_line(&format!("Enter {percentage}value for {name} threshold:"));
        if typed.is_empty() || typed.starts_with('\x1b') {
            return Chosen::Back;
        }
        let space = [' ', '\t'];
        let shown = typed.trim_end_matches(space);
        let text = shown.trim_start_matches(space);
        if text.is_empty() {
            return Chosen::Back;
        }
        let spaces = &shown[..shown.len() - text.len()];
        let relation = Relation::from_sign(text);
        let text = &text[relation.map_or(0, |relation| relation.sign().len())..];
        // A "+" reads as a space.
        let (plus, text) = match text.strip_prefix('+') {
            Some(text) => (" ", text),
            None => ("", text),
        };
        let digits_start = usize::from(plus.is_empty() && text.starts_with('-'));
        let digits = text[digits_start..].bytes().take_while(u8::is_ascii_digit);
        let end = digits_start + digits.count();
        let (number, rest) = text.split_at(end);
        if rest.starts_with('%') {
            if !is_percent {
                self.print_message("Not expecting a percentage.");
                return Chosen::Back;
            }
        } else if !rest.is_empty() {
            self.print_message(&format!("\"{rest}\" is not a recognized number."));
            return Chosen::Again;
        }
        if end == digits_start {
            self.print_message("Is that an invisible number?");
            return Chosen::Again;
        }
        let sign = relation.map_or("", Relation::sign);
        let value = field_number(number, kind);
        if is_percent {
            let good = match value {
                -1 => relation == Some(Relation::Greater),
                0 => relation != Some(Relation::Less),
                100 => relation != Some(Relation::Greater),
                101 => relation == Some(Relation::Less),
                _ => (0..=100).contains(&value),
            };
            if !good {
                self.print_message(&format!("'{sign}{value}%' is not a valid percent value."));
                return Chosen::Again;
            }
        }
        let least = match relation {
            _ if is_percent => i64::MIN,
            _ if field == BL_AC => -128,
            Some(Relation::Greater) => -1,
            Some(Relation::Less) => 1,
            _ => 0,
        };
        if value < least {
            self.print_message(&format!(
                "hilite_status threshold '{sign}{value}' is out of range"
            ));
            return Chosen::Again;
        }
        let number = format!("{number}{}", if is_percent { "%" } else { "" });
        let relation = relation.or_else(|| {
            let less = value > 0 || (field == BL_AC && kind == StatusValueKind::Int);
            let more = !is_percent || value < 100;
            let shown = format!("{spaces}{plus}{number}");
            self.choose_relation(field, Some(&shown), less, more)
        });
        let Some(relation) = relation else {
            return Chosen::Again;
        };
        let before = match relation {
            Relation::Less => "less than ",
            Relation::Greater => "more than ",
            _ => "",
        };
        let after = match relation {
            Relation::LessOrEqual => " or less",
            Relation::GreaterOrEqual => " or more",
            _ => "",
        };
        let when = if is_percent {
            When::Percent(relation, value as i32)
        } else {
            When::Number(relation, value)
        };
        Chosen::Rule(when, format!("when {name} is {before}{number}{after}"))
    }

    /// Asks for the text that a field has to show.
    /// C: botl.c:status_hilite_menu_add()
    fn ask_matching_text(&mut self, field: usize) -> Chosen {
        let name = STATUS_FIELDS[field].name;
        let is_choice = [BL_CAP, BL_ALIGN, BL_HUNGER, BL_TITLE].contains(&field);
        let verb = if is_choice { "Choose" } else { "Enter" };
        let prompt = format!("{verb} {name} text value to match:");
        let text = match field {
            BL_CAP => {
                let names = &ENC_STAT[1..];
                let place = self.choose_name(&prompt, names);
                place.map(|at| names[at].to_owned())
            }
            BL_ALIGN => {
                let place = self.choose_name(&prompt, &ALIGNMENT_NAMES);
                place.map(|at| ALIGNMENT_NAMES[at].to_owned())
            }
            BL_HUNGER => {
                let place = self.choose_name(&prompt, &HUNGER_NAMES);
                place.map(|at| HUNGER_NAMES[at].to_owned())
            }
            BL_TITLE => {
                let mut titles = Vec::new();
                for rank in &self.hero_extras.role.rank {
                    let male = format!("\"{}\"", rank.male.unwrap_or_default());
                    let Some(female) = rank.female else {
                        titles.push(male);
                        continue;
                    };
                    let female = format!("\"{female}\"");
                    let (first, second) = if self.flags.female {
                        (female, male)
                    } else {
                        (male, female)
                    };
                    let either = format!("{first} or {second}");
                    titles.extend([first, second, either]);
                }
                titles.push("\"none of the above (polymorphed)\"".to_owned());
                let names: Vec<&str> = titles.iter().map(String::as_str).collect();
                let place = self.choose_name(&prompt, &names);
                place.map(|at| titles[at].clone())
            }
            _ => {
                let text = self.ask_line(&prompt);
                if text.len() >= super::MAXVALWIDTH {
                    return Chosen::GiveUp;
                }
                Some(text).filter(|text| !text.is_empty() && !text.starts_with('\x1b'))
            }
        };
        let Some(text) = text else {
            return Chosen::Back;
        };
        let subject = format!("when {name} is '{text}'");
        Chosen::Rule(When::Text(text), subject)
    }

    /// Asks for a new rule for `field`, and adds it.
    /// C: botl.c:status_hilite_menu_add()
    fn add_highlight(&mut self, field: usize) -> bool {
        let name = STATUS_FIELDS[field].name;
        let mut tries = 0;
        'behavior: loop {
            let Some(behavior) = self.choose_highlight_behavior(field) else {
                return false;
            };
            loop {
                if tries > 5 {
                    self.print_message("That's enough tries.");
                    return false;
                }
                tries += 1;
                let mut conditions = 0;
                let chosen = match behavior {
                    Behavior::Percent | Behavior::Number => {
                        self.ask_threshold(field, behavior == Behavior::Percent)
                    }
                    Behavior::Changed => {
                        let relation = if STATUS_FIELDS[field].kind == StatusValueKind::Str {
                            Some(Relation::Equal)
                        } else {
                            self.choose_relation(field, None, field != BL_TIME, true)
                        };
                        match relation {
                            None => Chosen::Back,
                            Some(relation) => {
                                let how = match relation {
                                    Relation::Equal => "changes",
                                    Relation::Less => "decreases",
                                    _ => "increases",
                                };
                                Chosen::Rule(When::Changed(relation), format!("when {name} {how}"))
                            }
                        }
                    }
                    Behavior::Conditions => {
                        conditions = self.choose_conditions();
                        if conditions == 0 {
                            return false;
                        }
                        let names = condition_names(conditions);
                        Chosen::Rule(When::Always, format!("conditions {names}"))
                    }
                    Behavior::Text => self.ask_matching_text(field),
                    Behavior::Always => {
                        Chosen::Rule(When::Always, format!("to always hilite {name}"))
                    }
                    // C leaves both prompts empty.
                    Behavior::CriticalHitPoints => {
                        Chosen::Rule(When::CriticalHitPoints, String::new())
                    }
                };
                let (when, subject) = match chosen {
                    Chosen::Rule(when, subject) => (when, subject),
                    Chosen::Again => continue,
                    Chosen::Back => continue 'behavior,
                    Chosen::GiveUp => return false,
                };
                let prompts = match behavior {
                    Behavior::CriticalHitPoints => [String::new(), String::new()],
                    Behavior::Always => [
                        format!("Choose a color {subject}:"),
                        format!("Choose attribute {subject}:"),
                    ],
                    _ => [
                        format!("Choose a color for {subject}:"),
                        format!("Choose attribute for {subject}:"),
                    ],
                };
                let (color, attributes) = loop {
                    let Some(color) = self.ask_color(Some(&prompts[0]), NO_COLOR) else {
                        // Back to the value where there is one to ask for,
                        // else to the behavior.
                        let has_value = matches!(behavior, Behavior::Percent | Behavior::Number)
                            || (behavior == Behavior::Changed
                                && STATUS_FIELDS[field].kind != StatusValueKind::Str);
                        if !has_value {
                            continue 'behavior;
                        }
                        break (None, 0);
                    };
                    if let Some(attributes) = self.ask_highlight_attributes(&prompts[1]) {
                        break (Some(color), attributes);
                    }
                };
                let Some(color) = color else {
                    continue;
                };
                let style = color | attributes << 8;
                if behavior == Behavior::Conditions {
                    self.interface.style_conditions(conditions, attributes);
                    self.interface.color_conditions(conditions, color);
                    let names = condition_names(conditions);
                    let style = style_text(style);
                    self.print_message(&format!("Added hilite condition/{names}/{style}"));
                } else {
                    self.add_chosen_highlight(HighlightRule { field, when, style });
                }
                self.reset_status_highlights();
                return true;
            }
        }
    }

    /// Asks for the attributes of a highlight. Without a prompt, only one can
    /// be chosen, and C takes its number as if it were attribute bits (UB-093,
    /// bug-compatible with C).
    fn ask_highlight_attributes(&mut self, prompt: &str) -> Option<i32> {
        if prompt.is_empty() {
            self.ask_attribute(Some(prompt), TextAttribute::NONE.0)
        } else {
            self.ask_attributes(prompt)
        }
    }

    /// Adds `rule`, or, for the titles of both sexes, one for each.
    /// C: botl.c:status_hilite_menu_add()
    fn add_chosen_highlight(&mut self, rule: HighlightRule) {
        let titles = match &rule.when {
            When::Text(text) if rule.field == BL_TITLE => text.split_once(" or "),
            _ => None,
        };
        let rules = match titles {
            Some((first, second)) => [first, second]
                .map(|text| HighlightRule {
                    when: When::Text(text.to_owned()),
                    ..rule.clone()
                })
                .to_vec(),
            None => vec![rule],
        };
        for rule in rules {
            let text = rule.text();
            self.interface.add_highlight_rule(rule);
            self.print_message(&format!("Added hilite {text}"));
        }
    }

    /// Lists the rules for `field`, to remove some or add more. True if that
    /// changes any.
    /// C: botl.c:status_hilite_menu_fld()
    fn edit_field_highlights(&mut self, field: usize) -> bool {
        let of_field = |game: &Self| -> Vec<HighlightLine> {
            let lines = game.interface.highlight_lines().into_iter();
            lines.filter(|line| line.field == field).collect()
        };
        let mut lines = of_field(self);
        if lines.is_empty() {
            if !self.add_highlight(field) {
                return false;
            }
            lines = of_field(self);
        }
        let name = STATUS_FIELDS[field].name;
        let none = format!("No current hilites for {name}");
        let mut choices: Vec<_> = lines
            .iter()
            .map(|line| MenuChoice::new(0, &line.text))
            .collect();
        if lines.is_empty() {
            choices.push(MenuChoice::text(&none));
        }
        choices.push(MenuChoice::text(""));
        let remove = (!lines.is_empty()).then(|| {
            choices.push(MenuChoice {
                flags: MENU_ITEMFLAGS_SKIPINVERT,
                ..MenuChoice::new(b'X', "Remove selected hilites")
            });
            choices.len() - 1
        });
        let add = (field != BL_SCORE).then(|| {
            choices.push(MenuChoice {
                flags: MENU_ITEMFLAGS_SKIPINVERT,
                ..MenuChoice::new(b'Z', "Add new hilites")
            });
            choices.len() - 1
        });
        let prompt = format!("Current {name} hilites:");
        let (window, picks) = self.open_choice_menu(&choices, &prompt, PICK_ANY);
        let picks = picks.unwrap_or_default();
        let picked = |line: Option<usize>| line.is_some_and(|line| picks.contains(&line));
        let mut acted = false;
        if picked(remove) {
            for &line in &picks {
                if let Some(line) = lines.get(line) {
                    acted |= self.interface.remove_highlight(line);
                }
            }
        }
        if picked(add) {
            while self.add_highlight(field) {
                acted = true;
            }
        }
        self.destroy_window(window);
        acted
    }

    /// Shows all rules as statements of a configuration file.
    /// C: botl.c:status_hilites_viewall()
    fn show_highlights(&mut self, lines: &[HighlightLine]) {
        let window = self.window.create_window(WindowKind::Text);
        for line in lines {
            let text = format!("OPTIONS=hilite_status: {:.231}", line.text);
            self.window.put_string(window, TextAttribute::NONE, &text);
        }
        self.window.display_window(window, false);
        self.destroy_window(window);
    }

    /// Asks which rules to change. Always true: nothing can go wrong.
    /// C: botl.c:status_hilite_menu()
    /// C: botl.c:status_hilite_linestr_countfield()
    pub(crate) fn edit_status_highlights(&mut self) -> bool {
        loop {
            let lines = self.interface.highlight_lines();
            let mut choices = Vec::new();
            // The field that each line of the menu is for.
            let mut fields = Vec::new();
            if !lines.is_empty() {
                choices.push(MenuChoice::new(0, "View all hilites in config format"));
                choices.push(MenuChoice::text(""));
                fields = vec![None, None];
            }
            let mut texts = Vec::new();
            for info in &STATUS_FIELDS {
                let count = lines.iter().filter(|line| line.field == info.field).count();
                if info.field == BL_SCORE && count == 0 {
                    continue;
                }
                let mut text = if self.options.instance_flags.menu_tab_sep {
                    format!("{}\t", info.name)
                } else {
                    format!("{:<18} ", info.name)
                };
                if count != 0 {
                    text.push_str(&format!("({count} defined)"));
                }
                texts.push(text);
                fields.push(Some(info.field));
            }
            choices.extend(texts.iter().map(|text| MenuChoice::new(0, text)));
            let (window, picks) = self.open_choice_menu(&choices, "Status hilites:", PICK_ONE);
            let picked = picks.and_then(|picks| picks.first().copied());
            if let Some(line) = picked {
                match fields[line] {
                    None => self.show_highlights(&lines),
                    Some(field) => {
                        if self.edit_field_highlights(field) {
                            self.reset_status_highlights();
                        }
                    }
                }
            }
            self.destroy_window(window);
            if picked.is_none() || self.options.instance_flags.debug_fuzzer != 0 {
                if !self.interface.highlight_lines().is_empty()
                    && self.options.instance_flags.highlight_delta == 0
                {
                    self.options.instance_flags.highlight_delta = HIGHLIGHT_TURNS;
                }
                return true;
            }
        }
    }
}

impl Interface {
    /// Removes the rule, or the conditions' styles, of `line`.
    /// C: botl.c:status_hilite_remove()
    fn remove_highlight(&mut self, line: &HighlightLine) -> bool {
        let Some(rule) = &line.rule else {
            self.clear_condition_styles(line.conditions);
            return true;
        };
        let is_it = |other: &std::rc::Rc<HighlightRule>| std::rc::Rc::ptr_eq(rule, other);
        let lines = &mut self.status_lines;
        let Some(at) = lines.rules[line.field].iter().position(is_it) else {
            return false;
        };
        lines.rules[line.field].remove(at);
        if lines.applied_rules[line.field].as_ref().is_some_and(is_it) {
            lines.applied_rules[line.field] = None;
            lines.highlight_ends[line.field] = 0;
        }
        true
    }
}

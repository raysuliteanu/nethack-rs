// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from options.c and coloratt.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2008.
// Copyright (c) Pasi Kallinen, 2024
// NetHack may be freely redistributed.  See license for details.

//! The menus that change options which have more than two values.
//! C: options.c

use super::values::{
    BURDENS, DISCLOSURES, INVENTORY_MODES, INVENTORY_NONE, LOOT_SORTS, MENU_STYLES,
    OBJECT_SYMBOL_CHOICES, PRECAUTIONS, PREVIOUS_MESSAGE_STYLES, RUN_MODES, SIDES, UNLOCK_WAYS,
};
use super::{MESSAGE_TYPES, OptionId, OptionResult};
use crate::display::symbols::GraphicsSet;
use crate::flags::{ColorAttr, MenuStyle, PARANOID_BONES, ParanoidConfirmations};
use crate::game::{Game, Options};
use crate::interface::colors::{attribute_name, collapsed, color_name};
use crate::interface::message::BUFSZ;
use crate::interface::window::TextAttribute;
use crate::interface::window_helpers::{MenuChoice, NO_COLOR, PICK_ANY, PICK_NONE, PICK_ONE};

/// What to do with a list of patterns.
enum ListAction {
    Add,
    /// Only show it.
    List,
    Remove,
}

/// Of the lines picked from a menu for one, the one that the player means: a
/// line that was selected already stays so when another is picked.
fn new_pick(picks: &[usize], selected: Option<usize>) -> Option<usize> {
    match *picks {
        [] => None,
        [first, second, ..] if Some(first) == selected => Some(second),
        [first, ..] => Some(first),
    }
}

impl Game {
    /// Lets the player change option `id` with its menu.
    /// C: options.c:optfn_o_autocomplete()
    /// C: options.c:optfn_o_autopickup_exceptions()
    /// C: options.c:optfn_o_bind_keys()
    /// C: options.c:optfn_o_menu_colors()
    /// C: options.c:optfn_o_message_types()
    /// C: options.c:optfn_o_status_cond()
    /// C: options.c:optfn_o_status_hilites()
    /// C: options.c:handler_pickup_types()
    /// C: options.c:handler_symset()
    pub(super) fn edit_option(&mut self, id: OptionId) -> OptionResult {
        use OptionId as O;
        match id {
            O::AlignMessage | O::AlignStatus => self.edit_window_side(id),
            O::Autounlock => self.edit_autounlock(),
            O::Disclose => self.edit_disclose(),
            O::MenuHeadings => self.edit_menu_headings(),
            O::MenuObjsyms => self.edit_object_symbols(),
            O::Menustyle => self.edit_menu_style(),
            O::MsgWindow => self.edit_previous_message_window(),
            O::NumberPad => self.edit_number_pad(),
            O::ParanoidConfirmation => self.edit_precautions(),
            O::PerminvMode => self.edit_inventory_mode(),
            O::Petattr => self.edit_pet_attribute(),
            O::PickupBurden => self.edit_pickup_burden(),
            // This asks for the types.
            O::PickupTypes => {
                self.parse_options("pickup_types", false, false);
            }
            O::Symset | O::Roguesymset => {
                let set = if id == O::Symset {
                    GraphicsSet::Primary
                } else {
                    GraphicsSet::Rogue
                };
                let changed = self.choose_symbol_set(set);
                self.options.state.needs_redraw = true;
                return if changed {
                    OptionResult::Ok
                } else {
                    OptionResult::Error
                };
            }
            O::Runmode => self.edit_run_mode(),
            O::Sortdiscoveries => {
                self.choose_discoveries_order(false);
            }
            O::Sortloot => self.edit_loot_sort(),
            O::Sortvanquished => self.edit_vanquished_order(),
            O::Versinfo => self.edit_version_parts(),
            O::WhatisCoord => self.edit_position_coordinates(),
            O::WhatisFilter => self.edit_location_filter(),
            O::Windowborders => self.edit_window_borders(),
            O::AutopickupExceptions => self.edit_autopickup_exceptions(),
            O::Autocomplete => self.edit_completions(),
            O::BindKeys => self.edit_key_bindings(),
            O::MenuColors => self.edit_menu_colors(),
            O::MessageTypes => self.edit_message_types(),
            O::StatusCond => {
                if self.edit_conditions() {
                    self.options.state.status[O::CondPrefix as usize].set_by_player = true;
                }
            }
            O::StatusHilites => {
                if !self.edit_status_highlights() {
                    return OptionResult::Error;
                }
                self.note_changed_preference("hilite_status");
            }
            _ => {}
        }
        OptionResult::Ok
    }

    /// Tells the window port that option `name` has changed, if it supports
    /// that.
    pub(super) fn note_changed_preference(&mut self, name: &str) {
        if self.window_supports(name) || self.window_supports_extra(name) {
            self.window.preference_changed(name);
        }
    }

    /// Asks for one of four styles, each described on two lines; `selected` is
    /// what it is now.
    fn choose_style(
        &mut self,
        styles: &[[&str; 3]; 4],
        selected: usize,
        prompt: &str,
    ) -> Option<usize> {
        let separator = self.options.menu_separator();
        let lines = styles.map(|[name, first, second]| {
            [
                format!("{name:<12.12}{separator}{first}"),
                // The spaces are where other lines have "c - ".
                format!("{:4}{:12}{separator}{second}", "", ""),
            ]
        });
        let choices: Vec<MenuChoice> = (lines.iter().enumerate())
            .flat_map(|(at, [first, second])| {
                let choice = MenuChoice {
                    selected: at == selected,
                    ..MenuChoice::new(first.as_bytes()[0], first)
                };
                [choice, MenuChoice::text(second)]
            })
            .collect();
        let picks = self.choose_from_menu(&choices, prompt, PICK_ONE)?;
        new_pick(&picks, Some(2 * selected)).map(|line| line / 2)
    }

    /// C: options.c:handler_menustyle()
    fn edit_menu_style(&mut self) {
        let old = self.flags.menu_style;
        if let Some(style) = self.choose_style(&MENU_STYLES, old.0 as usize, "Select menustyle:") {
            self.flags.menu_style = MenuStyle(style as i8);
        }
        let changed = self.flags.menu_style != old;
        if changed || self.flags.verbose {
            let name = MENU_STYLES[self.flags.menu_style.0 as usize][0];
            let state = changed_or_still(changed);
            self.print_message(&format!("'menustyle' {state} \"{name}\"."));
        }
    }

    /// C: options.c:handler_msg_window()
    fn edit_previous_message_window(&mut self) {
        if self.window.name() != "tty" {
            let port = self.window.name();
            self.print_message(&format!(
                "'msg_window' option is not supported for '{port}'."
            ));
            return;
        }
        let old = self.options.instance_flags.previous_message_window;
        let initials = PREVIOUS_MESSAGE_STYLES.map(|[name, ..]| name.as_bytes()[0] as i8);
        let selected = initials.iter().position(|&c| c == old).unwrap_or(0);
        let prompt = "Select message history display type:";
        if let Some(style) = self.choose_style(&PREVIOUS_MESSAGE_STYLES, selected, prompt) {
            self.options.instance_flags.previous_message_window = initials[style];
        }
        let changed = self.options.instance_flags.previous_message_window != old;
        if changed || self.flags.verbose {
            let name = self.option_text(OptionId::MsgWindow, false);
            let state = changed_or_still(changed);
            self.print_message(&format!("'msg_window' {state} \"{name}\"."));
        }
    }

    /// C: options.c:handler_align_misc()
    fn edit_window_side(&mut self, id: OptionId) {
        let sides = [SIDES[1], SIDES[3], SIDES[0], SIDES[2]];
        let choices = sides.map(|(_, name)| MenuChoice::new(name.as_bytes()[0], name));
        let is_message = id == OptionId::AlignMessage;
        let window = if is_message { "message" } else { "status" };
        let prompt = format!("Select {window} window placement relative to the map:");
        let picks = self.choose_from_menu(&choices, &prompt, PICK_ONE);
        if let Some(&line) = picks.as_deref().and_then(<[usize]>::first) {
            if is_message {
                self.options.instance_flags.wc_align_message = sides[line].0;
            } else {
                self.options.instance_flags.wc_align_status = sides[line].0;
            }
        }
    }

    /// C: options.c:handler_autounlock()
    fn edit_autounlock(&mut self) {
        let old = self.flags.autounlock;
        let separator = self.options.menu_separator();
        let lines = UNLOCK_WAYS.map(|(name, remark)| format!("{name:<10.10}{separator}{remark}"));
        let choices: Vec<MenuChoice> = (lines.iter().enumerate())
            .map(|(bit, line)| MenuChoice {
                selected: old & (1 << bit) != 0,
                ..MenuChoice::new(line.as_bytes()[0], line)
            })
            .collect();
        if let Some(picks) =
            self.choose_from_menu(&choices, "Select 'autounlock' actions:", PICK_ANY)
        {
            self.flags.autounlock = picks.iter().fold(0, |ways, &bit| ways | 1 << bit);
        }
        let changed = self.flags.autounlock != old;
        if (changed || self.flags.verbose) && self.options.state.tells_changes {
            let ways = self.option_text(OptionId::Autounlock, false);
            let state = changed_or_still(changed);
            self.print_message(&format!("'autounlock' {state} '{ways}'."));
        }
    }

    /// C: options.c:handler_disclose()
    fn edit_disclose(&mut self) {
        const NAMES: [&str; 6] = [
            "inventory",
            "attributes",
            "vanquished",
            "genocides",
            "conduct",
            "overview",
        ];
        let settings = self.flags.end_disclose;
        let tabbed = self.options.instance_flags.menu_tab_sep;
        let lines: Vec<String> = (NAMES.iter().zip(DISCLOSURES).zip(&settings))
            .map(|((name, &what), &how)| {
                let (how, what) = (how as u8 as char, what as char);
                if tabbed {
                    format!("{name}\t[{how}{what}]")
                } else {
                    format!("{name:<12}[{how}{what}]")
                }
            })
            .collect();
        let choices: Vec<MenuChoice> = (lines.iter().zip(DISCLOSURES))
            .map(|(line, &what)| MenuChoice::new(what, line))
            .collect();
        let prompt = "Change which disclosure options categories:";
        let picks = self
            .choose_from_menu(&choices, prompt, PICK_ANY)
            .unwrap_or_default();
        for at in picks {
            let now = self.flags.end_disclose[at] as u8;
            // Only these can be sorted.
            let has_order = matches!(DISCLOSURES[at], b'v' | b'g');
            let ways: Vec<(u8, &str)> = [
                (b'-', "Never disclose, without prompting", true),
                (b'+', "Always disclose, without prompting", true),
                (
                    b'#',
                    "Always disclose, pick sort order from menu",
                    has_order,
                ),
                (b'n', "Prompt, with default answer of \"No\"", true),
                (b'y', "Prompt, with default answer of \"Yes\"", true),
                (
                    b'?',
                    "Prompt, with default answer of \"Ask\" to request sort menu",
                    has_order,
                ),
            ]
            .into_iter()
            .filter(|&(.., offered)| offered)
            .map(|(key, text, _)| (key, text))
            .collect();
            let choices: Vec<MenuChoice> = (ways.iter())
                .map(|&(key, text)| MenuChoice {
                    group: key,
                    selected: key == now,
                    ..MenuChoice::new(0, text)
                })
                .collect();
            let prompt = format!("Disclosure options for {}:", NAMES[at]);
            let picks = self.choose_from_menu(&choices, &prompt, PICK_ONE);
            let selected = ways.iter().position(|&(key, _)| key == now);
            if let Some(line) = new_pick(&picks.unwrap_or_default(), selected) {
                self.flags.end_disclose[at] = ways[line].0 as i8;
            }
        }
    }

    /// C: options.c:handler_menu_headings()
    fn edit_menu_headings(&mut self) {
        let old = self.options.instance_flags.menu_headings.clone();
        if let Some(style) = self.ask_style(&old, "How to highlight menu headings:") {
            self.options.instance_flags.menu_headings = style;
            if self.options.instance_flags.perm_invent {
                self.update_inventory();
            }
        }
        self.adjust_menu_prompt_style();
    }

    /// C: options.c:handler_menu_objsyms()
    fn edit_object_symbols(&mut self) {
        let separator = self.options.menu_separator();
        let now = self.options.instance_flags.menu_object_symbols as usize;
        let lines = OBJECT_SYMBOL_CHOICES
            .map(|(name, description)| format!("{name:<12.12}{separator}{description}"));
        let choices: Vec<MenuChoice> = (lines.iter().zip(b'0'..).enumerate())
            .map(|(at, (line, key))| MenuChoice {
                group: line.as_bytes()[0],
                selected: at == now,
                ..MenuChoice::new(key, line)
            })
            .collect();
        let prompt = "Set object symbols in menus to what?";
        let picks = self.choose_from_menu(&choices, prompt, PICK_ONE);
        if let Some(choice) = new_pick(&picks.unwrap_or_default(), Some(now)) {
            self.options.set_menu_object_symbols(choice as i32);
        }
    }

    /// C: options.c:handler_number_pad()
    fn edit_number_pad(&mut self) {
        const MODES: [&str; 6] = [
            " 0 (off)",
            " 1 (on)",
            " 2 (on, MSDOS compatible)",
            " 3 (on, phone-style digit layout)",
            " 4 (on, phone-style layout, MSDOS compatible)",
            "-1 (off, 'z' to move upper-left, 'y' to zap wands)",
        ];
        let choices: Vec<MenuChoice> = (MODES.iter().zip(0u8..))
            .map(|(mode, at)| MenuChoice {
                group: b'0' + at,
                ..MenuChoice::new(b'a' + at, mode)
            })
            .collect();
        let picks = self.choose_from_menu(&choices, "Select number_pad mode:", PICK_ONE);
        if let Some(&line) = picks.as_deref().and_then(<[usize]>::first) {
            self.options
                .set_number_pad_mode(if line == 5 { -1 } else { line as i32 });
            self.options.reset_commands(&self.flags, false);
            let on = self.options.instance_flags.num_pad;
            self.window.use_number_pad(i32::from(on));
        }
    }

    /// C: options.c:handler_paranoid_confirmation()
    fn edit_precautions(&mut self) {
        // The key for the "m" prefix might be another one, or none.
        let prefix = crate::command::command_function("reqmenu");
        let prefix_key = match self.options.key_bindings.command_by_function(prefix) {
            b'm' => None,
            0 => Some("'#reqmenu'".to_owned()),
            key => Some(format!("'{}'", crate::command::visible_control(key))),
        };
        let offered: Vec<(ParanoidConfirmations, u8, String)> = PRECAUTIONS
            .iter()
            .take_while(|known| !known.bit.is_empty())
            .filter(|known| known.bit != PARANOID_BONES || self.options.wizard_mode)
            .map(|known| {
                let explanation = match &prefix_key {
                    Some(key) => known.explanation.replacen("'m'", key, 1),
                    None => known.explanation.to_owned(),
                };
                (known.bit, known.name.as_bytes()[0], explanation)
            })
            .collect();
        let now = self.flags.paranoia_bits;
        let choices: Vec<MenuChoice> = (offered.iter())
            .map(|(bit, key, text)| MenuChoice {
                selected: now.contains(*bit),
                ..MenuChoice::new(*key, text)
            })
            .collect();
        let prompt = "Actions requiring extra confirmation:";
        if let Some(picks) = self.choose_from_menu(&choices, prompt, PICK_ANY) {
            self.flags.paranoia_bits = (picks.iter())
                .fold(ParanoidConfirmations::empty(), |bits, &at| {
                    bits | offered[at].0
                });
        }
    }

    /// C: options.c:handler_perminv_mode()
    fn edit_inventory_mode(&mut self) {
        let was_on = self.options.instance_flags.perm_invent;
        let old = self.options.instance_flags.perminv_mode;
        let widest = if self.window.name() == "tty" { 11 } else { 8 };
        let tabs = self.options.instance_flags.menu_tab_sep;
        let modes: Vec<(u8, &str, String)> = (0u8..)
            .zip(&INVENTORY_MODES)
            .filter_map(|(number, mode)| mode.map(|mode| (number, mode)))
            .map(|(number, [name, _, description])| {
                let line = if tabs {
                    format!("{name}\t{description}")
                } else {
                    format!("{name:<width$}{description}", width = widest)
                };
                (number, name, line)
            })
            .collect();
        let choices: Vec<MenuChoice> = (modes.iter())
            .map(|(number, name, line)| MenuChoice {
                group: b'0' + number,
                selected: *number == old,
                ..MenuChoice::new(name.as_bytes()[0], line)
            })
            .collect();
        let prompt = "Choose permanent inventory mode:";
        let Some(picks) = self.choose_from_menu(&choices, prompt, PICK_ONE) else {
            return;
        };
        let selected = modes.iter().position(|&(number, ..)| number == old);
        let (new, name) = match new_pick(&picks, selected) {
            Some(line) => (modes[line].0, modes[line].1),
            None => (old, modes[selected.unwrap_or(0)].1),
        };
        self.options.instance_flags.perminv_mode = new;
        let description = self.options.inventory_mode_text(false, false);
        let state = changed_or_still(new != old);
        self.print_message(&format!("'perminv_mode' {state} '{name}' ({description})."));
        if new != INVENTORY_NONE && !was_on {
            self.options.instance_flags.perm_invent = self.can_show_permanent_inventory();
        } else if new == INVENTORY_NONE && was_on {
            self.options.instance_flags.perm_invent = false;
        }
        if new != old || self.options.instance_flags.perm_invent != was_on {
            self.options.state.needs_redraw = true;
        }
    }

    /// C: options.c:handler_pickup_burden()
    fn edit_pickup_burden(&mut self) {
        let choices: Vec<MenuChoice> = (BURDENS.iter().zip(b"ubsntl"))
            .map(|(name, &key)| MenuChoice::new(key, name))
            .collect();
        let picks = self.choose_from_menu(&choices, "Select encumbrance level:", PICK_ONE);
        if let Some(&burden) = picks.as_deref().and_then(<[usize]>::first) {
            self.flags.pickup_burden = burden as i32;
        }
    }

    /// C: options.c:handler_runmode()
    fn edit_run_mode(&mut self) {
        let choices = RUN_MODES.map(|name| MenuChoice::new(name.as_bytes()[0], name));
        let picks = self.choose_from_menu(&choices, "Select run/travel display mode:", PICK_ONE);
        if let Some(&mode) = picks.as_deref().and_then(<[usize]>::first) {
            self.flags.runmode = mode as i32;
        }
    }

    /// C: options.c:handler_petattr()
    fn edit_pet_attribute(&mut self) {
        let now = self.options.instance_flags.wc2_petattr;
        if let Some(attribute) = self.ask_attribute(Some("Select pet highlight attribute"), now) {
            self.options.instance_flags.wc2_petattr = attribute;
            self.options.instance_flags.wc_hilite_pet = attribute != TextAttribute::NONE.0;
            if !self.options.state.initial {
                self.options.state.needs_redraw = true;
            }
        }
    }

    /// C: options.c:handler_sortloot()
    fn edit_loot_sort(&mut self) {
        let now = self.flags.sortloot;
        let initials = LOOT_SORTS.map(|name| name.as_bytes()[0]);
        let choices = LOOT_SORTS.map(|name| MenuChoice {
            selected: name.as_bytes()[0] as i8 == now,
            ..MenuChoice::new(name.as_bytes()[0], name)
        });
        let picks = self.choose_from_menu(&choices, "Select loot sorting type:", PICK_ONE);
        let selected = initials.iter().position(|&c| c as i8 == now);
        if let Some(sort) = new_pick(&picks.unwrap_or_default(), selected) {
            self.flags.sortloot = initials[sort] as i8;
            if self.options.instance_flags.perm_invent {
                self.update_inventory();
            }
        }
    }

    /// C: options.c:optfn_sortvanquished()
    fn edit_vanquished_order(&mut self) {
        let old = self.flags.vanquished_sort_mode;
        self.choose_creature_order(true);
        let order = self.option_text(OptionId::Sortvanquished, false);
        let state = if self.flags.vanquished_sort_mode == old {
            "not changed, still"
        } else {
            "changed to"
        };
        self.print_message(&format!("'sortvanquished' {state} \"{order}\"."));
    }

    /// C: options.c:handler_whatis_coord()
    fn edit_position_coordinates(&mut self) {
        const WAYS: [(u8, &str); 5] = [
            (b'c', "compass ('east' or '3s' or '2n,4w')"),
            (b'f', "full compass ('east' or '3south' or '2north,4west')"),
            (b'm', "map <x,y>"),
            (b's', "screen [row,column]"),
            (b'n', "none (no coordinates displayed)"),
        ];
        let now = self.options.instance_flags.position_coordinates;
        let (map_note, screen_note) = if self.flags.verbose {
            (
                "; column 0 unused, off left edge",
                "; column 80 is not used",
            )
        } else {
            ("", "")
        };
        let map = format!("map: upper-left: <1,0>, lower-right: <79,20>{map_note}");
        let screen = format!("screen: upper-left: [02,01], lower-right: [22,79]{screen_note}");
        let mut choices: Vec<MenuChoice> = (WAYS.iter())
            .map(|&(key, text)| MenuChoice {
                selected: i32::from(key) == now,
                ..MenuChoice::new(key, text)
            })
            .collect();
        choices.extend(["", &map].map(MenuChoice::text));
        if self.window.name() != "tty" {
            choices.push(MenuChoice::text(
                "screen: row is offset to accommodate tty interface's use of top line",
            ));
        }
        choices.extend([&*screen, ""].map(MenuChoice::text));
        let prompt = "Select coordinate display when auto-describing a map position:";
        let picks = self.choose_from_menu(&choices, prompt, PICK_ONE);
        let selected = WAYS.iter().position(|&(key, _)| i32::from(key) == now);
        if let Some(way) = new_pick(&picks.unwrap_or_default(), selected) {
            self.options.instance_flags.position_coordinates = i32::from(WAYS[way].0);
        }
    }

    /// C: options.c:handler_whatis_filter()
    fn edit_location_filter(&mut self) {
        let now = self.options.instance_flags.location_filter as usize;
        let mut choices = [
            MenuChoice::new(b'n', "no filtering"),
            MenuChoice::new(b'v', "in view only"),
            MenuChoice::new(b'a', "in same area"),
        ];
        if let Some(choice) = choices.get_mut(now) {
            choice.selected = true;
        }
        let prompt = "Select location filtering when going for next/previous map position:";
        let picks = self.choose_from_menu(&choices, prompt, PICK_ONE);
        if let Some(filter) = new_pick(&picks.unwrap_or_default(), Some(now)) {
            self.options.instance_flags.location_filter = filter as i32;
        }
    }

    /// C: options.c:handler_versinfo()
    fn edit_version_parts(&mut self) {
        let old = self.flags.versinfo;
        let branch = if crate::program::version::GIT_BRANCH.is_some() {
            "development branch"
        } else {
            "(not available)"
        };
        let parts = [
            (1u8, b'n', "version number"),
            (2, b'g', "game name"),
            (4, b'b', branch),
        ];
        let choices = parts.map(|(bit, key, text)| MenuChoice {
            group: b'0' + bit,
            selected: old & u32::from(bit) != 0,
            ..MenuChoice::new(key, text)
        });
        let picks = self.choose_from_menu(&choices, "Select version information flags:", PICK_ANY);
        let picked = picks.unwrap_or_default();
        if !picked.is_empty() {
            self.flags.versinfo = picked
                .iter()
                .fold(0, |all, &at| all | u32::from(parts[at].0));
        }
        let state = if self.flags.versinfo == old {
            "not changed, still"
        } else {
            "changed to"
        };
        let now = self.flags.versinfo;
        self.print_message(&format!("'versinfo' {state} {now}."));
        if now != old && !self.options.state.initial {
            self.options.state.needs_redraw = true;
        }
    }

    /// C: options.c:handler_windowborders()
    fn edit_window_borders(&mut self) {
        const MODES: [&str; 5] = [
            "Off, never show borders",
            "On, always show borders",
            "Auto, on if display is at least (24+2)x(80+2)",
            "On, except forced off for perm_invent",
            "Auto, except forced off for perm_invent",
        ];
        let choices: Vec<MenuChoice> = (MODES.iter().zip(0u8..))
            .map(|(mode, at)| MenuChoice {
                group: b'0' + at,
                ..MenuChoice::new(b'a' + at, mode)
            })
            .collect();
        let picks = self.choose_from_menu(&choices, "Select window borders mode:", PICK_ONE);
        if let Some(&mode) = picks.as_deref().and_then(<[usize]>::first) {
            self.options.instance_flags.wc2_windowborders = mode as i32;
        }
    }

    /// Asks what to do with the player's list of `what`, which has `count`
    /// entries; `None` when done.
    /// C: options.c:handle_add_list_remove()
    fn ask_list_action(&mut self, what: &str, count: usize) -> Option<ListAction> {
        let plural = crate::object::names::grammar::make_plural(what.as_bytes());
        let plural = String::from_utf8_lossy(&plural);
        let add = format!("add new {what}");
        let list = format!("list {plural}");
        let remove = format!("remove existing {what}");
        let mut choices = vec![MenuChoice::new(b'a', &add)];
        if count != 0 {
            choices.push(MenuChoice::new(b'l', &list));
            choices.push(MenuChoice::new(b'r', &remove));
        }
        let exit = choices.len();
        choices.push(MenuChoice {
            selected: true,
            ..MenuChoice::new(b'x', "exit this menu")
        });
        let picks = self.choose_from_menu(&choices, "Do what?", PICK_ONE)?;
        match new_pick(&picks, Some(exit))? {
            line if line == exit => None,
            0 => Some(ListAction::Add),
            1 => Some(ListAction::List),
            _ => Some(ListAction::Remove),
        }
    }

    /// Shows `lines`, the player's list of `what`, and returns those picked if
    /// it is to `remove` some; `None` if the player gives up.
    fn show_list(
        &mut self,
        lines: &[String],
        heading: Option<&str>,
        what: &str,
        remove: bool,
    ) -> Option<Vec<usize>> {
        let mut choices: Vec<MenuChoice> = heading.map(MenuChoice::heading).into_iter().collect();
        let first = choices.len();
        choices.extend(lines.iter().map(|line| MenuChoice {
            selectable: remove,
            ..MenuChoice::new(0, line)
        }));
        let (title, how) = if remove {
            ("Remove which", PICK_ANY)
        } else {
            ("List of", PICK_NONE)
        };
        let picks = self.choose_from_menu(&choices, &format!("{title} {what}"), how)?;
        Some(picks.into_iter().map(|line| line - first).collect())
    }

    /// C: options.c:handler_autopickup_exception()
    /// C: options.c:remove_autopickup_exception()
    /// C: options.c:count_apes()
    fn edit_autopickup_exceptions(&mut self) {
        while let Some(action) = self.ask_list_action(
            "autopickup exception",
            self.options.state.autopickup_exceptions.len(),
        ) {
            if let ListAction::Add = action {
                let pattern = self.ask_line("What new autopickup exception pattern?");
                let pattern = collapsed(&pattern);
                if pattern.starts_with('\x1b') {
                    return;
                }
                if !pattern.is_empty() {
                    let pattern = &pattern[..pattern.floor_char_boundary(BUFSZ - 2)];
                    self.read_autopickup_exception(&format!("\"{pattern}\""));
                }
                continue;
            }
            let lines: Vec<String> = (self.options.state.autopickup_exceptions.iter())
                .map(|exception| {
                    let sign = if exception.pick_up { '<' } else { '>' };
                    format!("\"{sign}{}\"", exception.pattern.text)
                })
                .collect();
            let remove = matches!(action, ListAction::Remove);
            let heading = Some("Always pickup '<'; never pickup '>'");
            let Some(picks) = self.show_list(&lines, heading, "autopickup exceptions", remove)
            else {
                return;
            };
            for at in picks.into_iter().rev() {
                self.options.state.autopickup_exceptions.remove(at);
            }
        }
    }

    /// C: options.c:handler_menu_colors()
    /// C: coloratt.c:free_one_menu_coloring()
    /// C: coloratt.c:count_menucolors()
    fn edit_menu_colors(&mut self) {
        while let Some(action) =
            self.ask_list_action("menucolor", self.options.state.menu_color_rules.len())
        {
            if let ListAction::Add = action {
                let pattern = self.ask_line("What new menucolor pattern?");
                if pattern.starts_with('\x1b') {
                    break;
                }
                if !pattern.is_empty()
                    && self.check_pattern(&pattern, "MENUCOLORS regex")
                    && let Some(color) = self.ask_color(None, NO_COLOR)
                    && let Some(attribute) = self.ask_attribute(None, TextAttribute::NONE.0)
                    && !self.add_menu_color_rule(&pattern, ColorAttr { color, attribute })
                {
                    self.print_message("Error adding the menu color.");
                    self.window.wait_synch();
                }
                continue;
            }
            let lines: Vec<String> = (self.options.state.menu_color_rules.iter())
                .map(|rule| {
                    let style = rule_style_text(&rule.style);
                    let room = BUFSZ - 1 - (style.len() + 3);
                    format!("\"{}\"={style}", shortened(&rule.pattern.text, room))
                })
                .collect();
            let remove = matches!(action, ListAction::Remove);
            let Some(picks) = self.show_list(&lines, None, "menu colors", remove) else {
                // C does not update the inventory after all then.
                return;
            };
            for at in picks.into_iter().rev() {
                self.options.state.menu_color_rules.remove(at);
            }
        }
        if self.options.instance_flags.use_menu_color && self.options.instance_flags.perm_invent {
            self.update_inventory();
        }
    }

    /// C: options.c:handler_msgtype()
    /// C: options.c:free_one_msgtype()
    /// C: options.c:msgtype_count()
    fn edit_message_types(&mut self) {
        while let Some(action) =
            self.ask_list_action("message type", self.options.state.message_rules.len())
        {
            if let ListAction::Add = action {
                let pattern = self.ask_line("What new message pattern?");
                if pattern.starts_with('\x1b') {
                    return;
                }
                if !pattern.is_empty()
                    && self.check_pattern(&pattern, "MSGTYPE regex")
                    && let Some(message_type) = self.ask_message_type()
                    && !self.add_message_rule(message_type, &pattern)
                {
                    self.print_message("Error adding the message type.");
                    self.window.wait_synch();
                }
                continue;
            }
            let lines: Vec<String> = (self.options.state.message_rules.iter())
                .map(|rule| {
                    let start = format!("{:<5} \"", message_type_name(rule.message_type));
                    let room = BUFSZ - start.len() - 2;
                    format!("{start}{}\"", shortened(&rule.pattern.text, room))
                })
                .collect();
            let remove = matches!(action, ListAction::Remove);
            let Some(picks) = self.show_list(&lines, None, "message types", remove) else {
                return;
            };
            for at in picks.into_iter().rev() {
                self.options.state.message_rules.remove(at);
            }
        }
    }

    /// C: options.c:query_msgtype()
    fn ask_message_type(&mut self) -> Option<i32> {
        let types: Vec<(i32, &str)> = (MESSAGE_TYPES.iter())
            .filter_map(|&(_, message_type, description)| Some((message_type, description?)))
            .collect();
        let choices: Vec<MenuChoice> = (types.iter())
            .map(|&(_, description)| MenuChoice::new(0, description))
            .collect();
        let picks = self.choose_from_menu(&choices, "How to show the message", PICK_ONE)?;
        picks.first().map(|&line| types[line].0)
    }
}

impl Options {
    /// The character between the columns of a menu.
    fn menu_separator(&self) -> char {
        if self.instance_flags.menu_tab_sep {
            '\t'
        } else {
            ' '
        }
    }
}

fn changed_or_still(changed: bool) -> &'static str {
    if changed { "changed to" } else { "is still" }
}

/// `text`, with "..." for its end if it is longer than `room`.
fn shortened(text: &str, room: usize) -> String {
    if text.len() > room {
        format!("{}...", &text[..text.floor_char_boundary(room - 3)])
    } else {
        text.to_owned()
    }
}

/// A color and attribute as `MENUCOLOR` takes them.
pub(super) fn rule_style_text(style: &ColorAttr) -> String {
    let color = color_name(style.color);
    if style.attribute == TextAttribute::NONE.0 {
        color.to_owned()
    } else {
        format!("{color}&{}", attribute_name(style.attribute))
    }
}

/// C: options.c:msgtype2name()
pub(super) fn message_type_name(message_type: i32) -> &'static str {
    MESSAGE_TYPES
        .iter()
        .find(|&&(_, known, description)| known == message_type && description.is_some())
        .map_or("", |&(name, ..)| name)
}

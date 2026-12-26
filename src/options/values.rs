// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from options.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2008.
// NetHack may be freely redistributed.  See license for details.

//! Setting each option, and its value as text.
//! C: options.c

use super::{
    FRUIT_NAME_SIZE, MENU_COMMANDS, OptionId, OptionResult, PET_NAME_SIZE, PLAYER_NAME_SIZE,
    RoleChoice, WINDOW_TYPE_SIZE, abbreviates, class_symbols, expand_escapes, has_prefix,
    key_from_text, matches_name, name_up_to_comma, strip_negation, value_of,
};
use crate::display::symbols::{GraphicsSet, SYM_BOULDER, SYM_OFF_O, SYM_OFF_X, WARNCOUNT};
use crate::flags::Flags;
use crate::flags::*;
use crate::game::{Game, HeroExtras, Options};
use crate::interface::colors::{attribute_name, collapsed, style_name};
use crate::interface::window::TextAttribute;
use crate::interface::window_helpers::NO_COLOR;
use crate::object::names::sanitized;
use nethack_data::support::util::{digit, fuzzy_match, leading_integer, letter, lower_char};
use nethack_data::tables::ids::*;

/// The value of an option that has none.
const NONE: &str = "(none)";
/// The value of an option whose default depends on the window port.
const DEFAULT: &str = "default";
const TO_BE_DONE: &str = "(to be done)";

/// C: PILE_LIMIT_DFLT
const DEFAULT_PILE_LIMIT: i32 = 5;

/// The names of `menustyle`'s values, with two lines about each.
/// C: menutype[]
pub(super) const MENU_STYLES: [[&str; 3]; 4] = [
    [
        "traditional",
        "[prompt for object class(es), then",
        " ask y/n for each item in those classes]",
    ],
    [
        "combination",
        "[prompt for object class(es), then",
        " use menu for items in those classes]",
    ],
    [
        "full",
        "[use menu to choose class(es), then",
        " use another menu for items in those]",
    ],
    [
        "partial",
        "[skip class filtering; always",
        " use menu of all available items]",
    ],
];

/// The same for `msg_window`.
/// C: msgwind[]
pub(super) const PREVIOUS_MESSAGE_STYLES: [[&str; 3]; 4] = [
    [
        "single",
        "[show one old message at a time,",
        " most recent first]",
    ],
    [
        "combination",
        "[for consecutive ^P requests, use",
        " 'single' for first two, then 'full']",
    ],
    [
        "full",
        "[show all available messages,",
        " oldest first and most recent last]",
    ],
    [
        "reversed",
        "[show all available messages,",
        " most recent first]",
    ],
];

/// Ways to open a lock, each a bit of `autounlock`.
/// C: unlocktypes[]
pub(super) const UNLOCK_WAYS: [(&str, &str); 4] = [
    ("untrap", "(might fail)"),
    ("apply-key", ""),
    ("kick", "(doors only)"),
    ("force", "(chests/boxes only)"),
];

/// C: burdentype[]
pub(super) const BURDENS: [&str; 6] = [
    "unencumbered",
    "burdened",
    "stressed",
    "strained",
    "overtaxed",
    "overloaded",
];

/// C: runmodes[]
pub(super) const RUN_MODES: [&str; 4] = ["teleport", "run", "walk", "crawl"];

/// C: sortltype[]
pub(super) const LOOT_SORTS: [&str; 3] = ["none", "loot", "full"];

/// What the permanent inventory window shows, by `perminv_mode`: the name of
/// the mode, its other name and what it means. Some numbers have no mode.
/// C: perminv_modes[][]
pub(super) const INVENTORY_MODES: [Option<[&str; 3]>; 9] = [
    Some(["none", "off", "no permanent inventory window"]),
    Some(["all", "on", "all inventory except for gold"]),
    Some(["full", "gold", "full inventory including gold"]),
    None,
    None,
    None,
    None,
    None,
    Some(["in-use", "inuse-only", "subset: items currently in use"]),
];
/// C: InvOptNone, InvOptOn, InvOptInUse
pub(super) const INVENTORY_NONE: u8 = 0;
const INVENTORY_ALL: u8 = 1;
const INVENTORY_IN_USE: u8 = 8;

/// Where menus show the symbols of objects, by `menu_objsyms`.
/// C: objsymvals[]
pub(super) const OBJECT_SYMBOL_CHOICES: [(&str, &str); 6] = [
    ("none", "don't show object symbols in menus"),
    ("headers", "show object symbols in menu header lines"),
    ("entries", "show object symbols in individual menu entries"),
    ("both", "show object symbols in headers and menu entries"),
    (
        "conditional",
        "show objsyms in entries if no headers are shown",
    ),
    (
        "one-or-other",
        "show objsyms in header, in entries if no header",
    ),
];

/// Something that needs more confirmation than others.
/// C: struct paranoia_opts
pub(super) struct Precaution {
    /// C: flagmask
    pub(crate) bit: ParanoidConfirmations,
    /// C: argname
    pub(crate) name: &'static str,
    /// C: argMinLen
    shortest: usize,
    /// Another name, and how much of it must be given.
    /// C: synonym, synMinLen
    other_name: Option<(&'static str, usize)>,
    /// C: explain
    pub(crate) explanation: &'static str,
}

const fn precaution(
    bit: ParanoidConfirmations,
    name: &'static str,
    shortest: usize,
    other_name: Option<(&'static str, usize)>,
    explanation: &'static str,
) -> Precaution {
    Precaution {
        bit,
        name,
        shortest,
        other_name,
        explanation,
    }
}

/// Those that a menu offers, and then "none" and "all" for the configuration
/// file.
/// C: paranoia[]
pub(super) const PRECAUTIONS: [Precaution; 15] = [
    precaution(
        PARANOID_CONFIRM,
        "Confirm",
        1,
        Some(("Paranoia", 2)),
        "for \"yes\" confirmations, require \"no\" to reject",
    ),
    precaution(
        PARANOID_QUIT,
        "quit",
        1,
        Some(("explore", 2)),
        "yes vs y to quit or to enter explore mode",
    ),
    precaution(
        PARANOID_DIE,
        "die",
        1,
        Some(("death", 2)),
        "yes vs y to die (explore mode or debug mode)",
    ),
    precaution(
        PARANOID_BONES,
        "bones",
        1,
        None,
        "yes vs y to save bones data when dying in debug mode",
    ),
    precaution(
        PARANOID_HIT,
        "attack",
        1,
        Some(("hit", 1)),
        "yes vs y to attack a peaceful monster",
    ),
    precaution(
        PARANOID_BREAK_WAND,
        "wand-break",
        2,
        Some(("break-wand", 2)),
        "yes vs y to break a wand via (a)pply",
    ),
    precaution(
        PARANOID_EATING,
        "eat",
        1,
        Some(("continue", 4)),
        "yes vs y to continue eating after first bite when satiated",
    ),
    precaution(
        PARANOID_WERE_CHANGE,
        "Were-change",
        2,
        None,
        "yes vs y to change form when lycanthropy is controllable",
    ),
    precaution(
        PARANOID_PRAY,
        "pray",
        1,
        None,
        "y required to pray (supersedes old \"prayconfirm\" option)",
    ),
    precaution(
        PARANOID_TRAP,
        "trap",
        1,
        Some(("move-trap", 1)),
        "y required to enter known trap unless considered harmless",
    ),
    precaution(
        PARANOID_AUTO_ALL,
        "Autoall",
        2,
        Some(("autoselect-all", 2)),
        "y required to pick filter choice 'A' for menustyle:Full",
    ),
    precaution(
        PARANOID_SWIM,
        "swim",
        1,
        None,
        "'m' prefix necessary to deliberately walk into lava or water",
    ),
    precaution(
        PARANOID_REMOVE,
        "Remove",
        1,
        Some(("Takeoff", 1)),
        "always pick from inventory for Remove and Takeoff",
    ),
    precaution(ParanoidConfirmations::empty(), "none", 4, None, ""),
    precaution(
        ParanoidConfirmations::from_bits_retain(!0),
        "all",
        3,
        None,
        "",
    ),
];

/// What can be disclosed at the end of the game, in the order of
/// `end_disclose`.
/// C: disclosure_options[]
pub(crate) const DISCLOSURES: &[u8; 6] = b"iavgco";

/// C: wcnames[], wcshortnames[]
const WINDOW_NAMES: [(&str, &str); 4] = [
    ("menu", "mnu"),
    ("message", "msg"),
    ("status", "sts"),
    ("text", "txt"),
];

/// The names of C's `MAP_MODE_*`.
const MAP_MODES: [&str; 13] = [
    "tiles",
    "ascii4x6",
    "ascii6x8",
    "ascii8x8",
    "ascii16x8",
    "ascii7x12",
    "ascii8x12",
    "ascii16x12",
    "ascii12x16",
    "ascii10x18",
    "fit_to_screen",
    "ascii_fit_to_screen",
    "tiles_fit_to_screen",
];

/// The number at the start of `text`, as C's `atol()` reads it.
fn leading_long(text: &str) -> i64 {
    let text = text.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let value = digits
        .bytes()
        .take_while(u8::is_ascii_digit)
        .fold(0i64, |value, c| {
            value.saturating_mul(10).saturating_add(i64::from(c - b'0'))
        });
    if negative { -value } else { value }
}

/// The first character of `text` in lower case, or 0.
fn initial(text: &str) -> u8 {
    text.bytes().next().map_or(0, lower_char)
}

/// The name of entry `index` of a role, race, gender or alignment table.
/// C macro: options.c:rolestring()
fn role_choice_name(index: i32, name: impl Fn(usize) -> &'static str) -> &'static str {
    match index {
        0.. => name(index as usize),
        crate::hero::role::ROLE_RANDOM => "random",
        _ => NONE,
    }
}

impl Game {
    /// Sets option `id` as `text`, its name with perhaps a value, asks.
    /// C: options.c:parseoptions()
    /// C: options.c:optfn_altkeyhandling()
    /// C: options.c:optfn_dungeon()
    /// C: options.c:optfn_effects()
    /// C: options.c:optfn_monsters()
    /// C: options.c:optfn_objects()
    /// C: options.c:optfn_traps()
    /// C: options.c:optfn_warnings()
    /// C: options.c:optfn_menuinvertmode()
    /// C: options.c:optfn_msghistory()
    /// C: options.c:optfn_name()
    /// C: options.c:optfn_packorder()
    /// C: options.c:optfn_pile_limit()
    /// C: options.c:optfn_player_selection()
    /// C: options.c:optfn_runmode()
    /// C: options.c:optfn_sortdiscoveries()
    /// C: options.c:optfn_sortloot()
    /// C: options.c:optfn_soundlib()
    /// C: options.c:optfn_statushilites()
    /// C: options.c:optfn_suppress_alert()
    /// C: options.c:optfn_term_cols()
    /// C: options.c:optfn_term_rows()
    /// C: options.c:optfn_tile_file()
    /// C: options.c:optfn_whatis_coord()
    /// C: options.c:optfn_whatis_filter()
    /// C: options.c:optfn_windowcolors()
    /// C: options.c:optfn_windowtype()
    pub(super) fn set_option(&mut self, id: OptionId, negated: bool, text: &str) -> OptionResult {
        use OptionId as O;
        use OptionResult::{Error, Ok};
        let name = id.name();
        let value = value_of(text);
        match id {
            _ if id.info().kind == super::OptionKind::Boolean => {
                return self.set_boolean(id, negated, text);
            }
            O::Role | O::Race | O::Gender | O::Alignment => {
                return self.set_role_option(id, negated, text);
            }
            O::AlignMessage | O::AlignStatus => return self.set_window_side(id, negated, text),
            O::Autounlock => return self.set_autounlock(negated, value),
            O::Boulder => return self.set_boulder(text),
            O::Catname | O::Dogname | O::Horsename => {
                return self.hero_extras.set_pet_name(id, negated, value);
            }
            O::CrashEmail | O::CrashName | O::CrashUrlmax => {
                return self.set_crash_option(id, text);
            }
            O::DecGraphics | O::IbmGraphics => return self.set_old_graphics(id, negated),
            O::Disclose => return self.set_disclose(negated, value),
            O::FontMap
            | O::FontMenu
            | O::FontMessage
            | O::FontStatus
            | O::FontText
            | O::FontSizeMap
            | O::FontSizeMenu
            | O::FontSizeMessage
            | O::FontSizeStatus
            | O::FontSizeText
            | O::FontPrefix => return self.set_font(id, negated, text),
            O::Fruit => return self.set_fruit(negated, text),
            O::Glyph => return self.set_glyph(negated, value),
            O::HiliteStatus => return self.set_status_highlight(negated, value),
            O::MapMode => return self.set_map_mode(negated, text),
            O::MenuDeselectAll
            | O::MenuDeselectPage
            | O::MenuFirstPage
            | O::MenuInvertAll
            | O::MenuInvertPage
            | O::MenuLastPage
            | O::MenuNextPage
            | O::MenuPreviousPage
            | O::MenuSearch
            | O::MenuSelectAll
            | O::MenuSelectPage
            | O::MenuShiftLeft
            | O::MenuShiftRight => return self.set_menu_key(negated, text),
            O::MenuHeadings => return self.set_menu_headings(negated, value),
            O::MenuObjsyms => return self.set_object_symbols(negated, text, value),
            O::Menuinvertmode => {
                if let Some(value) = value {
                    let mode = leading_integer(value);
                    if !(0..=2).contains(&mode) {
                        return self.illegal_value(name, value);
                    }
                    self.options.instance_flags.menuinvertmode = mode;
                }
            }
            O::Menustyle => return self.set_menu_style(negated, text),
            O::MouseSupport => return self.set_mouse_support(negated, text),
            O::MsgWindow => return self.set_previous_message_window(negated, value),
            O::Msghistory => {
                let value = self.startup_value_in(name, text, negated);
                match (negated, value) {
                    (true, None) => self.options.instance_flags.message_history = 0,
                    (false, Some(value)) => {
                        self.options.instance_flags.message_history = leading_integer(value) as u32;
                    }
                    (true, Some(_)) => return self.negated_with_value(name),
                    (false, None) => {}
                }
            }
            O::Name => match self.startup_value_in(name, text, false) {
                Some(value) => {
                    self.hero_extras.player_name = name_up_to_comma(value, PLAYER_NAME_SIZE)
                }
                None => return Error,
            },
            O::NumberPad => return self.set_number_pad(negated, text),
            O::Packorder => {
                let good = value.is_some_and(|value| self.change_inventory_order(value));
                return if good { Ok } else { Error };
            }
            O::ParanoidConfirmation => return self.set_precautions(negated, text),
            O::PerminvMode => return self.set_inventory_mode(negated, text),
            O::Petattr => return self.set_pet_attribute(negated, text),
            O::Pettype => return self.set_pet_type(negated, text),
            O::PickupBurden => return self.set_pickup_burden(text),
            O::PickupTypes => return self.set_pickup_types(negated, text),
            O::PileLimit => {
                let value = self.option_value_in(text, negated);
                self.flags.pile_limit = match (negated, value) {
                    (true, None) => 0,
                    (false, Some(value)) => leading_integer(value),
                    (true, Some(_)) => return self.negated_with_value(name),
                    (false, None) => DEFAULT_PILE_LIMIT,
                };
                if self.flags.pile_limit < 0 {
                    self.flags.pile_limit = DEFAULT_PILE_LIMIT;
                }
            }
            O::PlayerSelection => {
                if let Some(value) = self.option_value_in(text, negated)
                    && !negated
                {
                    self.options.instance_flags.wc_player_selection = if has_prefix(value, "dialog")
                    {
                        0
                    } else if has_prefix(value, "prompt") {
                        1
                    } else {
                        return self.unknown_value(name, value);
                    };
                }
            }
            O::Playmode => return self.set_play_mode_option(negated, value),
            O::Symset | O::Roguesymset => return self.set_symbol_set(id, value),
            O::Runmode => {
                if negated {
                    self.flags.runmode = 0;
                } else if let Some(value) = value {
                    match RUN_MODES.iter().position(|mode| abbreviates(value, mode)) {
                        Some(mode) => self.flags.runmode = mode as i32,
                        None => return self.unknown_value(name, value),
                    }
                } else {
                    self.config_error(&format!("Value is mandatory for {name}"));
                    return Error;
                }
            }
            O::Scores => return self.set_scores(negated, text),
            O::ScrollAmount | O::ScrollMargin | O::TileHeight | O::TileWidth | O::VaryMsgcount => {
                return self.set_window_number(id, negated, text);
            }
            O::Soundlib => {
                // There is only "nosound", which any name ends up as.
                if self.startup_value_in(name, text, false).is_none() {
                    return Error;
                }
            }
            O::Sortdiscoveries => {
                let value = self.startup_value_in(name, text, false);
                let order = match value {
                    _ if negated => b'o',
                    None => return Error,
                    Some(value) => match initial(value) {
                        b'0' | b'o' => b'o',
                        b'1' | b's' => b's',
                        b'2' | b'c' => b'c',
                        b'3' | b'a' => b'a',
                        _ => {
                            self.unknown_value(name, value);
                            return OptionResult::SilentError;
                        }
                    },
                };
                self.flags.discoveries_sort = order as i8;
            }
            O::Sortloot => {
                let Some(value) = self.startup_value_in(name, text, false) else {
                    return Error;
                };
                match initial(value) {
                    c @ (b'n' | b'l' | b'f') => self.flags.sortloot = c as i8,
                    _ => return self.unknown_value(name, value),
                }
            }
            O::Sortvanquished => {
                let value = self.startup_value_in(name, text, false);
                self.flags.vanquished_sort_mode = match value {
                    _ if negated => 0,
                    None => return Error,
                    Some(value) => {
                        let first = value.as_bytes()[0];
                        match b"tdaACcnz".iter().position(|&c| c == first) {
                            Some(order) => order as u8,
                            None if (b'0'..=b'7').contains(&first) => first - b'0',
                            None => {
                                self.unknown_value(name, value);
                                return OptionResult::SilentError;
                            }
                        }
                    }
                };
            }
            O::Statushilites => {
                self.options.instance_flags.highlight_delta = match value {
                    _ if negated => 0,
                    None => 3,
                    Some(value) => match leading_long(value) {
                        turns @ 0.. => turns,
                        _ => 1,
                    },
                };
                if !self.options.state.from_file {
                    self.reset_status_highlights();
                }
            }
            O::Statuslines => return self.set_status_line_count(negated, text),
            O::SuppressAlert => {
                if negated {
                    self.complain_about_negation(name, false);
                    return Error;
                }
                if let Some(value) = value {
                    self.suppress_feature_alerts(value);
                }
            }
            O::TermCols | O::TermRows => {
                if let Some(value) = self.option_value_in(text, negated) {
                    let count = leading_long(value);
                    if !(1..crate::command::LARGEST_INT).contains(&count) {
                        self.config_error(&format!("Invalid {name}: {count}"));
                        return Error;
                    }
                    if id == O::TermCols {
                        self.options.instance_flags.wc2_term_cols = count as i32;
                    } else {
                        self.options.instance_flags.wc2_term_rows = count as i32;
                    }
                }
            }
            O::TileFile => match value {
                Some(value) => self.options.instance_flags.wc_tile_file = Some(value.to_owned()),
                None => return Error,
            },
            O::Versinfo => return self.set_version_parts(negated, text),
            O::Warnings => {
                if !self.set_warning_symbols(text) {
                    return Error;
                }
            }
            O::WhatisCoord => {
                if negated {
                    self.options.instance_flags.position_coordinates = i32::from(b'n');
                } else {
                    let Some(value) = self.startup_value_in(name, text, false) else {
                        return Error;
                    };
                    match initial(value) {
                        c @ (b'n' | b'c' | b'f' | b'm' | b's') => {
                            self.options.instance_flags.position_coordinates = i32::from(c);
                        }
                        _ => return self.unknown_value(name, value),
                    }
                }
            }
            O::WhatisFilter => {
                if negated {
                    self.options.instance_flags.location_filter = 0;
                } else {
                    let Some(value) = self.startup_value_in(name, text, false) else {
                        return Error;
                    };
                    self.options.instance_flags.location_filter = match initial(value) {
                        b'n' => 0,
                        b'v' => 1,
                        b'a' => 2,
                        _ => return self.unknown_value(name, value),
                    };
                }
            }
            O::Windowborders => return self.set_window_borders(negated, text),
            O::Windowcolors => {
                if let Some(value) = self.option_value_in(text, false)
                    && !self.set_window_colors(value)
                {
                    self.config_error(&format!("Could not set {name} '{value}'"));
                    return Error;
                }
            }
            O::Windowtype => {
                if !self.options.instance_flags.window_initialized
                    && !self.options.instance_flags.windowtype_locked
                {
                    let Some(value) = self.startup_value_in(name, text, false) else {
                        return Error;
                    };
                    let chosen = name_up_to_comma(value, WINDOW_TYPE_SIZE);
                    self.options.state.chosen_window_type.clone_from(&chosen);
                    if !self.options.instance_flags.windowtype_deferred {
                        self.choose_window_port(&chosen);
                    }
                }
            }
            O::CondPrefix => return self.set_condition_option(negated, text),
            // Some options are only there so that old files still work, and the
            // "other settings" are statements of their own.
            _ => {}
        }
        Ok
    }

    fn unknown_value(&mut self, name: &str, value: &str) -> OptionResult {
        self.config_error(&format!("Unknown {name} parameter '{value}'"));
        OptionResult::Error
    }

    fn illegal_value(&mut self, name: &str, value: &str) -> OptionResult {
        self.config_error(&format!("Illegal {name} parameter '{value}'"));
        OptionResult::Error
    }

    fn negated_with_value(&mut self, name: &str) -> OptionResult {
        self.complain_about_negation(name, true);
        OptionResult::Error
    }

    /// C: options.c:optfn_role()
    /// C: options.c:optfn_race()
    /// C: options.c:optfn_gender()
    /// C: options.c:optfn_alignment()
    fn set_role_option(&mut self, id: OptionId, negated: bool, text: &str) -> OptionResult {
        use crate::hero::role::{ROLE_NONE, alignment_from_name, gender_from_name};
        use crate::hero::role::{race_from_name, role_from_name};
        let value = match self.parse_role_option(id, negated, text) {
            None => return OptionResult::SilentError,
            Some(RoleChoice::Excluded) => return OptionResult::Ok,
            Some(RoleChoice::Chosen(value)) => value,
        };
        let index = match id {
            OptionId::Role => {
                self.flags.initial_role = role_from_name(&value);
                self.flags.initial_role
            }
            OptionId::Race => {
                self.flags.initial_race = race_from_name(&value);
                self.flags.initial_race
            }
            OptionId::Gender => {
                self.flags.initial_gender = gender_from_name(&value);
                self.flags.initial_gender
            }
            _ => {
                self.flags.initial_alignment = alignment_from_name(&value);
                self.flags.initial_alignment
            }
        };
        if index == ROLE_NONE {
            self.config_error(&format!("Unknown {} '{value}'", id.name()));
            return OptionResult::Error;
        }
        match id {
            OptionId::Gender => self.flags.female = index != 0,
            OptionId::Role => {
                self.hero_extras.role_name = name_up_to_comma(&value, PLAYER_NAME_SIZE)
            }
            _ => {}
        }
        let chosen = self.flags.role_option_name(id);
        self.options.save_role_value(id, chosen);
        OptionResult::Ok
    }

    /// C: options.c:optfn_align_message()
    /// C: options.c:optfn_align_status()
    fn set_window_side(&mut self, id: OptionId, negated: bool, text: &str) -> OptionResult {
        let value = self.option_value_in(text, negated);
        if negated {
            return self.negated_with_value(id.name());
        }
        let Some(value) = value else {
            return OptionResult::Ok;
        };
        let Some(&(side, _)) = SIDES.iter().find(|(_, name)| has_prefix(value, name)) else {
            return self.unknown_value(id.name(), value);
        };
        if id == OptionId::AlignMessage {
            self.options.instance_flags.wc_align_message = side;
        } else {
            self.options.instance_flags.wc_align_status = side;
        }
        OptionResult::Ok
    }

    /// C: options.c:optfn_autounlock()
    fn set_autounlock(&mut self, negated: bool, value: Option<&str>) -> OptionResult {
        let Some(value) = value else {
            self.flags.autounlock = if negated {
                0
            } else {
                crate::flags::AUTOUNLOCK_APPLY_KEY
            };
            return OptionResult::Ok;
        };
        let name = OptionId::Autounlock.name();
        let separator = if value.contains('+') { '+' } else { ' ' };
        let mut none = negated;
        let mut ways = 0;
        // C trims the rest before it looks for a separator, so runs of spaces
        // count once.
        let mut rest = Some(value);
        while let Some(text) = rest {
            let text = text.trim_matches([' ', '\t']);
            let (way, after) = match text.split_once(separator) {
                Some((way, after)) => (way.trim_matches([' ', '\t']), Some(after)),
                None => (text, None),
            };
            rest = after;
            if abbreviates(way, "none") {
                none = true;
                continue;
            }
            let found = UNLOCK_WAYS.iter().position(|(known, _)| {
                abbreviates(way, known)
                    || fuzzy_match(way.as_bytes(), known.as_bytes(), b" -_", true)
            });
            // C then looks at the first character, but only in lower case.
            match found.filter(|_| b"uakf".contains(&way.as_bytes()[0])) {
                Some(at) => ways |= 1 << at,
                None => {
                    self.config_error(&format!("Invalid value for \"{name}\": \"{way}\""));
                    return OptionResult::SilentError;
                }
            }
        }
        if none && ways != 0 {
            self.config_error(&format!(
                "Invalid value combination for \"{name}\": 'none' with some"
            ));
            return OptionResult::SilentError;
        }
        self.flags.autounlock = ways;
        OptionResult::Ok
    }

    /// C: options.c:optfn_boulder()
    fn set_boulder(&mut self, text: &str) -> OptionResult {
        let Some(value) = self.option_value_in(text, false) else {
            return OptionResult::Error;
        };
        let symbol = expand_escapes(value.as_bytes())
            .first()
            .copied()
            .unwrap_or(0);
        let clash = if crate::lua::des::monsters::monster_class_from_char(symbol) != MAXMCLASSES {
            (symbol != 0).then_some("monster")
        } else {
            (b'1'..b'0' + WARNCOUNT as u8)
                .contains(&symbol)
                .then_some("warning")
        };
        // Like C's plain char, whose sign depends on the lane.
        if (symbol as std::ffi::c_char) < b' ' as std::ffi::c_char {
            self.config_error("boulder symbol cannot be a control character");
        } else if let Some(what) = clash {
            let symbol = crate::command::visible_control(symbol);
            self.config_error(&format!(
                "Badoption - boulder symbol '{symbol}' would conflict with a {what} symbol"
            ));
        } else {
            let at = SYM_BOULDER + SYM_OFF_X;
            self.display.symbols.override_primary_symbols[at] = symbol;
            self.display.symbols.override_rogue_symbols[at] = symbol;
            if !self.options.state.initial {
                let set = if self.hero.is_on_rogue_level(&self.topology) {
                    GraphicsSet::Rogue
                } else {
                    GraphicsSet::Primary
                };
                let shown = self.display.symbols.other_symbol(SYM_BOULDER, set);
                if shown != 0 {
                    self.display.symbols.shown_symbols[at] = shown;
                }
                self.options.state.needs_redraw = true;
            }
        }
        OptionResult::Ok
    }

    /// C: options.c:optfn_crash_email()
    /// C: options.c:optfn_crash_name()
    /// C: options.c:optfn_crash_urlmax()
    fn set_crash_option(&mut self, id: OptionId, text: &str) -> OptionResult {
        let Some(value) = self.option_value_in(text, false) else {
            return OptionResult::Error;
        };
        match id {
            OptionId::CrashEmail => self.options.state.crash_email = Some(value.to_owned()),
            OptionId::CrashName => self.options.state.crash_name = Some(value.to_owned()),
            _ => {
                let length = leading_integer(value);
                if length < 75 {
                    self.config_error(&format!(
                        "Invalid value {length} for crash_urlmax.  Minimum value is 75."
                    ));
                    return OptionResult::Error;
                }
                self.options.state.crash_url_length = length;
            }
        }
        OptionResult::Ok
    }

    /// The names that symbol sets had when they were options.
    /// C: options.c:optfn_DECgraphics()
    /// C: options.c:optfn_IBMgraphics()
    fn set_old_graphics(&mut self, id: OptionId, negated: bool) -> OptionResult {
        if negated {
            return OptionResult::Ok;
        }
        let sets: &[(GraphicsSet, &str)] = if id == OptionId::DecGraphics {
            &[(GraphicsSet::Primary, "DECgraphics")]
        } else {
            &[
                (GraphicsSet::Primary, "IBMgraphics"),
                (GraphicsSet::Rogue, "RogueIBM"),
            ]
        };
        let mut failed = None;
        let mut name = sets[0].1;
        for &(set, set_name) in sets {
            if self.display.symbols.sets[set as usize].name.is_some() {
                failed = Some(());
                continue;
            }
            name = set_name;
            self.display.symbols.sets[set as usize].name = Some(name.to_owned());
            if !self.read_symbol_set(set) {
                failed = Some(());
                self.display.clear_symbol_set(set, true);
                break;
            }
        }
        if failed.is_some() {
            self.config_error(&format!("Failure to load symbol set {name}."));
            return OptionResult::Error;
        }
        self.display.switch_symbols(true);
        if id == OptionId::IbmGraphics
            && !self.options.state.initial
            && self.hero.is_on_rogue_level(&self.topology)
        {
            self.assign_graphics(GraphicsSet::Rogue);
        }
        OptionResult::Ok
    }

    /// C: options.c:optfn_disclose()
    fn set_disclose(&mut self, negated: bool, value: Option<&str>) -> OptionResult {
        let name = OptionId::Disclose.name();
        if value.is_some() && negated {
            return self.negated_with_value(name);
        }
        let is = |word: &str| value.is_some_and(|value| value.eq_ignore_ascii_case(word));
        if value.is_none() || is("all") || is("none") {
            let how = if negated || is("none") { b'-' } else { b'y' };
            self.flags.end_disclose[..DISCLOSURES.len()].fill(how as i8);
            return OptionResult::Ok;
        }
        let mut how: Option<u8> = None;
        for symbol in value.unwrap_or_default().chars() {
            let c = match lower_char(symbol as u32 as u8) {
                b'k' => b'v', // Killed.
                b'd' => b'o', // Dungeon.
                c => c,
            };
            if let Some(at) = DISCLOSURES.iter().position(|&known| known == c) {
                // Only lists of monsters can be sorted.
                let how = match how.take() {
                    Some(b'?') if !matches!(c, b'v' | b'g') => b'y',
                    Some(b'#') if !matches!(c, b'v' | b'g') => b'+',
                    Some(how) => how,
                    None => b'+',
                };
                self.flags.end_disclose[at] = how as i8;
            } else if b"yn?+-#".contains(&c) {
                how = Some(c);
            } else if c != b' ' {
                self.config_error(&format!("Unknown {name} parameter '{symbol}'"));
                return OptionResult::Error;
            }
        }
        OptionResult::Ok
    }

    /// C: options.c:pfxfn_font()
    /// C: options.c:wc_set_font_name()
    /// C: options.c:optfn_font_map()
    /// C: options.c:optfn_font_menu()
    /// C: options.c:optfn_font_message()
    /// C: options.c:optfn_font_status()
    /// C: options.c:optfn_font_text()
    /// C: options.c:optfn_font_size_map()
    /// C: options.c:optfn_font_size_menu()
    /// C: options.c:optfn_font_size_message()
    /// C: options.c:optfn_font_size_status()
    /// C: options.c:optfn_font_size_text()
    fn set_font(&mut self, id: OptionId, negated: bool, text: &str) -> OptionResult {
        if id == OptionId::FontPrefix {
            return self.unknown_value("font", text);
        }
        if let Some(size) = self.options.font_size(id) {
            let _ = size;
            if self.options.state.is_duplicate {
                self.complain_about_duplicate(id);
            }
            if !negated && let Some(value) = self.option_value_in(text, false) {
                *self
                    .options
                    .font_size(id)
                    .expect("font_size(id) was Some above") = leading_integer(value);
            }
            return OptionResult::Ok;
        }
        match self.option_value_in(text, false) {
            Some(value) => {
                let flags = &mut self.options.instance_flags;
                let font = match id {
                    OptionId::FontMap => &mut flags.wc_font_map,
                    OptionId::FontMenu => &mut flags.wc_font_menu,
                    OptionId::FontMessage => &mut flags.wc_font_message,
                    OptionId::FontStatus => &mut flags.wc_font_status,
                    _ => &mut flags.wc_font_text,
                };
                *font = Some(value.to_owned());
                OptionResult::Ok
            }
            None if negated => self.negated_with_value(id.name()),
            None => OptionResult::Ok,
        }
    }

    /// C: options.c:optfn_fruit()
    fn set_fruit(&mut self, negated: bool, text: &str) -> OptionResult {
        let value = self.option_value_in(text, negated || !self.options.state.initial);
        let mut replaced = None;
        let name = match (negated, value) {
            (true, Some(_)) => return self.negated_with_value("fruit"),
            (true, None) => String::new(),
            (false, None) => return OptionResult::Error,
            (false, Some(value)) => {
                let name = collapsed(value);
                if !self.options.state.initial
                    && let Err(highest) = self.catalog.fruit_from_name(name.as_bytes(), false)
                {
                    if !self.flags.made_fruit {
                        replaced = self
                            .catalog
                            .fruit_from_name(self.catalog.player_fruit.as_bytes(), false)
                            .ok();
                    }
                    if replaced.is_none() && highest >= 100 {
                        self.config_error("Doing that so many times isn't very fruitful.");
                        return OptionResult::Ok;
                    }
                }
                name
            }
        };
        self.catalog.player_fruit = sanitized(&name_up_to_comma(&name, FRUIT_NAME_SIZE));
        if self.catalog.player_fruit.is_empty() {
            self.catalog.player_fruit = "slime mold".to_owned();
        }
        if !self.options.state.initial {
            let name = self.catalog.player_fruit.clone();
            self.set_player_fruit(&name, replaced);
            if self.options.state.tells_changes {
                self.print_message(&format!("Fruit is now \"{}\".", self.catalog.player_fruit));
            }
        }
        OptionResult::Ok
    }

    /// C: options.c:optfn_glyph()
    fn set_glyph(&mut self, negated: bool, value: Option<&str>) -> OptionResult {
        let Some(value) = value else {
            return OptionResult::Error;
        };
        if negated {
            return self.negated_with_value("glyph");
        }
        if self.add_glyph_customization(&collapsed(value)) {
            OptionResult::Ok
        } else {
            OptionResult::Error
        }
    }

    /// C: options.c:optfn_hilite_status()
    fn set_status_highlight(&mut self, negated: bool, value: Option<&str>) -> OptionResult {
        match value {
            Some(_) if negated => self.interface.clear_status_highlights(),
            None => {
                self.config_error("Value is mandatory for hilite_status");
                return OptionResult::Error;
            }
            Some(value) => {
                if !self.parse_status_highlight(value, self.options.state.from_file) {
                    return OptionResult::Error;
                }
            }
        }
        OptionResult::Ok
    }

    /// C: options.c:optfn_map_mode()
    fn set_map_mode(&mut self, negated: bool, text: &str) -> OptionResult {
        let name = OptionId::MapMode.name();
        let value = self.option_value_in(text, negated);
        if negated {
            return self.negated_with_value(name);
        }
        let Some(value) = value else {
            return OptionResult::Ok;
        };
        let found = if value.eq_ignore_ascii_case("tiles") {
            Some(0)
        } else {
            MAP_MODES[1..]
                .iter()
                .position(|mode| has_prefix(value, mode))
                .map(|at| at + 1)
        };
        self.options.instance_flags.wc_map_mode = match found {
            // Two names for the same.
            Some(11) => 10,
            Some(12) => 11,
            Some(mode) => mode as i32,
            None => return self.unknown_value(name, value),
        };
        OptionResult::Ok
    }

    /// C: options.c:shared_menu_optfn()
    /// C: options.c:check_misc_menu_command()
    /// C: options.c:spcfn_misc_menu_cmd()
    /// C: options.c:optfn_menu_deselect_all()
    /// C: options.c:optfn_menu_deselect_page()
    /// C: options.c:optfn_menu_first_page()
    /// C: options.c:optfn_menu_invert_all()
    /// C: options.c:optfn_menu_invert_page()
    /// C: options.c:optfn_menu_last_page()
    /// C: options.c:optfn_menu_next_page()
    /// C: options.c:optfn_menu_previous_page()
    /// C: options.c:optfn_menu_search()
    /// C: options.c:optfn_menu_select_all()
    /// C: options.c:optfn_menu_select_page()
    /// C: options.c:optfn_menu_shift_left()
    /// C: options.c:optfn_menu_shift_right()
    fn set_menu_key(&mut self, negated: bool, text: &str) -> OptionResult {
        // Unlike the option itself, the name must be whole.
        let command = MENU_COMMANDS
            .iter()
            .find(|command| matches_name(text, command.name, command.name.len(), true));
        let Some(command) = command else {
            return OptionResult::Error;
        };
        if negated {
            self.complain_about_negation(command.name, false);
            return OptionResult::Error;
        }
        if let Some(value) = self.option_value_in(text, false) {
            let key = key_from_text(value);
            if self.is_reserved_menu_key(key) {
                return OptionResult::Error;
            }
            self.add_menu_key(key, command.key);
        }
        OptionResult::Ok
    }

    /// C: options.c:optfn_menu_headings()
    fn set_menu_headings(&mut self, negated: bool, value: Option<&str>) -> OptionResult {
        let Some(value) = value else {
            self.options.instance_flags.menu_headings = ColorAttr {
                color: NO_COLOR,
                attribute: if negated {
                    TextAttribute::NONE.0
                } else {
                    TextAttribute::INVERSE.0
                },
            };
            return OptionResult::Ok;
        };
        if negated {
            self.negated_with_value(OptionId::MenuHeadings.name());
            return OptionResult::SilentError;
        }
        match self.read_style(value) {
            Some(style) => {
                self.options.instance_flags.menu_headings = style;
                OptionResult::Ok
            }
            None => OptionResult::Error,
        }
    }

    /// C: options.c:optfn_menu_objsyms()
    fn set_object_symbols(
        &mut self,
        negated: bool,
        text: &str,
        value: Option<&str>,
    ) -> OptionResult {
        let choice = match value {
            _ if negated => 0,
            // What the option was called, and did, before.
            None if text.starts_with("use_menu_glyphs") => 2,
            None => 1,
            Some(value) if digit(value.as_bytes()[0]) => {
                let choice = leading_integer(value);
                if choice >= OBJECT_SYMBOL_CHOICES.len() as i32 {
                    return self.illegal_value(OptionId::MenuObjsyms.name(), value);
                }
                choice
            }
            Some(value) => {
                let matches = |&(at, (name, _)): &(usize, &(&str, &str))| {
                    // Four characters are enough.
                    let same = if value.len() >= 4 {
                        abbreviates(value, name)
                    } else {
                        has_prefix(value, name)
                    };
                    same || (at == 5 && has_prefix(value, "one-or-the-other"))
                };
                let mut choices = OBJECT_SYMBOL_CHOICES.iter().enumerate();
                choices.find(matches).map_or(0, |(at, _)| at as i32)
            }
        };
        self.options.set_menu_object_symbols(choice);
        OptionResult::Ok
    }

    /// C: options.c:optfn_menustyle()
    fn set_menu_style(&mut self, negated: bool, text: &str) -> OptionResult {
        let needs_value = text.len() > 5 && !negated;
        let value = self.option_value_in(text, !needs_value);
        let first = match value {
            Some(value) => initial(value),
            None if needs_value => return OptionResult::Error,
            None if negated => b'n',
            None => b'f',
        };
        self.flags.menu_style = match first {
            b'n' | b't' => MENU_TRADITIONAL,
            b'c' => MENU_COMBINATION,
            b'f' => MENU_FULL,
            b'p' => MENU_PARTIAL,
            _ => {
                return self.unknown_value(OptionId::Menustyle.name(), value.unwrap_or_default());
            }
        };
        OptionResult::Ok
    }

    /// C: options.c:optfn_mouse_support()
    fn set_mouse_support(&mut self, negated: bool, text: &str) -> OptionResult {
        let is_old_form = text.len() <= 13;
        match self.option_value_in(text, is_old_form || !self.options.state.initial) {
            None => {
                if is_old_form || negated || self.options.state.initial {
                    self.options.instance_flags.wc_mouse_support = i32::from(!negated);
                }
            }
            Some(value) => {
                let mode = leading_integer(value);
                if !(0..=2).contains(&mode) || (mode == 0 && !value.starts_with('0')) {
                    return self.illegal_value(OptionId::MouseSupport.name(), value);
                }
                self.options.instance_flags.wc_mouse_support = mode;
            }
        }
        OptionResult::Ok
    }

    /// C: options.c:optfn_msg_window()
    fn set_previous_message_window(&mut self, negated: bool, value: Option<&str>) -> OptionResult {
        let name = OptionId::MsgWindow.name();
        let style = match value {
            None if negated => b's',
            None => b'f',
            Some(_) if negated => return self.negated_with_value(name),
            Some(value) => initial(value),
        };
        if !b"scfr".contains(&style) {
            return self.unknown_value(name, value.unwrap_or_default());
        }
        self.options.instance_flags.previous_message_window = style as i8;
        OptionResult::Ok
    }

    /// C: options.c:optfn_number_pad()
    fn set_number_pad(&mut self, negated: bool, text: &str) -> OptionResult {
        let name = OptionId::NumberPad.name();
        let is_old_form = text.len() <= 10;
        match self.option_value_in(text, is_old_form || !self.options.state.initial) {
            None => {
                if is_old_form || negated || self.options.state.initial {
                    self.options.instance_flags.num_pad = !negated;
                    self.options.instance_flags.num_pad_mode = 0;
                }
            }
            Some(_) if negated => return self.negated_with_value(name),
            Some(value) => {
                let mode = leading_integer(value);
                if !(-1..=4).contains(&mode) || (mode == 0 && !value.starts_with('0')) {
                    return self.illegal_value(name, value);
                }
                self.options.set_number_pad_mode(mode);
            }
        }
        self.options.reset_commands(&self.flags, false);
        let on = self.options.instance_flags.num_pad;
        self.window.use_number_pad(i32::from(on));
        OptionResult::Ok
    }

    /// C: options.c:optfn_paranoid_confirmation()
    fn set_precautions(&mut self, negated: bool, text: &str) -> OptionResult {
        let name = OptionId::ParanoidConfirmation.name();
        let value = value_of(text).unwrap_or_default();
        let converted;
        let mut value = if has_prefix(text, "pray") {
            // What the option was before there was more to confirm.
            let not = if negated { "!" } else { "" };
            if !value.is_empty() {
                self.config_error(&format!(
                    "deprecated {not}prayconfirm option takes no parameters (found '{value}')"
                ));
                return OptionResult::SilentError;
            }
            converted = if negated { "-pray" } else { "+pray" };
            self.config_error(&format!(
                "{not}prayconfirm option is deprecated; switching to {name}:{converted}"
            ));
            converted.to_owned()
        } else if negated {
            if value.is_empty() {
                self.flags.paranoia_bits = ParanoidConfirmations::empty();
                return OptionResult::Ok;
            }
            self.config_error(&format!("!{name} does not accept a value"));
            return OptionResult::SilentError;
        } else if value.is_empty() {
            self.config_error(&format!(
                "{name} requires a value; use 'none' to cancel all"
            ));
            return OptionResult::SilentError;
        } else {
            collapsed(value)
        };
        let removes = value.starts_with('-');
        let changes = removes || value.starts_with('+');
        if changes {
            value = value[1..].trim_start_matches(' ').to_owned();
        } else {
            self.flags.paranoia_bits = ParanoidConfirmations::empty();
        }
        let mut rest = Some(&*value);
        while let Some(text) = rest {
            let bytes = text.as_bytes();
            let (excluded, text) = if let Some(text) = text.strip_prefix('!') {
                (true, text.strip_prefix(' ').unwrap_or(text))
            } else if bytes.len() > 2
                && lower_char(bytes[0]) == b'n'
                && lower_char(bytes[1]) == b'o'
                && bytes[2] != b'n'
            {
                (true, &text[2..])
            } else {
                (false, text)
            };
            let (word, after) = match text.split_once(' ') {
                Some((word, after)) => (word, Some(after)),
                None => (text, None),
            };
            let found = PRECAUTIONS.iter().find(|known| {
                matches_name(word, known.name, known.shortest, false)
                    || known
                        .other_name
                        .is_some_and(|(name, shortest)| matches_name(word, name, shortest, false))
            });
            let bits = &mut self.flags.paranoia_bits;
            match found {
                None => {
                    self.unknown_value(name, word);
                    return OptionResult::SilentError;
                }
                Some(known) if known.bit.is_empty() && changes => {}
                Some(known) if known.bit.is_empty() => *bits = ParanoidConfirmations::empty(),
                Some(known) if removes || excluded => *bits &= !known.bit,
                Some(known) => *bits |= known.bit,
            }
            rest = after;
        }
        OptionResult::Ok
    }

    /// C: options.c:optfn_perminv_mode()
    fn set_inventory_mode(&mut self, negated: bool, text: &str) -> OptionResult {
        let name = OptionId::PerminvMode.name();
        let before = (
            self.options.instance_flags.perm_invent,
            self.options.instance_flags.perminv_mode,
        );
        let mut result = OptionResult::Ok;
        match self.option_value_in(text, negated) {
            Some(_) if negated => {
                self.negated_with_value(name);
                result = OptionResult::SilentError;
            }
            Some(value) => {
                let found = INVENTORY_MODES.iter().enumerate().position(|(at, mode)| {
                    mode.is_some_and(|[mode, other, _]| {
                        abbreviates(value, mode)
                            || abbreviates(value, other)
                            || value.as_bytes()[0] == b'0' + at as u8
                    })
                });
                self.options.instance_flags.perminv_mode =
                    found.map_or(INVENTORY_NONE, |at| at as u8);
                self.options.instance_flags.perm_invent = found.is_some();
                if found.is_none() {
                    self.unknown_value(name, value);
                    result = OptionResult::SilentError;
                }
            }
            None if negated => {
                self.options.instance_flags.perminv_mode = INVENTORY_NONE;
                self.options.instance_flags.perm_invent = false;
            }
            None => {}
        }
        let after = (
            self.options.instance_flags.perm_invent,
            self.options.instance_flags.perminv_mode,
        );
        if !self.options.state.initial && after != before {
            self.options.state.needs_redraw = true;
        }
        result
    }

    /// C: options.c:optfn_petattr()
    fn set_pet_attribute(&mut self, negated: bool, text: &str) -> OptionResult {
        let name = OptionId::Petattr.name();
        match self.option_value_in(text, negated) {
            Some(_) if negated => return self.negated_with_value(name),
            Some(value) => match self.read_attribute(value, false) {
                Some(attribute) => self.options.instance_flags.wc2_petattr = attribute,
                None => return self.unknown_value(name, text),
            },
            None if negated => self.options.instance_flags.wc2_petattr = TextAttribute::NONE.0,
            None => {}
        }
        self.options.instance_flags.wc_hilite_pet =
            self.options.instance_flags.wc2_petattr != TextAttribute::NONE.0;
        if !self.options.state.initial {
            self.options.state.needs_redraw = true;
        }
        OptionResult::Ok
    }

    /// C: options.c:optfn_pettype()
    fn set_pet_type(&mut self, negated: bool, text: &str) -> OptionResult {
        match self.startup_value_in(OptionId::Pettype.name(), text, negated) {
            Some(value) => {
                self.hero_extras.preferred_pet = match initial(value) {
                    b'd' => b'd',
                    b'c' | b'f' => b'c',
                    b'h' | b'q' => b'h',
                    b'n' => b'n',
                    b'r' | b'*' => 0,
                    _ => {
                        self.config_error(&format!("Unrecognized pet type '{value}'."));
                        return OptionResult::Error;
                    }
                };
            }
            None if negated => self.hero_extras.preferred_pet = b'n',
            None => {}
        }
        OptionResult::Ok
    }

    /// C: options.c:optfn_pickup_burden()
    fn set_pickup_burden(&mut self, text: &str) -> OptionResult {
        let name = OptionId::PickupBurden.name();
        let Some(value) = self.startup_value_in(name, text, false) else {
            return OptionResult::Error;
        };
        self.flags.pickup_burden = match initial(value) {
            b'u' => 0,
            b'b' => 1,
            b's' => 2,
            b'n' => 3,
            b'o' | b't' => 4,
            b'l' => 5,
            _ => return self.unknown_value(name, value),
        };
        OptionResult::Ok
    }

    /// C: options.c:optfn_pickup_types()
    fn set_pickup_types(&mut self, negated: bool, text: &str) -> OptionResult {
        let name = OptionId::PickupTypes.name();
        let is_old_form = text.len() <= 6;
        let before = class_symbols(&self.flags.pickup_types);
        self.flags.pickup_types[0] = 0;
        let mut value = self
            .option_value_in(text, is_old_form || !self.options.state.initial)
            .map(str::to_owned);
        if value.is_none() {
            if is_old_form || negated || self.options.state.initial {
                self.flags.autopickup = !negated;
                return OptionResult::Ok;
            }
            value = Some(self.ask_pickup_types(before));
        }
        if negated {
            return self.negated_with_value(name);
        }
        let value = value.unwrap_or_default();
        let value = value.trim_start_matches(' ');
        if !value.starts_with(['a', 'A']) {
            let mut types: Vec<i8> = Vec::new();
            let mut all_good = true;
            for symbol in value.chars() {
                let class = crate::lua::obj::object_class_from_char(symbol as u32 as i8);
                if class != MAXOCLASSES && !types.contains(&class) {
                    types.push(class);
                } else {
                    all_good = false;
                }
            }
            types.truncate(self.flags.pickup_types.len() - 1);
            types.push(0);
            self.flags.pickup_types[..types.len()].copy_from_slice(&types);
            if !all_good {
                // C shows what is left of the value, which is nothing (UB-084).
                return self.unknown_value(name, "");
            }
        }
        OptionResult::Ok
    }

    /// Asks for the types to pick up, as their symbols; `before` is what they
    /// were.
    /// C: options.c:optfn_pickup_types()
    fn ask_pickup_types(&mut self, before: String) -> String {
        let mut classes = class_symbols(&self.flags.inventory_order);
        if self.flags.menu_style.0 <= 1 {
            let types = if before.is_empty() { "all" } else { &before };
            let name = OptionId::PickupTypes.name();
            let answer = self.ask_line(&format!("New {name}: [{classes} am] ({types})"));
            let had_space = answer.starts_with(' ');
            let answer = collapsed(&answer);
            if answer.starts_with('m') {
                // Asks with a menu after all.
            } else if (answer.is_empty() && !had_space) || answer.starts_with('\x1b') {
                return before;
            } else {
                return answer;
            }
        }
        if self.options.wizard_mode && !classes.contains('.') {
            classes.push('.');
        }
        self.choose_classes("Autopickup what?", true, &classes, &before)
    }

    /// C: options.c:optfn_playmode()
    fn set_play_mode_option(&mut self, negated: bool, value: Option<&str>) -> OptionResult {
        let Some(value) = value.filter(|_| !negated && !self.options.state.is_duplicate) else {
            return OptionResult::Error;
        };
        // Six characters are enough for most.
        let is = |start: &str| has_prefix(value, start);
        let (wizard, explore) = if is("normal") || value.eq_ignore_ascii_case("play") {
            (false, false)
        } else if is("explor") || is("discov") {
            (false, true)
        } else if is("debug") || is("wizard") {
            (true, false)
        } else {
            self.config_error(&format!("Invalid value for \"playmode\":{value}"));
            return OptionResult::Error;
        };
        self.flags.debug = wizard;
        self.flags.explore = explore;
        OptionResult::Ok
    }

    /// C: options.c:optfn_symset()
    /// C: options.c:optfn_roguesymset()
    fn set_symbol_set(&mut self, id: OptionId, value: Option<&str>) -> OptionResult {
        let Some(value) = value else {
            return OptionResult::Error;
        };
        let set = if id == OptionId::Symset {
            GraphicsSet::Primary
        } else {
            GraphicsSet::Rogue
        };
        self.display.symbols.sets[set as usize].name = Some(value.to_owned());
        if !self.read_symbol_set(set) {
            self.display.clear_symbol_set(set, true);
            self.config_error(&format!(
                "Unable to load symbol set \"{value}\" from \"symbols\""
            ));
            return OptionResult::Error;
        }
        if set == GraphicsSet::Primary {
            let has_name = self.display.symbols.sets[set as usize].name.is_some();
            self.display.switch_symbols(has_name);
        } else if !self.options.state.initial && self.hero.is_on_rogue_level(&self.topology) {
            self.assign_graphics(set);
        }
        self.options.state.needs_redraw = true;
        self.options.state.needs_glyph_reset = true;
        self.options.state.symbol_set_changed = true;
        OptionResult::Ok
    }

    /// C: options.c:optfn_scores()
    fn set_scores(&mut self, negated: bool, text: &str) -> OptionResult {
        let name = OptionId::Scores.name();
        let Some(value) = self.option_value_in(text, false) else {
            return OptionResult::Error;
        };
        self.flags.end_top = 0;
        self.flags.end_around = 0;
        self.flags.end_own = false;
        let mut rest = if negated { "" } else { value };
        while !rest.is_empty() {
            let mut excluded = false;
            if let Some(after) = strip_negation(rest) {
                excluded = true;
                rest = after;
            }
            let after_digits = rest.trim_start_matches(|c: char| c.is_ascii_digit());
            let count = if after_digits.len() < rest.len() {
                leading_integer(rest)
            } else {
                1
            };
            rest = after_digits.trim_start_matches(' ');
            let shown = if excluded { 0 } else { count };
            match initial(rest) {
                b't' => self.flags.end_top = shown,
                b'a' => self.flags.end_around = shown,
                b'o' => self.flags.end_own = shown != 0,
                b'n' => {
                    self.flags.end_top = 0;
                    self.flags.end_around = 0;
                    self.flags.end_own = false;
                }
                b'-' if rest.as_bytes().get(1).is_some_and(|&c| digit(c)) => {
                    self.config_error(&format!(
                        "Values for {name}:top and {name}:around must not be negative"
                    ));
                    return OptionResult::SilentError;
                }
                _ => {
                    self.unknown_value(name, rest);
                    return OptionResult::SilentError;
                }
            }
            rest = rest
                .trim_start_matches(|c: char| c.is_ascii() && letter(c as u8))
                .trim_start_matches(' ');
            rest = rest.strip_prefix('/').unwrap_or(rest);
        }
        OptionResult::Ok
    }

    /// C: options.c:optfn_scroll_amount()
    /// C: options.c:optfn_scroll_margin()
    /// C: options.c:optfn_tile_height()
    /// C: options.c:optfn_tile_width()
    /// C: options.c:optfn_vary_msgcount()
    fn set_window_number(&mut self, id: OptionId, negated: bool, text: &str) -> OptionResult {
        let when_negated = match id {
            OptionId::ScrollAmount => 1,
            OptionId::ScrollMargin => 5,
            _ => 0,
        };
        let number = match (negated, self.option_value_in(text, negated)) {
            (true, None) => when_negated,
            (false, Some(value)) => leading_integer(value),
            (true, Some(_)) => return self.negated_with_value(id.name()),
            (false, None) => return OptionResult::Ok,
        };
        let flags = &mut self.options.instance_flags;
        match id {
            OptionId::ScrollAmount => flags.wc_scroll_amount = number,
            OptionId::ScrollMargin => flags.wc_scroll_margin = number,
            OptionId::TileHeight => flags.wc_tile_height = number,
            OptionId::TileWidth => flags.wc_tile_width = number,
            _ => flags.wc_vary_msgcount = number,
        }
        OptionResult::Ok
    }

    /// C: options.c:optfn_statuslines()
    fn set_status_line_count(&mut self, negated: bool, text: &str) -> OptionResult {
        let name = OptionId::Statuslines.name();
        let value = self.option_value_in(text, negated);
        let (count, result) = if negated {
            (2, self.negated_with_value(name))
        } else {
            (value.map_or(0, leading_integer), OptionResult::Ok)
        };
        if !(2..=3).contains(&count) {
            let value = value.unwrap_or_default();
            self.config_error(&format!("'{name}:{value}' is invalid; must be 2 or 3"));
            return OptionResult::SilentError;
        }
        self.options.instance_flags.wc2_statuslines = count;
        if !self.options.state.initial {
            self.options.state.needs_redraw = true;
        }
        result
    }

    /// C: options.c:optfn_versinfo()
    fn set_version_parts(&mut self, negated: bool, text: &str) -> OptionResult {
        let name = OptionId::Versinfo.name();
        if negated {
            self.negated_with_value(name);
            return OptionResult::SilentError;
        }
        let Some(value) = self.option_value_in(text, false) else {
            let default = if crate::program::version::GIT_BRANCH.is_some() {
                crate::program::version::SHOW_BRANCH
            } else {
                crate::program::version::SHOW_NUMBER
            };
            self.config_error(&format!(
                "'{name}' requires a value; defaulting to {default}"
            ));
            return OptionResult::SilentError;
        };
        let parts = leading_integer(value);
        if !(1..=7).contains(&parts) {
            self.config_error(&format!(
                "'{name}' must be one of 1, 2, 4, or the sum of two or all three of those"
            ));
            return OptionResult::SilentError;
        }
        if self.flags.versinfo != parts as u32 && !self.options.state.initial {
            self.options.state.needs_redraw = true;
        }
        self.flags.versinfo = parts as u32;
        OptionResult::Ok
    }

    /// C: options.c:optfn_windowborders()
    fn set_window_borders(&mut self, negated: bool, text: &str) -> OptionResult {
        let name = OptionId::Windowborders.name();
        let mode = match self.option_value_in(text, negated) {
            Some(_) if negated => return self.negated_with_value(name),
            Some(value) => leading_integer(value),
            None => i32::from(!negated),
        };
        if !(0..=4).contains(&mode) {
            self.config_error(&format!("Invalid {name} (should be within 0 to 4): {text}"));
            return OptionResult::SilentError;
        }
        self.options.instance_flags.wc2_windowborders = mode;
        OptionResult::Ok
    }

    /// Sets the colors of windows: `menu white/black message green/yellow`.
    /// False if `text` is malformed.
    /// C: options.c:wc_set_window_colors()
    fn set_window_colors(&mut self, text: &str) -> bool {
        let text = collapsed(text);
        let mut rest = &*text;
        while !rest.is_empty() {
            let Some((window, after)) = rest.split_once(' ') else {
                return false;
            };
            let Some((foreground, after)) = after.split_once('/') else {
                return false;
            };
            let after = after.strip_prefix(' ').unwrap_or(after);
            if after.is_empty() {
                return false;
            }
            let (background, after) = after.split_once(' ').unwrap_or((after, ""));
            rest = after;
            let found = WINDOW_NAMES.iter().position(|(name, short)| {
                window.eq_ignore_ascii_case(name) || window.eq_ignore_ascii_case(short)
            });
            let Some(at) = found else {
                self.config_error(&format!(
                    "windowcolors for unrecognized window type: {window}"
                ));
                continue;
            };
            let color = |text: &str| {
                // C keeps the text unless the color is 0 or more as an int32.
                crate::interface::colors::enhanced_color(text)
                    .filter(|&color| color as i32 >= 0)
                    .map_or_else(
                        || text.to_owned(),
                        crate::interface::colors::enhanced_color_name,
                    )
            };
            let colors = &mut self.options.instance_flags.window_colors[at];
            if !foreground.contains(' ') {
                colors.foreground = Some(color(foreground));
            }
            colors.background = Some(color(background));
            if self.options.state.window_colors_set[at] != 0 {
                self.config_error(&format!(
                    "windowcolors for {} windows specified multiple times",
                    WINDOW_NAMES[at].0
                ));
            }
            self.options.state.window_colors_set[at] += 1;
        }
        true
    }

    /// Turns a boolean option on or off, and does what else that needs.
    /// C: options.c:optfn_boolean()
    fn set_boolean(&mut self, id: OptionId, negated: bool, text: &str) -> OptionResult {
        use super::ChangedBy;
        use OptionId as O;
        let info = id.info();
        let Some(flag) = info.flag else {
            return OptionResult::Ok; // The game does not have it.
        };
        let changed_by = self.options.state.status[id as usize].changed_by;
        if (!self.options.state.initial && changed_by == ChangedBy::InConfig)
            || (self.options.state.initial && changed_by == ChangedBy::WizardOnlyNoFuzzer)
        {
            return OptionResult::Error;
        }
        let mut on = !negated;
        let mut value_length = 0;
        if let Some(value) = value_of(text) {
            if negated {
                self.config_error(&format!(
                    "Negated boolean '{}' should not have a parameter",
                    info.name
                ));
                return OptionResult::SilentError;
            }
            value_length = value.len();
            let number = digit(value.as_bytes()[0]).then(|| leading_integer(value));
            if abbreviates(value, "true")
                || abbreviates(value, "yes")
                || value.eq_ignore_ascii_case("on")
                || number == Some(1)
            {
                on = true;
            } else if abbreviates(value, "false")
                || abbreviates(value, "no")
                || value.eq_ignore_ascii_case("off")
                || number == Some(0)
            {
                on = false;
            } else if !info.value_allowed {
                self.config_error(&format!("'{text}' is not valid for a boolean"));
                return OptionResult::SilentError;
            }
        }
        if id == O::Female {
            return self.set_female(on, text, value_length.max(3));
        }
        if id == O::PermInvent
            && on
            && !self.options.state.initial
            && !self.can_show_permanent_inventory()
        {
            return OptionResult::SilentError;
        }

        *flag(self) = on;

        match id {
            O::Pauper => self.hero.roleplay.nudist = on,
            O::AsciiMap => self.options.instance_flags.wc_tiled_map = !on,
            O::TiledMap => self.options.instance_flags.wc_ascii_map = !on,
            O::HilitePet => {
                if self.window.name() == "tty"
                    && on
                    && self.options.instance_flags.wc2_petattr == TextAttribute::NONE.0
                {
                    self.options.instance_flags.wc2_petattr = TextAttribute::INVERSE.0;
                }
                self.options.state.needs_redraw = true;
            }
            O::Idlecheckpoint => {
                self.print_message(
                    "There is no underlying support for 'idlecheckpoint' compiled in.",
                );
                self.options.instance_flags.idlecheckpoint = false;
                self.options.state.tells_changes = false;
            }
            _ => {}
        }
        if self.options.state.initial {
            return OptionResult::Ok;
        }
        self.after_boolean_change(id);
        if self.options.state.tells_changes {
            let state = if on { "on" } else { "off" };
            self.print_message(&format!("'{}' option toggled {state}.", info.name));
        }
        OptionResult::Ok
    }

    /// The obsolete option `female`, also as `male`. `length` is how much of
    /// the name C compares.
    /// C: options.c:optfn_boolean()
    fn set_female(&mut self, on: bool, text: &str, length: usize) -> OptionResult {
        let is = |name: &str| {
            nethack_data::support::util::compare_ignore_case_n(
                text.as_bytes(),
                name.as_bytes(),
                length as i32,
            ) == 0
        };
        let female = if is("female") { on } else { !on };
        if !is("female") && !is("male") {
            self.flags.female = on;
            return OptionResult::Ok;
        }
        if !self.options.state.initial && self.flags.female != female {
            self.config_error(&format!("'{text}' is not anatomically possible."));
            return OptionResult::SilentError;
        }
        self.flags.female = female;
        self.flags.initial_gender = i32::from(female);
        OptionResult::Ok
    }

    /// What has to be redone once boolean option `id` has changed in the game.
    /// C: options.c:optfn_boolean()
    fn after_boolean_change(&mut self, id: OptionId) {
        use OptionId as O;
        match id {
            O::Terrainstatus | O::Weaponstatus | O::Armorstatus => {
                if id == O::Terrainstatus {
                    self.classify_terrain();
                }
                if !self.window_supports_extra(id.name()) {
                    self.config_error(&format!("'{}' is not supported.", id.name()));
                    return;
                }
                self.status_initialize(true);
                self.display.state.update_status = true;
            }
            O::Showscore | O::Showvers | O::Showexp | O::Time => {
                self.status_initialize(true);
                self.display.state.update_status = true;
            }
            O::Fixinv | O::PriceQuotes | O::Sortpack | O::ImplicitUncursed | O::Wizweight => {
                if !self.flags.invlet_constant {
                    self.hero_extras
                        .reassign_inventory_letters(&mut self.objects);
                }
                self.update_inventory();
            }
            O::LitCorridor | O::DarkRoom => {
                // Squares seen by night vision or lamplight change.
                self.recalculate_vision(2);
                self.display.vision.full_recalc = true;
                if self.options.instance_flags.wc_color {
                    self.options.state.needs_redraw = true;
                }
            }
            O::Wizmgender
            | O::Showrace
            | O::UseInverse
            | O::HilitePile
            | O::PermInvent
            | O::AsciiMap
            | O::TiledMap
            | O::Color => {
                self.options.state.needs_redraw = true;
                self.options.state.needs_glyph_reset = true;
            }
            O::Hitpointbar => {
                self.status_initialize(true);
                self.options.state.needs_redraw = true;
            }
            O::Customcolors => self.options.state.reset_custom_colors = true,
            O::Customsymbols => self.options.state.reset_custom_symbols = true,
            O::Menucolors | O::Guicolor => {
                self.update_inventory();
                self.options.state.needs_prompt_style = true;
            }
            O::MentionDecor => self.options.instance_flags.previous_decor = 0,
            O::RestOnSpace => self.options.update_rest_on_space(&self.flags),
            O::Accessiblemsg => {
                self.interface.message_state.location =
                    nethack_data::support::coord::Coord { x: 0, y: 0 };
            }
            _ => {}
        }
    }

    /// Whether `perm_invent` can be turned on, which also chooses what to show
    /// if that is nothing.
    /// C: options.c:can_set_perm_invent()
    pub(super) fn can_show_permanent_inventory(&mut self) -> bool {
        if !self.window_supports("perm_invent") {
            return false;
        }
        if self.options.instance_flags.perminv_mode == INVENTORY_NONE {
            self.options.instance_flags.perminv_mode = INVENTORY_ALL;
        }
        true
    }

    /// The value of option `id` as the player sees it, or, `for_file`, as it
    /// can be read again; empty if there is nothing to say.
    /// C: options.c:optfn_boolean()
    pub(super) fn option_text(&mut self, id: OptionId, for_file: bool) -> String {
        use OptionId as O;
        let flags = &self.flags;
        let session = &self.options.instance_flags;
        let default_for = |shown: &'static str| if for_file { "" } else { shown };
        let to_be_done = default_for(TO_BE_DONE);
        match id {
            O::Role | O::Race | O::Gender | O::Alignment => {
                if for_file {
                    self.options.role_value_for_file(id).unwrap_or("none")
                } else {
                    self.flags.role_option_name(id)
                }
            }
            O::Autounlock => {
                let ways = (UNLOCK_WAYS.iter().enumerate())
                    .filter(|&(bit, _)| flags.autounlock & (1 << bit) != 0)
                    .map(|(_, &(name, _))| name)
                    .collect::<Vec<_>>();
                return if ways.is_empty() {
                    "none".to_owned()
                } else {
                    ways.join(" + ")
                };
            }
            O::Boulder => {
                let symbol =
                    match self.display.symbols.override_primary_symbols[SYM_BOULDER + SYM_OFF_X] {
                        0 => self.display.symbols.shown_symbols[SYM_OFF_O + ROCK_CLASS as usize],
                        symbol => symbol,
                    };
                return char::from(symbol).to_string();
            }
            O::Catname | O::Dogname | O::Horsename => {
                let name = match id {
                    O::Catname => &self.hero_extras.cat_name,
                    O::Dogname => &self.hero_extras.dog_name,
                    _ => &self.hero_extras.horse_name,
                };
                match &**name {
                    "" if for_file => "none",
                    "" => NONE,
                    name => name,
                }
            }
            O::CrashEmail => self
                .options
                .state
                .crash_email
                .as_deref()
                .unwrap_or_default(),
            O::CrashName => self.options.state.crash_name.as_deref().unwrap_or_default(),
            O::CrashUrlmax => return self.options.state.crash_url_length.to_string(),
            O::Disclose => {
                let parts = DISCLOSURES.iter().zip(&flags.end_disclose);
                return parts
                    .map(|(&what, &how)| format!("{}{}", how as u8 as char, what as char))
                    .collect::<Vec<_>>()
                    .join(" ");
            }
            O::Dungeon | O::Effects | O::Objects | O::Traps | O::Glyph => to_be_done,
            O::MenuDeselectAll
            | O::MenuDeselectPage
            | O::MenuFirstPage
            | O::MenuInvertAll
            | O::MenuInvertPage
            | O::MenuLastPage
            | O::MenuNextPage
            | O::MenuPreviousPage
            | O::MenuSearch
            | O::MenuSelectAll
            | O::MenuSelectPage
            | O::MenuShiftLeft
            | O::MenuShiftRight => to_be_done,
            O::Fruit => &self.catalog.player_fruit,
            O::HiliteStatus if for_file => "",
            O::HiliteStatus if self.interface.status_highlight_count() != 0 => {
                "(see \"status highlight rules\" below)"
            }
            O::HiliteStatus => NONE,
            O::MenuHeadings => return style_name(&session.menu_headings).replace(' ', "-"),
            O::MenuObjsyms => OBJECT_SYMBOL_CHOICES[session.menu_object_symbols as usize].0,
            O::Menuinvertmode => return session.menuinvertmode.to_string(),
            O::Menustyle => MENU_STYLES[flags.menu_style.0 as usize][0],
            O::MsgWindow => match session.previous_message_window as u8 {
                b's' => "single",
                b'c' => "combination",
                b'f' => "full",
                _ => "reversed",
            },
            O::Msghistory => return session.message_history.to_string(),
            O::Name => &self.hero_extras.player_name,
            O::NumberPad => {
                let keys = &self.options.key_bindings;
                let mode = match (keys.num_pad, keys.phone_layout, keys.hack_compatible) {
                    (false, ..) if keys.swap_yz => 5,
                    (false, ..) => 0,
                    (true, false, false) => 1,
                    (true, false, true) => 2,
                    (true, true, false) => 3,
                    (true, true, true) => 4,
                };
                if for_file {
                    return if mode == 5 { -1 } else { mode }.to_string();
                }
                [
                    "0=off",
                    "1=on",
                    "2=on, MSDOS compatible",
                    "3=on, phone-style layout",
                    "4=on, phone layout, MSDOS compatible",
                    "-1=off, y & z swapped",
                ][mode as usize]
            }
            O::Packorder => return class_symbols(&flags.inventory_order),
            O::ParanoidConfirmation => {
                let shown = PRECAUTIONS.iter().take_while(|known| !known.bit.is_empty());
                let names = shown
                    .filter(|known| {
                        flags.paranoia_bits.contains(known.bit)
                            && (known.bit != PARANOID_BONES || self.options.wizard_mode || for_file)
                    })
                    .map(|known| known.name)
                    .collect::<Vec<_>>();
                return if names.is_empty() {
                    "none".to_owned()
                } else {
                    names.join(" ")
                };
            }
            O::PerminvMode => return self.options.inventory_mode_text(for_file, true),
            O::Pettype if for_file => {
                return match self.hero_extras.preferred_pet {
                    0 => String::new(),
                    pet => char::from(pet).to_string(),
                };
            }
            O::Pettype => match self.hero_extras.preferred_pet {
                b'c' => "cat",
                b'd' => "dog",
                b'h' => "horse",
                b'n' => "none",
                _ => "random",
            },
            O::PickupBurden => BURDENS[flags.pickup_burden as usize],
            O::PickupTypes => {
                let types = class_symbols(&flags.pickup_types);
                return if types.is_empty() {
                    "all".to_owned()
                } else {
                    types
                };
            }
            O::PileLimit => return flags.pile_limit.to_string(),
            O::Playmode if flags.debug => "debug",
            O::Playmode if flags.explore => "explore",
            O::Playmode => "normal",
            O::Symset | O::Roguesymset => {
                let set = if id == O::Symset {
                    GraphicsSet::Primary
                } else {
                    GraphicsSet::Rogue
                };
                return self.display.symbol_set_text(set, for_file);
            }
            O::Runmode => RUN_MODES[flags.runmode as usize],
            O::Scores => {
                let mut parts = Vec::new();
                if flags.end_top > 0 {
                    parts.push(format!("{} top", flags.end_top));
                }
                if flags.end_around > 0 {
                    parts.push(format!("{} around", flags.end_around));
                }
                if flags.end_own {
                    parts.push("own".to_owned());
                }
                return if parts.is_empty() {
                    "none".to_owned()
                } else {
                    parts.join("/")
                };
            }
            O::Soundlib => crate::dungeon::ambient_sounds::SOUND_LIBRARY,
            O::Sortdiscoveries => return self.flags.discoveries_order_text(for_file),
            O::Sortloot => LOOT_SORTS
                .into_iter()
                .find(|name| name.as_bytes()[0] as i8 == flags.sortloot)
                .unwrap_or_default(),
            O::Sortvanquished => {
                let (key, description) =
                    crate::command::enlightenment::SORT_ORDERS[flags.vanquished_sort_mode as usize];
                let key = char::from(key);
                return if for_file {
                    key.to_string()
                } else {
                    format!("{key}: {description}")
                };
            }
            O::Statushilites => {
                let turns = session.highlight_delta;
                return match turns {
                    _ if for_file => turns.to_string(),
                    0 => "0 (off: don't highlight status fields)".to_owned(),
                    _ => format!("{turns} (on: highlight status for {turns} turns)"),
                };
            }
            O::SuppressAlert if flags.suppress_alert == 0 => default_for(NONE),
            O::SuppressAlert => {
                return crate::program::version::feature_version_text(flags.suppress_alert);
            }
            O::Versinfo if for_file => return flags.versinfo.to_string(),
            O::Versinfo => {
                let parts = [(2, "name"), (4, "branch"), (1, "number")]
                    .into_iter()
                    .filter(|&(bit, _)| flags.versinfo & bit != 0)
                    .map(|(_, part)| part)
                    .collect::<Vec<_>>()
                    .join("+");
                let version = self.flags.status_version(&self.program, false);
                return format!("{}: {parts} ({version:.99})", self.flags.versinfo);
            }
            O::WhatisCoord => match session.position_coordinates as u8 {
                b'm' => "map",
                b'c' => "compass",
                b'f' => "full compass",
                b's' => "screen",
                _ => "none",
            },
            O::WhatisFilter => match session.location_filter {
                1 => "view",
                2 => "area",
                _ => "none",
            },
            O::AutopickupExceptions => {
                return currently_set(self.options.state.autopickup_exceptions.len());
            }
            O::Autocomplete => return currently_set(self.options.changed_completion_count()),
            O::BindKeys => return currently_set(self.options.key_bindings.bound_by_player()),
            O::MenuColors => return currently_set(self.options.state.menu_color_rules.len()),
            O::MessageTypes => return currently_set(self.options.state.message_rules.len()),
            O::StatusCond if for_file => "",
            O::StatusCond => return currently_set(self.interface.enabled_condition_count()),
            O::StatusHilites => return currently_set(self.interface.status_highlight_count()),
            // The rest are the window port's options, or say nothing.
            _ => return self.window_port_option_text(id, for_file),
        }
        .to_owned()
    }

    /// The value of window-port option `id` (C's `wc_` and `wc2_` options and
    /// `windowtype`) as `option_text()` gives it.
    /// C: options.c:optfn_boolean()
    fn window_port_option_text(&mut self, id: OptionId, for_file: bool) -> String {
        use OptionId as O;
        let session = &self.options.instance_flags;
        let or_default = |number: i32, default: &str| match number {
            0 => default.to_owned(),
            number => number.to_string(),
        };
        let default_for = |shown: &'static str| if for_file { "" } else { shown };
        match id {
            O::AlignMessage => side_name(session.wc_align_message),
            O::AlignStatus => side_name(session.wc_align_status),
            O::FontMap => session.wc_font_map.as_deref().unwrap_or(DEFAULT),
            O::FontMenu => session.wc_font_menu.as_deref().unwrap_or(DEFAULT),
            O::FontMessage => session.wc_font_message.as_deref().unwrap_or(DEFAULT),
            O::FontStatus => session.wc_font_status.as_deref().unwrap_or(DEFAULT),
            O::FontText => session.wc_font_text.as_deref().unwrap_or(DEFAULT),
            O::FontSizeMap => return or_default(session.wc_font_size_map, DEFAULT),
            O::FontSizeMenu => return or_default(session.wc_font_size_menu, DEFAULT),
            O::FontSizeMessage => return or_default(session.wc_font_size_message, DEFAULT),
            O::FontSizeStatus => return or_default(session.wc_font_size_status, DEFAULT),
            O::FontSizeText => return or_default(session.wc_font_size_text, DEFAULT),
            O::MapMode => match session.wc_map_mode {
                mode @ 0..=10 => MAP_MODES[mode as usize],
                _ => DEFAULT,
            },
            O::MouseSupport if for_file => return session.wc_mouse_support.to_string(),
            O::MouseSupport => match session.wc_mouse_support {
                0 => "0=off",
                1 => "1=on, O/S adjusted",
                2 => "2=on, O/S unchanged",
                _ => "",
            },
            O::Petattr => attribute_name(session.wc2_petattr),
            O::PlayerSelection if session.wc_player_selection != 0 => "prompts",
            O::PlayerSelection => "dialog",
            O::ScrollAmount => return or_default(session.wc_scroll_amount, DEFAULT),
            O::ScrollMargin => return or_default(session.wc_scroll_margin, DEFAULT),
            O::Statuslines if !self.window_supports_extra("statuslines") => "unknown",
            O::Statuslines if session.wc2_statuslines < 3 => "2",
            O::Statuslines => "3",
            O::TermCols => return or_default(session.wc2_term_cols, default_for(DEFAULT)),
            O::TermRows => return or_default(session.wc2_term_rows, default_for(DEFAULT)),
            O::TileFile => session
                .wc_tile_file
                .as_deref()
                .unwrap_or(default_for(DEFAULT)),
            O::TileHeight => return or_default(session.wc_tile_height, default_for(DEFAULT)),
            O::TileWidth => return or_default(session.wc_tile_width, default_for(DEFAULT)),
            O::VaryMsgcount => {
                return or_default(session.wc_vary_msgcount, default_for(DEFAULT));
            }
            O::Windowborders if for_file => return session.wc2_windowborders.to_string(),
            O::Windowborders => match session.wc2_windowborders {
                0 => "0=off",
                1 => "1=on",
                2 => "2=auto",
                3 => "3=on, except off for perm_invent",
                4 => "4=auto, except off for perm_invent",
                _ => DEFAULT,
            },
            O::Windowcolors => {
                let windows = WINDOW_NAMES.iter().zip(&session.window_colors);
                return windows
                    .map(|(&(name, short), colors)| {
                        let given = |color: &Option<String>| {
                            color
                                .clone()
                                .filter(|color| !color.is_empty() && color != "def")
                        };
                        let pair = (given(&colors.foreground), given(&colors.background));
                        let window = if pair == (None, None) { short } else { name };
                        let or_default = |color: Option<String>| color.unwrap_or("def".to_owned());
                        format!("{window} {}/{}", or_default(pair.0), or_default(pair.1))
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
            }
            O::Windowtype => self.window.name(),
            _ => "",
        }
        .to_owned()
    }
}

impl Options {
    /// The font size that option `id` sets, if it sets one.
    fn font_size(&mut self, id: OptionId) -> Option<&mut i32> {
        let flags = &mut self.instance_flags;
        match id {
            OptionId::FontSizeMap => Some(&mut flags.wc_font_size_map),
            OptionId::FontSizeMenu => Some(&mut flags.wc_font_size_menu),
            OptionId::FontSizeMessage => Some(&mut flags.wc_font_size_message),
            OptionId::FontSizeStatus => Some(&mut flags.wc_font_size_status),
            OptionId::FontSizeText => Some(&mut flags.wc_font_size_text),
            _ => None,
        }
    }

    /// Sets the flags for `number_pad` value `mode`: -1 swaps y and z, 2 and 4
    /// are as on MS-DOS, and 3 and 4 as on a telephone.
    pub(super) fn set_number_pad_mode(&mut self, mode: i32) {
        self.instance_flags.num_pad = mode > 0;
        self.instance_flags.num_pad_mode = match mode {
            -1 | 2 => 1,
            3 => 2,
            4 => 3,
            _ => 0,
        };
    }

    /// What the permanent inventory window shows; `with_state` also if it is
    /// off.
    /// C: options.c:optfn_perminv_mode()
    pub(super) fn inventory_mode_text(&self, for_file: bool, with_state: bool) -> String {
        let mode = self.instance_flags.perminv_mode;
        let [name, _, description] =
            INVENTORY_MODES[usize::from(mode)].expect("the option is set only to modes with names");
        if for_file {
            return name.to_owned();
        }
        if mode == INVENTORY_NONE || self.instance_flags.perm_invent || !with_state {
            return description.to_owned();
        }
        // Make room to say so.
        let description = if mode == INVENTORY_IN_USE {
            description.replacen(" currently", "", 1)
        } else {
            description.replacen(" inventory", " invent", 1)
        };
        format!("{description} ('perm_invent' is Off)")
    }
}

impl HeroExtras {
    /// C: options.c:petname_optfn()
    /// C: options.c:optfn_catname()
    /// C: options.c:optfn_dogname()
    /// C: options.c:optfn_horsename()
    fn set_pet_name(&mut self, id: OptionId, negated: bool, value: Option<&str>) -> OptionResult {
        if value.is_none() && !negated {
            return OptionResult::Error;
        }
        let value = value.filter(|&value| !negated && value != "none" && value != NONE);
        let name = sanitized(&name_up_to_comma(value.unwrap_or_default(), PET_NAME_SIZE));
        match id {
            OptionId::Catname => self.cat_name = name,
            OptionId::Dogname => self.dog_name = name,
            _ => self.horse_name = name,
        }
        OptionResult::Ok
    }
}

/// C: n_currently_set
fn currently_set(count: usize) -> String {
    format!("({count} currently set)")
}

/// C: ALIGN_LEFT, ALIGN_RIGHT, ALIGN_TOP, ALIGN_BOTTOM
pub(super) const SIDES: [(i32, &str); 4] = [(1, "left"), (3, "top"), (2, "right"), (4, "bottom")];

fn side_name(side: i32) -> &'static str {
    SIDES
        .iter()
        .find(|&&(known, _)| known == side)
        .map_or(DEFAULT, |&(_, name)| name)
}

impl Flags {
    /// What role, race, gender or alignment is chosen.
    fn role_option_name(&self, id: OptionId) -> &'static str {
        use nethack_data::tables::{ALIGNS, GENDERS, RACES, ROLES};
        match id {
            OptionId::Role => role_choice_name(self.initial_role, |i| {
                ROLES[i].name.male.unwrap_or_default()
            }),
            OptionId::Race => {
                role_choice_name(self.initial_race, |i| RACES[i].noun.unwrap_or_default())
            }
            OptionId::Gender => role_choice_name(self.initial_gender, |i| {
                GENDERS[i].adjective.unwrap_or_default()
            }),
            _ => role_choice_name(self.initial_alignment, |i| {
                ALIGNS[i].adjective.unwrap_or_default()
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's wc_set_window_colors() in options.c keeps the text as given
    /// unless check_enhanced_colors() returns a color of 0 or more, so a
    /// "#rrggbb" whose signed parts make a negative int32 stays as written.
    /// set_window_colors() is a method of Game, so this builds one.
    #[test]
    fn window_colors_keep_text_that_scans_negative() {
        let mut game = Game::new(1, 1);
        assert!(game.set_window_colors("menu #-1ff00/#+1+2+3"));
        let colors = &game.options.instance_flags.window_colors[0];
        assert_eq!(colors.foreground.as_deref(), Some("#-1ff00"));
        assert_eq!(colors.background.as_deref(), Some("#010203"));
    }
}

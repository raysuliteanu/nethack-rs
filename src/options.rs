// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from options.c, cfgfiles.c and windows.c.
// The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2008.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) D. Cohrs, 1993.
// NetHack may be freely redistributed.  See license for details.

//! The options that players set in their configuration file, in the
//! environment and in the game: the table of options, and reading them.
//! C: options.c

mod editors;
mod listing;
mod menus;
mod table;
mod values;

use std::rc::Rc;

use crate::display::Display;
use crate::display::symbols::{GraphicsSet, SYM_BOULDER, SYM_OFF_X};
use crate::dungeon::DungeonTopology;
use crate::game::Hero;
use crate::game::{Game, Options};
use crate::interface::colors::{MenuColorRule, collapsed};
use crate::interface::message::BUFSZ;
use crate::interface::window_helpers::{MenuChoice, PICK_ANY, PICK_ONE};
use nethack_data::support::regular_expression::Pattern;
use nethack_data::support::util::{
    compare_ignore_case_n, digit, letter, lower_char, starts_with, upper_char,
};
pub(crate) use table::{OPTION_COUNT, OPTIONS, OptionId};
pub(crate) use values::DISCLOSURES;

/// The longest names, with C's NUL: of the player, a pet, a fruit and a window
/// port.
/// C: PL_NSIZ, PL_PSIZ, PL_FSIZ, WINTYPELEN
pub(crate) const PLAYER_NAME_SIZE: usize = 32;
pub(crate) const PET_NAME_SIZE: usize = 63;
const FRUIT_NAME_SIZE: usize = 32;
const WINDOW_TYPE_SIZE: usize = 16;

/// Whether an option is on or off, has a value, or has a menu of its own.
/// C: enum OptType
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OptionKind {
    Boolean,
    Compound,
    Other,
}

/// Where the simple options menu shows an option; it leaves out `Advanced`.
/// C: enum OptSection
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Section {
    General,
    Behavior,
    Map,
    Status,
    Advanced,
}

/// What can change an option.
/// C: enum optset_restrictions
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum ChangedBy {
    InSystemConfig,
    InConfig,
    #[expect(dead_code, reason = "a value of C's enum that nothing sets yet")]
    ViaProgram,
    ShownInGame,
    InGame,
    WizardOnly,
    WizardOnlyNoFuzzer,
    Hidden,
}

/// The words for an option that is off or on.
/// C: enum menu_terminology_preference
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Term {
    False,
    Off,
    #[expect(dead_code, reason = "a value of C's enum that nothing sets yet")]
    Disabled,
    Excluded,
}

/// One option, as it is built in.
/// C: struct allopt_t
#[derive(Debug)]
pub(crate) struct OptionInfo {
    pub(crate) name: &'static str,
    pub(crate) id: OptionId,
    pub(crate) section: Section,
    /// C: setwhere
    pub(crate) changed_by: ChangedBy,
    /// C: opttyp
    pub(crate) kind: OptionKind,
    /// C: negateok
    pub(crate) can_negate: bool,
    /// C: valok
    pub(crate) value_allowed: bool,
    /// C: dupeok
    pub(crate) duplicates_allowed: bool,
    /// The name is the start of those of several options.
    /// C: pfx
    pub(crate) is_prefix: bool,
    /// C: termpref
    pub(crate) term: Term,
    /// Where a boolean option is kept, if this game has it.
    /// C: addr
    pub(crate) flag: Option<fn(&mut Game) -> &mut bool>,
    pub(crate) alias: Option<&'static str>,
    /// C: descr
    pub(crate) description: Option<&'static str>,
    /// C: initval
    pub(crate) initial: bool,
    /// The option has a menu to change it.
    /// C: has_handler
    pub(crate) has_editor: bool,
}

impl OptionId {
    fn info(self) -> &'static OptionInfo {
        &OPTIONS[self as usize]
    }

    fn name(self) -> &'static str {
        self.info().name
    }
}

/// What can change about an option while the program runs.
/// C: struct allopt_t
#[derive(Clone, Copy, Debug)]
pub(crate) struct OptionStatus {
    /// How much of its name must be given.
    /// C: minmatch
    shortest_match: usize,
    /// C: setwhere
    changed_by: ChangedBy,
    /// How often the file being read has it.
    /// C: dupdetected
    times_seen: u32,
    /// The player has set it, so that `#saveoptions` writes it.
    /// C: opt_set_in_config[]
    pub(crate) set_by_player: bool,
    /// Configuration lines that set it are passed over.
    disregarded: bool,
}

/// Where options are being read from, in the order in which later ones count
/// more.
/// C: enum option_phases
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum OptionPhase {
    #[default]
    NotSet,
    BuiltIn,
    SystemConfig,
    ConfigFile,
    Environment,
    #[expect(dead_code, reason = "a value of C's enum that nothing sets yet")]
    CommandLine,
    Play,
}

/// C: num_opt_phases
const PHASE_COUNT: usize = 7;

/// What came of setting an option.
/// C: enum optn_result
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OptionResult {
    /// It failed, and the player has been told all there is to say.
    SilentError,
    Error,
    Ok,
}

/// Things to pick up, or not, whatever the other options say.
/// C: struct autopickup_exception
#[derive(Clone, Debug)]
pub(crate) struct AutopickupException {
    pub(crate) pattern: Rc<Pattern>,
    /// Pick up what matches.
    /// C: grab
    pub(crate) pick_up: bool,
}

/// How to show messages that match a pattern.
/// C: struct plinemsg_type
#[derive(Clone, Debug)]
pub(crate) struct MessageRule {
    pub(crate) pattern: Rc<Pattern>,
    /// `MSGTYP_*`, or its negative while the rule does not apply.
    pub(crate) message_type: i32,
}

/// The state of the options that is not their values.
#[derive(Debug)]
pub(crate) struct OptionState {
    pub(crate) status: [OptionStatus; OPTION_COUNT],
    /// C: options_array_inited_already
    initialized: bool,
    /// The option being set is in this file twice.
    /// C: duplicate
    is_duplicate: bool,
    /// C: using_alias
    alias_used: bool,
    /// Say what an option was changed to.
    /// C: give_opt_msg
    tells_changes: bool,
    /// The game has not begun.
    /// C: go.opt_initial
    pub(crate) initial: bool,
    /// C: go.opt_from_file
    from_file: bool,
    /// C: go.opt_phase
    pub(crate) phase: OptionPhase,
    /// What to redo once the player has changed options.
    /// C: go.opt_need_redraw
    pub(crate) needs_redraw: bool,
    /// C: go.opt_need_glyph_reset
    pub(crate) needs_glyph_reset: bool,
    /// C: go.opt_reset_customcolors
    reset_custom_colors: bool,
    /// C: go.opt_reset_customsymbols
    reset_custom_symbols: bool,
    /// C: go.opt_need_promptstyle
    needs_prompt_style: bool,
    /// C: go.opt_symset_changed
    pub(crate) symbol_set_changed: bool,
    /// What was given for role, race, gender and alignment in each phase.
    /// C: roleoptvals[][]
    role_values: [[Option<String>; PHASE_COUNT]; 4],
    /// The simple menu explains each option.
    /// C: gs.simple_options_help
    simple_menu_help: bool,
    /// How often the colors of each kind of window were set.
    /// C: wcolors_opt[]
    window_colors_set: [i32; 4],
    /// Keys for menus, and the standard key that each stands for.
    /// C: gm.mapped_menu_cmds[], gm.mapped_menu_op[]
    menu_keys: Vec<(u8, u8)>,
    /// Newest first, as are the next two.
    /// C: ga.apelist
    pub(crate) autopickup_exceptions: Vec<AutopickupException>,
    /// C: gp.plinemsg_types
    pub(crate) message_rules: Vec<MessageRule>,
    /// C: gm.menu_colorings
    pub(crate) menu_color_rules: Vec<MenuColorRule>,
    /// The file with things to start a game in wizard mode with.
    /// C: gw.wizkit
    pub(crate) wizard_kit: String,
    /// C: gc.chosen_windowtype
    pub(crate) chosen_window_type: String,
    /// C: gc.cmdline_windowsys
    pub(crate) command_line_window_type: Option<String>,
    /// C: gc.crash_email, gc.crash_name, gc.crash_urlmax
    crash_email: Option<String>,
    crash_name: Option<String>,
    crash_url_length: i32,
}

impl Default for OptionState {
    fn default() -> Self {
        Self {
            status: std::array::from_fn(|i| OptionStatus {
                shortest_match: 0,
                changed_by: OPTIONS[i].changed_by,
                times_seen: 0,
                set_by_player: false,
                disregarded: false,
            }),
            initialized: false,
            is_duplicate: false,
            alias_used: false,
            tells_changes: true,
            initial: false,
            from_file: false,
            phase: OptionPhase::NotSet,
            needs_redraw: false,
            needs_glyph_reset: false,
            reset_custom_colors: false,
            reset_custom_symbols: false,
            needs_prompt_style: false,
            symbol_set_changed: false,
            role_values: Default::default(),
            simple_menu_help: false,
            window_colors_set: [0; 4],
            menu_keys: Vec::new(),
            autopickup_exceptions: Vec::new(),
            message_rules: Vec::new(),
            menu_color_rules: Vec::new(),
            wizard_kit: String::new(),
            chosen_window_type: String::new(),
            command_line_window_type: None,
            crash_email: None,
            crash_name: None,
            crash_url_length: 0,
        }
    }
}

/// A key that menus understand: the option that changes it, and the key. C also
/// says what each does, which nothing shows.
/// C: menu_cmd_t
struct MenuCommand {
    pub(crate) name: &'static str,
    pub(crate) key: u8,
}

const fn menu_command(name: &'static str, key: u8, _description: &'static str) -> MenuCommand {
    MenuCommand { name, key }
}

/// The standard keys of menus.
/// C: DEF_MENUCH_FIRST_PAGE, DEF_MENUCH_LAST_PAGE, DEF_MENUCH_NEXT_PAGE and so on
pub(crate) const MENU_FIRST_PAGE: u8 = b'^';
pub(crate) const MENU_LAST_PAGE: u8 = b'|';
pub(crate) const MENU_NEXT_PAGE: u8 = b'>';
pub(crate) const MENU_PREVIOUS_PAGE: u8 = b'<';
pub(crate) const MENU_SHIFT_RIGHT: u8 = b'}';
pub(crate) const MENU_SHIFT_LEFT: u8 = b'{';
pub(crate) const MENU_SELECT_ALL: u8 = b'.';
pub(crate) const MENU_UNSELECT_ALL: u8 = b'-';
pub(crate) const MENU_INVERT_ALL: u8 = b'@';
pub(crate) const MENU_SELECT_PAGE: u8 = b',';
pub(crate) const MENU_UNSELECT_PAGE: u8 = b'\\';
pub(crate) const MENU_INVERT_PAGE: u8 = b'~';
pub(crate) const MENU_SEARCH: u8 = b':';

/// C: default_menu_cmd_info[]
const MENU_COMMANDS: [MenuCommand; 13] = [
    menu_command("menu_next_page", MENU_NEXT_PAGE, "Go to next page"),
    menu_command(
        "menu_previous_page",
        MENU_PREVIOUS_PAGE,
        "Go to previous page",
    ),
    menu_command("menu_first_page", MENU_FIRST_PAGE, "Go to first page"),
    menu_command("menu_last_page", MENU_LAST_PAGE, "Go to last page"),
    menu_command(
        "menu_select_all",
        MENU_SELECT_ALL,
        "Select all items in entire menu",
    ),
    menu_command(
        "menu_invert_all",
        MENU_INVERT_ALL,
        "Invert selection for all items",
    ),
    menu_command(
        "menu_deselect_all",
        MENU_UNSELECT_ALL,
        "Unselect all items in entire menu",
    ),
    menu_command(
        "menu_select_page",
        MENU_SELECT_PAGE,
        "Select all items on current page",
    ),
    menu_command(
        "menu_invert_page",
        MENU_INVERT_PAGE,
        "Invert current page's selections",
    ),
    menu_command(
        "menu_deselect_page",
        MENU_UNSELECT_PAGE,
        "Unselect all items on current page",
    ),
    menu_command(
        "menu_search",
        MENU_SEARCH,
        "Search and invert matching items",
    ),
    menu_command(
        "menu_shift_right",
        MENU_SHIFT_RIGHT,
        "Pan current page to right (perm_invent only)",
    ),
    menu_command(
        "menu_shift_left",
        MENU_SHIFT_LEFT,
        "Pan current page to left (perm_invent only)",
    ),
];

/// The names of ways to show a message, how to show it, and what that does
/// for those that the menu has.
/// C: msgtype_names[]
const MESSAGE_TYPES: [(&str, i32, Option<&str>); 6] = [
    (
        "show",
        crate::interface::message::MSGTYP_NORMAL,
        Some("Show message normally"),
    ),
    (
        "hide",
        crate::interface::message::MSGTYP_NOSHOW,
        Some("Hide message"),
    ),
    ("noshow", crate::interface::message::MSGTYP_NOSHOW, None),
    (
        "stop",
        crate::interface::message::MSGTYP_STOP,
        Some("Prompt for more after the message"),
    ),
    ("more", crate::interface::message::MSGTYP_STOP, None),
    (
        "norep",
        crate::interface::message::MSGTYP_NOREP,
        Some("Do not repeat the message"),
    ),
];

/// Where the value in `text` begins, which is after "name:" or "name=".
fn value_start(text: &str) -> Option<usize> {
    text.find([':', '=']).map(|at| at + 1)
}

/// The value in `text`, if there is one.
/// C: options.c:string_for_opt()
fn value_of(text: &str) -> Option<&str> {
    value_start(text)
        .map(|at| &text[at..])
        .filter(|value| !value.is_empty())
}

/// How long the name in `text` is, without a value.
/// C: options.c:length_without_val()
fn name_length(text: &str) -> usize {
    match text.find([':', '=']) {
        Some(at) => text[..at]
            .trim_end_matches(|c: char| c.is_ascii_whitespace())
            .len(),
        None => text.len(),
    }
}

/// Whether `text` is at least `shortest` characters of the start of `name`;
/// with `value_allowed`, whatever follows a colon or equals sign is ignored.
/// C: options.c:match_optname()
pub(crate) fn matches_name(text: &str, name: &str, shortest: usize, value_allowed: bool) -> bool {
    let length = if value_allowed {
        name_length(text)
    } else {
        text.len()
    };
    length >= shortest
        && compare_ignore_case_n(name.as_bytes(), text.as_bytes(), length as i32) == 0
}

/// Whether `text` starts with `prefix`, in any case.
fn has_prefix(text: &str, prefix: &str) -> bool {
    starts_with(text.as_bytes(), prefix.as_bytes(), true)
}

/// Whether `text` is the start of `name`, in any case.
fn abbreviates(text: &str, name: &str) -> bool {
    starts_with(name.as_bytes(), text.as_bytes(), true)
}

/// Takes "!", "no" or "no-" from the start of `text`.
fn strip_negation(text: &str) -> Option<&str> {
    if let Some(rest) = text.strip_prefix('!') {
        return Some(rest);
    }
    if !has_prefix(text, "no") {
        return None;
    }
    let rest = &text[2..];
    Some(rest.strip_prefix('-').unwrap_or(rest))
}

/// The start of `text` up to a comma, as much as fits in `size` bytes with a
/// NUL.
/// C: options.c:nmcpy()
fn name_up_to_comma(text: &str, size: usize) -> String {
    let name = text.split(',').next().unwrap_or_default();
    name[..name.floor_char_boundary(size - 1)].to_owned()
}

/// The value of environment variable `name`, unless it is very long.
/// C: options.c:nh_getenv()
pub(crate) fn environment_variable(name: &str) -> Option<String> {
    let value = std::env::var_os(name)?.to_string_lossy().into_owned();
    (value.len() <= BUFSZ / 2).then_some(value)
}

/// Replaces escapes in `text`: `\n` and the like, `\x41`, `\o101`, `\65`, `^A`
/// and `\mA` for a meta character.
/// C: options.c:escapes()
fn expand_escapes(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text;
    // The number at the start of `rest` in `base`, of at most `most` digits.
    let number = |rest: &mut &[u8], base: u32, most: usize| {
        let mut value = 0u32;
        let mut count = 0;
        while count < most
            && let Some(d) = rest.first().and_then(|&c| char::from(c).to_digit(base))
        {
            value = value.wrapping_mul(base).wrapping_add(d);
            *rest = &rest[1..];
            count += 1;
        }
        value as u8
    };
    while let Some(&first) = rest.first() {
        let is_meta = first == b'\\' && rest.len() > 2 && rest[1].eq_ignore_ascii_case(&b'm');
        if is_meta {
            rest = &rest[2..];
        }
        let is_digit =
            |at: usize, base| rest.get(at).is_some_and(|&c| char::from(c).is_digit(base));
        let value = match *rest {
            [b'^', c, ..] => {
                rest = &rest[2..];
                c & 0x1f
            }
            [b'\\', b'0'..=b'9', ..] => {
                rest = &rest[1..];
                number(&mut rest, 10, 3)
            }
            [b'\\', b'o' | b'O', ..] if is_digit(2, 8) => {
                rest = &rest[2..];
                number(&mut rest, 8, 3)
            }
            [b'\\', b'x' | b'X', ..] if is_digit(2, 16) => {
                rest = &rest[2..];
                number(&mut rest, 16, 2)
            }
            [b'\\', c, ..] => {
                rest = &rest[2..];
                match c {
                    b'n' => b'\n',
                    b't' => b'\t',
                    b'b' => 8,
                    b'r' => b'\r',
                    c => c,
                }
            }
            [c, ..] => {
                rest = &rest[1..];
                c
            }
            [] => break,
        };
        out.push(if is_meta { value | 0x80 } else { value });
    }
    out
}

/// The key that `text` names: itself, `^x`, `C-x`, `M-x`, an escape, three
/// digits, or `<enter>`, `<space>` or `<esc>`; 0 if it names none.
/// C: options.c:txt2key()
fn key_from_text(text: &str) -> u8 {
    const META: u8 = 0x80;
    let text = nethack_data::support::util::trim_spaces(text.as_bytes());
    match text {
        [] => return 0,
        [c] => return *c,
        b"<enter>" => return b'\n',
        b"<space>" => return b' ',
        b"<esc>" => return 0x1b,
        [b'\\', ..] => return expand_escapes(text).first().copied().unwrap_or(0),
        _ => {}
    }
    let mut rest = text;
    let mut meta = 0;
    // "-" after the letter is left out, unless it is the key itself.
    let skip_hyphen = |rest: &mut &[u8]| {
        *rest = &rest[1..];
        if rest[0] == b'-' && rest.len() > 1 {
            *rest = &rest[1..];
        }
    };
    if upper_char(rest[0]) == b'M' {
        skip_hyphen(&mut rest);
        if rest.len() == 1 {
            return META | rest[0];
        }
        meta = META;
    }
    if rest[0] == b'^' || upper_char(rest[0]) == b'C' {
        if rest.len() == 1 {
            return meta | rest[0];
        }
        skip_hyphen(&mut rest);
        return if rest[0] == b'?' {
            meta | 0x7f
        } else {
            meta | (rest[0] & 0x1f)
        };
    }
    if meta != 0 {
        return meta | rest[0];
    }
    if digit(rest[0]) && rest.len() >= 3 && rest[..3].iter().all(|&c| digit(c)) {
        return rest[..3]
            .iter()
            .fold(0u8, |key, c| key.wrapping_mul(10).wrapping_add(c - b'0'));
    }
    0
}

/// The character that `text` stands for in symbols: itself, quoted, or an
/// escape.
/// C: options.c:sym_val()
pub(crate) fn symbol_value(text: &str) -> u8 {
    let bytes = text.as_bytes();
    // C works on a copy of limited length.
    let limited = |text: &[u8]| text[..text.len().min(127)].to_vec();
    let first = |text: &[u8]| expand_escapes(text).first().copied().unwrap_or(0);
    match bytes {
        [] => 0,
        [c] if c.is_ascii_whitespace() => 0,
        [c] | [b'\'', c, b'\''] => *c,
        [b'\'', b'\\', c @ (b'\'' | b'"' | b'\\'), b'\''] => *c,
        [b'\'', rest @ ..] => {
            let rest = limited(rest);
            match rest.iter().rposition(|&c| c == b'\'') {
                Some(end) => first(&rest[..end]),
                None => 0,
            }
        }
        _ => first(&limited(bytes)),
    }
}

/// The symbols of object classes `classes`, up to a 0.
/// C: options.c:oc_to_str()
pub(crate) fn class_symbols(classes: &[i8]) -> String {
    classes
        .iter()
        .take_while(|&&class| class != 0)
        .map(|&class| nethack_data::tables::DEF_OC_SYMS[class as usize].symbol as u8 as char)
        .collect()
}

/// The choice of a role, race, gender or alignment option.
enum RoleChoice {
    /// Anything but what was named.
    Excluded,
    Chosen(String),
}

impl Game {
    /// Sets the options in `text`, separated by commas, the last first. When
    /// the player sets one in the game, it can have commas in its value.
    /// C: options.c:parseoptions()
    pub(crate) fn parse_options(&mut self, text: &str, initial: bool, from_file: bool) -> bool {
        self.options.state.is_duplicate = false;
        self.options.state.alias_used = false;
        self.options.state.initial = initial;
        self.options.state.from_file = from_file;
        let mut all_good = true;
        let mut text = text;
        if initial && let Some((first, rest)) = text.split_once(',') {
            all_good = self.parse_options(rest, initial, from_file);
            text = first;
        }
        if text.len() > BUFSZ / 2 {
            self.config_error(&format!(
                "Option too long, max length is {} characters",
                BUFSZ / 2
            ));
            return false;
        }
        // C's isspace() knows vertical tabs too.
        let is_space = |c: char| c.is_ascii_whitespace() || c == '\x0b';
        text = text.trim_matches(is_space);
        if text.is_empty() {
            self.config_error("Empty statement");
            return false;
        }
        let mut negated = false;
        while let Some(rest) = strip_negation(text) {
            text = rest;
            negated = !negated;
        }

        let Some((id, by_alias)) = self.options.find_option(text) else {
            return self.parse_symbol_option(text, all_good);
        };
        if by_alias {
            self.options.state.alias_used = true;
        }
        let info = id.info();
        let status = self.options.state.status[id as usize];
        if status.disregarded {
            return false;
        }
        if !info.is_prefix && !by_alias && name_length(text) < status.shortest_match {
            // A prefix of several names: C gives up without another word. This
            // cannot happen, since find_option() has checked the length.
            return false;
        }
        if self.options.state.initial && self.options.state.from_file {
            self.options.state.is_duplicate = status.times_seen != 0;
            self.options.state.status[id as usize].times_seen += 1;
        }
        if self.options.state.is_duplicate && !info.duplicates_allowed {
            self.complain_about_duplicate(id);
        }
        if negated && !info.can_negate {
            self.complain_about_negation(id.name(), true);
            return false;
        }
        match self.set_option(id, negated, text) {
            OptionResult::Ok => {
                self.options.state.status[id as usize].set_by_player = true;
                all_good
            }
            OptionResult::Error if info.is_prefix => {
                let name = text.split(':').next().unwrap_or_default();
                self.config_error(&format!("bad option suffix variation '{name}'"));
                false
            }
            OptionResult::Error | OptionResult::SilentError => false,
        }
    }

    /// Takes `text`, which is no option, as a symbol, `S_name:x`.
    /// C: options.c:parseoptions()
    /// C: cfgfiles.c:config_unmatched_ignored()
    fn parse_symbol_option(&mut self, text: &str, all_good: bool) -> bool {
        let is_symbol = text.starts_with("S_") && self.parse_symbols(text, GraphicsSet::Primary);
        if is_symbol {
            self.display.switch_symbols(true);
            self.options.check_gold_symbol(&self.display);
        }
        // While only some options are read, the rest count as unknown and say
        // nothing, symbols that were set included.
        if self.options.config.ignores_unknown {
            return false;
        }
        if is_symbol {
            return all_good;
        }
        self.config_error(&format!("Unknown option '{text}'"));
        false
    }

    /// Reads the player's configuration again for option `id` alone, without
    /// complaints about the rest.
    /// C: cfgfiles.c:rcfile_only_this_option()
    /// C: cfgfiles.c:set_ignore_errors_on_unmatched()
    /// C: cfgfiles.c:clear_ignore_errors_on_unmatch()
    pub(crate) fn read_player_config_for(&mut self, id: OptionId) {
        // Upstream bug UB-112 (docs/upstream-bugs.md): bug-compatible with C,
        // which no longer has the file that the command line named.
        self.options.disregard_all_options();
        self.options.disregard_all_config_statements();
        self.options.heed_this_option(id);
        self.options.config.ignores_unknown = true;
        self.options.config.ignores_statement_errors = true;
        self.read_player_config();
        self.options.heed_all_config_statements();
        self.options.heed_all_options();
        self.options.config.ignores_unknown = false;
        self.options.config.ignores_statement_errors = false;
    }

    /// The value in `text`; complains if there is none, unless that is
    /// `optional`.
    /// C: options.c:string_for_opt()
    fn option_value_in<'t>(&mut self, text: &'t str, optional: bool) -> Option<&'t str> {
        let value = value_of(text);
        if value.is_none() && !optional {
            self.config_error(&format!("Missing parameter for '{text}'"));
        }
        value
    }

    /// As `option_value_in()`, but refuses to change the option in the game.
    /// C: options.c:string_for_env_opt()
    /// C: options.c:rejectoption()
    fn startup_value_in<'t>(
        &mut self,
        name: &str,
        text: &'t str,
        optional: bool,
    ) -> Option<&'t str> {
        if !self.options.state.initial {
            let file = self.options.config.file_name.clone();
            self.print_message(&format!(
                "{name} can be set only from NETHACKOPTIONS or {file}."
            ));
            return None;
        }
        self.option_value_in(text, optional)
    }

    /// C: options.c:bad_negation()
    fn complain_about_negation(&mut self, name: &str, with_value: bool) {
        let both = if with_value {
            "both have a value and "
        } else {
            ""
        };
        self.config_error(&format!("The {name} option may not {both}be negated."));
    }

    /// C: options.c:complain_about_duplicate()
    fn complain_about_duplicate(&mut self, id: OptionId) {
        let info = id.info();
        let alias = match info.alias {
            Some(alias) if self.options.state.alias_used => format!(" (via alias: {alias})"),
            _ => String::new(),
        };
        let kind = if info.kind == OptionKind::Compound {
            "compound"
        } else {
            "boolean"
        };
        self.config_error(&format!(
            "{kind} option specified multiple times: {}{alias}",
            info.name
        ));
    }

    /// Finds how much of each option's name must be given, at least three
    /// characters, and sets every option to its default.
    /// C: options.c:allopt_array_init()
    /// C: options.c:determine_ambiguities()
    fn init_option_table(&mut self) {
        if self.options.state.initialized {
            return;
        }
        for (i, info) in OPTIONS.iter().enumerate() {
            let common = |other: &OptionInfo| {
                let pairs = info.name.bytes().zip(other.name.bytes());
                pairs
                    .take_while(|&(a, b)| lower_char(a) == lower_char(b))
                    .count()
            };
            let others = OPTIONS.iter().enumerate().filter(|&(j, _)| j != i);
            let needed = others.map(|(_, other)| common(other) + 1).max();
            self.options.state.status[i].shortest_match =
                needed.unwrap_or(0).max(3).min(info.name.len().max(3));
        }
        self.set_boolean_defaults();
        self.flags.autounlock = crate::flags::AUTOUNLOCK_APPLY_KEY;
        self.options.set_menu_object_symbols(4);
        self.flags.discoveries_sort = b'o' as i8;
        self.flags.vanquished_sort_mode = 0;
        self.options.state.window_colors_set = [0; 4];
        self.interface.reset_condition_choices();
        self.options.state.initialized = true;
    }

    fn set_boolean_defaults(&mut self) {
        for info in &OPTIONS {
            if let Some(flag) = info.flag {
                *flag(self) = info.initial;
            }
        }
    }

    /// Sets the defaults, then reads the system's configuration file. The
    /// program must have seeded the random numbers.
    /// C: options.c:initoptions_init()
    pub(crate) fn init_options(&mut self) {
        self.options.state.phase = OptionPhase::BuiltIn;
        self.init_option_table();
        if let Some(name) = self.options.state.command_line_window_type.take() {
            self.options.state.chosen_window_type = name_up_to_comma(&name, WINDOW_TYPE_SIZE);
            self.options
                .begin_config_errors(false, "command line", false);
            self.choose_window_port(&name);
            self.end_config_errors();
            if self.window.name().eq_ignore_ascii_case(&name) {
                self.options.instance_flags.windowtype_locked = true;
            }
        }
        self.options.reset_commands(&self.flags, true);
        self.set_option_defaults();
        self.use_terminal_symbols();
        self.read_system_config();
    }

    /// The defaults of the options that are not just on or off.
    /// C: options.c:initoptions_init()
    fn set_option_defaults(&mut self) {
        self.options.state.phase = OptionPhase::BuiltIn;
        self.set_boolean_defaults();
        // The other fields have their defaults since the game was made
        // (option_defaults.rs).
        let defaults = crate::option_defaults::flags();
        self.flags.versinfo = if crate::program::version::GIT_BRANCH.is_some() {
            crate::program::version::SHOW_BRANCH
        } else {
            crate::program::version::SHOW_NUMBER
        };
        self.flags.inventory_order = defaults.inventory_order;
        self.options.instance_flags.previous_message_window = b's' as i8;
        self.display.symbols.init_symbols();
        self.display.switch_symbols(false);
        self.display.symbols.init_rogue_symbols();
        self.catalog.player_fruit = "slime mold".to_owned();
    }

    /// Uses the symbols that suit some old terminals.
    /// C: options.c:initoptions_init()
    fn use_terminal_symbols(&mut self) {
        let Some(terminal) = environment_variable("TERM") else {
            return;
        };
        // The "IBM-compatible console on most 386 boxes".
        if terminal.starts_with("AT") {
            self.load_symbol_set("IBMGraphics", GraphicsSet::Primary);
            self.load_symbol_set("RogueIBM", GraphicsSet::Rogue);
            self.display.switch_symbols(true);
            self.options.instance_flags.wc_color = true;
        }
        // C also looks at what the terminal can do, but it has not started the
        // terminal yet, so that never holds (UB-083).
    }

    /// Reads the player's configuration, then does what needs all options.
    /// C: options.c:initoptions_finish()
    pub(crate) fn finish_options(&mut self) {
        // The player's mention_decor waits until the tutorial has been offered,
        // whose level turns it on.
        self.options.disregard_this_option(OptionId::MentionDecor);
        self.read_player_config();
        self.settle_options();
    }

    /// Does what needs all options.
    /// C: options.c:initoptions_finish()
    pub(crate) fn settle_options(&mut self) {
        let fruit = self.catalog.player_fruit.clone();
        self.set_player_fruit(&fruit, None);
        // Wishing for "fruit" gives the player's fruit, and for "slime mold"
        // only one that someone named.
        self.catalog.object_types.types[nethack_data::tables::ids::SLIME_MOLD.index()].name =
            Some("fruit");
        let set = if self.hero.hero_on_rogue_level(&self.topology) {
            GraphicsSet::Rogue
        } else {
            GraphicsSet::Primary
        };
        let boulder = self.display.symbols.other_symbol(SYM_BOULDER, set);
        if boulder != 0 {
            self.display.symbols.shown_symbols[SYM_BOULDER + SYM_OFF_X] = boulder;
        }
        self.reglyph_dark_room();
        self.reset_glyph_map(crate::display::GlyphMapTrigger::OptionChange);
        if self.options.instance_flags.highlight_delta != 0
            && !self.window_supports_extra("statushilites")
        {
            let port = self.window.name();
            self.raw_print_message(&format!(
                "Status highlighting not supported for {port} interface."
            ));
            self.options.instance_flags.highlight_delta = 0;
        }
        self.options.update_rest_on_space(&self.flags);
        let flags = (
            self.options.instance_flags.wc_tiled_map,
            self.options.instance_flags.wc_ascii_map,
        );
        if flags.0 && !self.window_supports("tiled_map") {
            self.options.instance_flags.wc_tiled_map = false;
            self.options.instance_flags.wc_ascii_map = true;
        } else if flags.1 && !self.window_supports("ascii_map") && self.window_supports("tiled_map")
        {
            self.options.instance_flags.wc_ascii_map = false;
            self.options.instance_flags.wc_tiled_map = true;
        }
        let current = self.display.symbols.current_graphics;
        self.display
            .apply_customizations(&mut self.options, current, true, true);
        self.options.state.initial = false;
    }

    /// Changes the order of the inventory to that of the class symbols in
    /// `text`. Classes it does not have come after those it has, but gold comes
    /// first. False if some symbol is wrong.
    /// C: options.c:change_inv_order()
    fn change_inventory_order(&mut self, text: &str) -> bool {
        use nethack_data::tables::ids::{COIN_CLASS, MAXOCLASSES};
        let mut order: Vec<i8> = Vec::new();
        let mut all_good = true;
        if !text.contains('$') {
            order.push(COIN_CLASS);
        }
        for (at, symbol) in text.char_indices() {
            let class = crate::lua::obj::object_class_from_char(symbol as u32 as i8);
            let complaint = if class == MAXOCLASSES {
                format!("Not an object class '{symbol}'")
            } else if !self.flags.inventory_order.contains(&class) || class == 0 {
                format!("Object class '{symbol}' not allowed")
            } else if text[at + symbol.len_utf8()..].contains(symbol) {
                format!("Duplicate object class '{symbol}'")
            } else {
                order.push(class);
                continue;
            };
            self.config_error(&complaint);
            all_good = false;
        }
        let old = self.flags.inventory_order;
        for class in old.into_iter().take_while(|&class| class != 0) {
            if !order.contains(&class) {
                order.push(class);
            }
        }
        order.resize(old.len(), 0);
        self.flags.inventory_order.copy_from_slice(&order);
        all_good
    }

    /// C: options.c:warning_opts()
    /// C: options.c:assign_warnings()
    fn set_warning_symbols(&mut self, text: &str) -> bool {
        let name = OptionId::Warnings.name();
        let Some(value) = self.startup_value_in(name, text, false) else {
            return false;
        };
        self.display
            .assign_warning_symbols(&expand_escapes(value.as_bytes()));
        true
    }

    /// Stops alerts about features new in versions up to the one in `text`.
    /// C: options.c:feature_alert_opts()
    fn suppress_feature_alerts(&mut self, text: &str) {
        use crate::program::version::{
            current_feature_version, feature_version, feature_version_text,
        };
        let version = feature_version(text);
        if version == 0 {
            return;
        }
        if version > current_feature_version() {
            if self.options.state.initial {
                self.config_error(&format!(
                    "suppress_alert={text} Invalid reference to a future version ignored"
                ));
            } else {
                self.you_cant("disable new feature alerts for future versions.");
            }
            return;
        }
        self.flags.suppress_alert = version;
        if !self.options.state.initial {
            self.print_message(&format!(
                "Feature change alerts disabled for NetHack {} features and prior.",
                feature_version_text(version)
            ));
        }
    }

    /// Binds keys as `text` says: `key:command`, separated by commas, the last
    /// first. False if something is wrong.
    /// C: options.c:parsebindings()
    pub(crate) fn parse_bindings(&mut self, text: &str) -> bool {
        let mut all_good = true;
        let mut text = text;
        let bytes = text.as_bytes();
        let next_comma = |from: usize| {
            bytes
                .get(from..)
                .and_then(|rest| rest.iter().position(|&c| c == b','))
                .map(|at| from + at)
        };
        // A comma can be the key that is bound.
        let separator = match next_comma(0) {
            Some(0) => next_comma(1),
            Some(at)
                if bytes[at - 1] == b'\\'
                    || (bytes[at - 1] == b'\'' && bytes.get(at + 1) == Some(&b'\'')) =>
            {
                next_comma(at + 2)
            }
            other => other,
        };
        if let Some(at) = separator {
            all_good = self.parse_bindings(&text[at + 1..]);
            text = &text[..at];
        }
        let Some((key_text, command)) = text.split_once(':') else {
            return false;
        };
        let command = command.trim_matches([' ', '\t']);
        for (button, name) in [(1, "mouse1"), (2, "mouse2")] {
            if key_text == name {
                if self.options.bind_mouse_button(button, command) {
                    return all_good;
                }
                self.config_error(&format!("Error binding mouse button {button}"));
            }
        }
        let key = key_from_text(key_text);
        if key == 0 {
            self.config_error(&format!("Unknown key binding key '{key_text}'"));
            return false;
        }
        if self.options.key_bindings.bind_special_key(key, command) {
            return all_good;
        }
        if let Some(menu_command) = MENU_COMMANDS.iter().find(|known| known.name == command) {
            if self.is_reserved_menu_key(key) {
                let key = crate::command::visible_control(key);
                self.config_error(&format!("Bad menu key {key}:{command}"));
                return false;
            }
            self.add_menu_key(key, menu_command.key);
            return all_good;
        }
        if !self.bind_key(key, command, true) {
            self.config_error(&format!("Unknown key binding command '{command}'"));
            return false;
        }
        all_good
    }

    /// Reads a rule for messages: `type "pattern"`.
    /// C: options.c:msgtype_parse_add()
    pub(crate) fn read_message_rule(&mut self, text: &str) -> bool {
        let text = text.trim_start_matches(|c: char| c.is_ascii_whitespace());
        let end = text
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(text.len())
            .min(text.floor_char_boundary(10));
        let (name, rest) = text.split_at(end);
        let pattern = rest
            .trim_start_matches(|c: char| c.is_ascii_whitespace())
            .strip_prefix('"')
            .map(|rest| rest.split('"').next().unwrap_or_default())
            .filter(|pattern| !name.is_empty() && !pattern.is_empty());
        let Some(pattern) = pattern else {
            self.config_error("Malformed MSGTYPE");
            return false;
        };
        let Some(&(_, message_type, _)) = MESSAGE_TYPES
            .iter()
            .find(|known| abbreviates(name, known.0))
        else {
            self.config_error(&format!("Unknown message type '{name}'"));
            return false;
        };
        self.add_message_rule(message_type, pattern)
    }

    /// C: options.c:msgtype_add()
    fn add_message_rule(&mut self, message_type: i32, pattern: &str) -> bool {
        match Pattern::new(pattern) {
            Ok(pattern) => {
                let rule = MessageRule {
                    pattern: Rc::new(pattern),
                    message_type,
                };
                self.options.state.message_rules.insert(0, rule);
                true
            }
            Err(why) => {
                self.config_error(&format!("MSGTYPE regex error: {why}"));
                false
            }
        }
    }

    /// Whether `text` is a valid pattern; says why not after `what`.
    /// C: options.c:test_regex_pattern()
    fn check_pattern(&mut self, text: &str, what: &str) -> bool {
        match Pattern::new(text) {
            Ok(_) => true,
            Err(why) => {
                self.config_error(&format!("{what}: {why}"));
                false
            }
        }
    }

    /// Reads an exception for autopickup: `"<pattern"` picks up what matches,
    /// `">pattern"` or `"pattern"` does not.
    /// C: options.c:add_autopickup_exception()
    pub(crate) fn read_autopickup_exception(&mut self, text: &str) -> bool {
        // C reads at most 253 characters, then wants the quote.
        let parsed = text.strip_prefix('"').and_then(|rest| {
            let (pattern, after) = rest.split_once('"')?;
            let after = after.trim_start_matches(|c: char| c.is_ascii_whitespace());
            let (pick_up, pattern) = match pattern.strip_prefix('<') {
                Some(pattern) => (true, pattern),
                None => (false, pattern.strip_prefix('>').unwrap_or(pattern)),
            };
            let good = (after.is_empty() || after.starts_with('#'))
                && !pattern.is_empty()
                && pattern.len() <= 253;
            good.then_some((pick_up, pattern))
        });
        let Some((pick_up, pattern)) = parsed else {
            self.config_error("syntax error in AUTOPICKUP_EXCEPTION");
            return false;
        };
        match Pattern::new(pattern) {
            Ok(pattern) => {
                let exception = AutopickupException {
                    pattern: Rc::new(pattern),
                    pick_up,
                };
                self.options
                    .state
                    .autopickup_exceptions
                    .insert(0, exception);
                true
            }
            Err(why) => {
                self.config_error(&format!("regex error in AUTOPICKUP_EXCEPTION: {why}"));
                false
            }
        }
    }

    /// Reads the value of a role, race, gender or alignment option: one, or
    /// several to exclude. `None` if it is wrong, which the player is told.
    /// C: options.c:parse_role_opt()
    fn parse_role_option(&mut self, id: OptionId, negated: bool, text: &str) -> Option<RoleChoice> {
        let name = id.name();
        let value = collapsed(self.startup_value_in(name, text, false)?);
        let which = role_option_index(id);
        let mut choice = RoleChoice::Chosen(value.clone());
        let mut previous: Option<bool> = None;
        for word in split_role_values(&value) {
            let mut word = word;
            let mut excluded = false;
            while let Some(rest) = strip_negation(word) {
                word = rest;
                excluded = !excluded;
            }
            if word.is_empty() {
                self.config_error(&format!("Negated nothing for '{name}'"));
                return None;
            }
            if let Some(previous) = previous {
                if excluded != previous || (negated && excluded) {
                    let not = if negated { "!" } else { "" };
                    self.config_error(&format!("Invalid mixed negation for '{not}{name}'"));
                    return None;
                } else if !negated && !excluded {
                    self.config_error("Multiple role values only allowed when list is negated");
                    return None;
                }
            }
            previous = Some(excluded);

            let phase = self.options.state.phase;
            let was_excluded = self
                .options
                .saved_role_value(id, phase)
                .is_some_and(|value| value.starts_with('!'));
            if excluded || negated {
                // Exclusions add up, but only those from the same place.
                if !was_excluded {
                    self.hero_extras.role_filter.clear(which);
                }
                if !self.hero_extras.role_filter.exclude(word) {
                    self.config_error(&format!("Invalid {name} '{word}'"));
                    return None;
                }
                let all = self.hero_extras.role_filter.describe(which);
                self.options.save_role_value(id, &all);
                choice = RoleChoice::Excluded;
            } else {
                if self.options.state.is_duplicate && was_excluded {
                    self.complain_about_duplicate(id);
                    return None;
                }
                self.options.save_role_value(id, word);
                choice = RoleChoice::Chosen(word.to_owned());
            }
        }
        Some(choice)
    }

    /// Whether `key` can't be a key for menus, which the player is told.
    /// C: options.c:illegal_menu_cmd_key()
    fn is_reserved_menu_key(&mut self, key: u8) -> bool {
        let shown = crate::command::visible_control(key);
        if matches!(key, 0 | b'\r' | b'\n' | 0x1b | b' ')
            || digit(key)
            || (letter(key) && key != b'@')
        {
            self.config_error(&format!("Reserved menu command key '{shown}'"));
            return true;
        }
        if nethack_data::tables::DEF_OC_SYMS[1..]
            .iter()
            .any(|class| class.symbol as u8 == key)
        {
            self.config_error(&format!("Menu command key '{shown}' is an object class"));
            return true;
        }
        false
    }

    /// Makes `key` do in menus what `standard` does, in place of the key
    /// that did it before. C's table starts with every command's standard
    /// key, so each command has a place there and its "out of menu map
    /// space" never shows.
    /// C: options.c:add_menu_cmd_alias()
    fn add_menu_key(&mut self, key: u8, standard: u8) {
        let keys = &mut self.options.state.menu_keys;
        match keys.iter_mut().find(|(_, known)| *known == standard) {
            Some(entry) => entry.0 = key,
            None => keys.push((key, standard)),
        }
        self.window.set_menu_keys(&self.options.state.menu_keys);
    }

    /// Makes `name` the player's fruit, in its singular; "candied" comes
    /// before one that could be taken for something else. It takes the place of
    /// fruit `replaced` (by index), or is another one.
    /// C: options.c:fruitadd()
    fn set_player_fruit(&mut self, name: &str, replaced: Option<usize>) {
        use nethack_data::tables::ids::FOOD_CLASS;
        let singular = crate::object::names::grammar::make_singular(name.as_bytes());
        let mut name = name_up_to_comma(&String::from_utf8_lossy(&singular), FRUIT_NAME_SIZE);
        let unsized_name = ["small ", "large ", "medium ", "very large "]
            .iter()
            .find_map(|size| name.strip_prefix(size));
        // Like C, this compares with no food before the objects are set up
        // (UB-015).
        let is_food = self.catalog.object_types.types.iter().any(|kind| {
            kind.class == FOOD_CLASS
                && kind
                    .name
                    .is_some_and(|food| food == name || Some(food) == unsized_name)
                && self.catalog.object_types.bases[FOOD_CLASS as usize] != 0
        });
        let after_digits = name.trim_start_matches(|c: char| c.is_ascii_digit());
        let is_number = after_digits.is_empty() || after_digits.starts_with([' ', '\t']);
        let is_creature = |text: &str| {
            crate::monster::monster_type::name_to_monster(text, None)
                >= nethack_data::tables::ids::LOW_PM
        };
        let looks_like_other = is_food
            || is_number
            || ["cursed ", "uncursed ", "blessed ", "partly eaten "]
                .iter()
                .any(|start| name.starts_with(start))
            || name
                .strip_prefix("tin of ")
                .is_some_and(|what| what == "spinach" || is_creature(what))
            || name == "empty tin"
            || name == "glob"
            || unsized_name == Some("glob")
            || ((name.ends_with(" corpse") || name.ends_with(" egg")) && is_creature(&name));
        if looks_like_other {
            let room = FRUIT_NAME_SIZE - "candied ".len();
            name = format!("candied {}", name_up_to_comma(&name, room));
        }
        self.catalog.player_fruit.clone_from(&name);
        self.flags.made_fruit = false;
        let id = if let Some(index) = replaced {
            self.catalog.fruits[index].name = name.into_bytes();
            self.catalog.fruits[index].id
        } else {
            match self.catalog.fruit_from_name(name.as_bytes(), false) {
                Ok(index) => self.catalog.fruits[index].id,
                // Too many fruits: any of them will do.
                Err(highest) if highest >= 127 => {
                    self.rng.roll(127);
                    return;
                }
                Err(highest) => {
                    let fruit = crate::object::names::Fruit {
                        name: name.into_bytes(),
                        id: highest + 1,
                    };
                    self.catalog.fruits.insert(0, fruit);
                    highest + 1
                }
            }
        };
        self.context.action.current_fruit = id as _;
    }

    /// Whether the window port supports option `name`, if that is one of those
    /// that depend on the port.
    /// C: options.c:wc_supported()
    fn window_supports(&self, name: &str) -> bool {
        let wanted = WINDOW_OPTIONS.iter().find(|(known, _)| *known == name);
        wanted.is_some_and(|&(_, bit)| self.window.capabilities().0 & bit != 0)
    }

    /// As `window_supports()`, for the options that came later.
    /// C: options.c:wc2_supported()
    fn window_supports_extra(&self, name: &str) -> bool {
        let wanted = EXTRA_WINDOW_OPTIONS
            .iter()
            .find(|(known, _)| *known == name);
        wanted.is_some_and(|&(_, bit)| self.window.capabilities().1 & bit != 0)
    }

    /// Whether option `name` depends on the window port, and it does not
    /// support it.
    /// C: options.c:is_wc_option()
    /// C: options.c:is_wc2_option()
    fn is_unsupported(&self, name: &str) -> bool {
        (WINDOW_OPTIONS.iter().any(|(known, _)| *known == name) && !self.window_supports(name))
            || (EXTRA_WINDOW_OPTIONS.iter().any(|(known, _)| *known == name)
                && !self.window_supports_extra(name))
    }

    /// Chooses the window port named `name`. The program has only one, so any
    /// other name is wrong.
    /// C: windows.c:choose_windows()
    fn choose_window_port(&mut self, name: &str) {
        let known = self.window.name();
        if !known.eq_ignore_ascii_case(name) {
            let name = &name[..name.floor_char_boundary(49)];
            self.config_error(&format!(
                "Window type {name} not recognized.  The only choice is: {known}"
            ));
        }
    }

    /// Tells the window port that the style of menu prompts has changed.
    /// C: windows.c:adjust_menu_promptstyle()
    pub(crate) fn adjust_menu_prompt_style(&mut self) {
        let style = self.options.instance_flags.menu_headings.clone();
        self.window.set_prompt_style(&style);
        self.window.ctrl_window(self.interface.windows.inventory);
        self.options.state.needs_prompt_style = false;
    }

    /// Asks which of the object classes with symbols `classes` to take; those
    /// in `selected` are picked already. All classes are " ". If the player
    /// gives up, `selected` stays.
    /// C: windows.c:choose_classes_menu()
    fn choose_classes(
        &mut self,
        prompt: &str,
        many: bool,
        classes: &str,
        selected: &str,
    ) -> String {
        let letters = (b'a'..=b'z').chain(b'A'..=b'Z');
        let mut texts = Vec::new();
        for (class, letter) in classes.chars().zip(letters) {
            let known = nethack_data::tables::DEF_OC_SYMS
                .iter()
                .find(|known| known.symbol as u8 as char == class);
            let what = known
                .and_then(|known| known.explanation)
                .unwrap_or_default();
            texts.push((class, letter, format!("{class}  {what}")));
        }
        let mut choices: Vec<MenuChoice> = texts
            .iter()
            .map(|(class, letter, text)| MenuChoice {
                group: *class as u8,
                selected: many && selected.contains(*class),
                ..MenuChoice::new(*letter, text)
            })
            .collect();
        let all = classes.len() < 26 + 1;
        let all_text = format!("{}  All classes of objects", ' ');
        if all {
            choices.push(MenuChoice::text(""));
            choices.push(MenuChoice {
                flags: crate::interface::window_helpers::MENU_ITEMFLAGS_SKIPINVERT,
                ..MenuChoice::new(b'A', &all_text)
            });
            if prompt == "Autopickup what?" {
                choices.push(MenuChoice::text(
                    "Note: when no choices are selected, \"all\" is implied.",
                ));
                choices.push(MenuChoice::text(if self.flags.autopickup {
                    "Toggle off 'autopickup' to not pick up anything."
                } else {
                    "Toggle on 'autopickup' to automatically pick these things up."
                }));
            }
        }
        let how = if many { PICK_ANY } else { PICK_ONE };
        let Some(picks) = self.choose_from_menu(&choices, prompt, how) else {
            return selected.to_owned();
        };
        if picks.contains(&(texts.len() + 1)) {
            return " ".to_owned();
        }
        picks.iter().map(|&line| texts[line].0).collect()
    }

    /// Switches to wizard mode or explore mode, if the options ask for it and
    /// the system lets this user.
    /// C: options.c:set_playmode()
    pub(crate) fn set_play_mode(&mut self) {
        if self.flags.debug {
            if self.options.may_use_wizard_mode(&self.hero_extras) {
                self.hero_extras.player_name = "wizard".to_owned();
            } else {
                self.flags.debug = false;
            }
            // Try explore mode instead.
            self.flags.explore = !self.flags.debug;
            self.options.instance_flags.deferred_x = false;
        }
        if self.flags.explore && !self.options.may_use_explore_mode(&self.hero_extras) {
            self.flags.explore = false;
            self.options.instance_flags.deferred_x = false;
        }
        self.options.wizard_mode = self.flags.debug;
    }

    /// Asks whether to play the tutorial, unless the player has set the
    /// option.
    /// C: options.c:ask_do_tutorial()
    pub(crate) fn ask_for_tutorial(&mut self) -> bool {
        use crate::interface::window_helpers::{MenuChoice, PICK_ONE};
        if self.options.state.status[OptionId::Tutorial as usize].set_by_player {
            return self.flags.tutorial;
        }
        let file = &self.options.config.file_name;
        let name = file.rsplit('/').next().unwrap_or_default();
        let name = if name.is_empty() || file == "/dev/null" {
            "your configuration file"
        } else {
            name
        };
        let hint = format!("Put \"OPTIONS=!tutorial\" in {name} to skip this query.");
        let mut again = false;
        loop {
            let mut choices = vec![
                MenuChoice::new(b'y', "Yes, do a tutorial"),
                MenuChoice::new(b'n', "No, just start play"),
                MenuChoice::text(""),
                MenuChoice::text(&hint),
            ];
            if again {
                choices.push(MenuChoice::text("(Please choose 'y' or 'n'.)"));
            }
            match self.choose_from_menu(&choices, "Do you want a tutorial?", PICK_ONE) {
                None => return false,
                Some(picks) if picks.is_empty() => again = true,
                Some(picks) => return picks[0] == 0,
            }
        }
    }
}

impl Hero {
    /// The hero is on the Rogue level, if there is a dungeon yet.
    pub(crate) fn hero_on_rogue_level(&self, topology: &DungeonTopology) -> bool {
        topology.is_named(self.level, "rogue")
    }
}

impl Options {
    /// The option that `text` sets, and whether it has its other name.
    /// C: options.c:parseoptions()
    fn find_option(&self, text: &str) -> Option<(OptionId, bool)> {
        let by_name = OPTIONS
            .iter()
            .zip(&self.state.status)
            .find(|(info, status)| {
                (info.is_prefix && has_prefix(text, info.name))
                    || matches_name(text, info.name, status.shortest_match, true)
            });
        if let Some((info, _)) = by_name {
            return Some((info.id, false));
        }
        OPTIONS
            .iter()
            .find(|info| {
                info.alias
                    .is_some_and(|alias| matches_name(text, alias, alias.len(), true))
            })
            .map(|info| (info.id, true))
    }

    /// Lets configuration lines set every option, and `OPTIONS` lines be read.
    /// C: options.c:heed_all_options()
    pub(crate) fn heed_all_options(&mut self) {
        self.config.disregarded_statements &= !1;
        for status in &mut self.state.status {
            status.disregarded = false;
        }
    }

    /// C: options.c:disregard_all_options()
    fn disregard_all_options(&mut self) {
        for status in &mut self.state.status {
            status.disregarded = true;
        }
    }

    /// Lets configuration lines set option `id`, and `OPTIONS` lines be read.
    /// C: options.c:heed_this_option()
    /// C: cfgfiles.c:heed_this_config_statement()
    fn heed_this_option(&mut self, id: OptionId) {
        self.config.disregarded_statements &= !1;
        self.state.status[id as usize].disregarded = false;
    }

    /// C: options.c:disregard_this_option()
    fn disregard_this_option(&mut self, id: OptionId) {
        self.state.status[id as usize].disregarded = true;
    }

    /// Forgets which options the file just read has.
    /// C: options.c:reset_duplicate_opt_detection()
    /// C: options.c:duplicate_opt_detection()
    pub(crate) fn forget_options_seen(&mut self) {
        for status in &mut self.state.status {
            status.times_seen = 0;
        }
    }

    /// C: options.c:set_menuobjsyms_flags()
    fn set_menu_object_symbols(&mut self, choice: i32) {
        self.instance_flags.menu_object_symbols = choice;
        self.instance_flags.menu_heading_object_symbol = choice & 1 != 0;
        self.instance_flags.use_menu_glyphs = choice & (2 | 4) != 0;
    }

    /// How to show message `text`, as the first rule that matches says;
    /// without one, only `no_repeat` changes it.
    /// C: options.c:msgtype_type()
    pub(crate) fn message_type(&self, text: &str, no_repeat: bool) -> i32 {
        let rule = self
            .state
            .message_rules
            .iter()
            .find(|rule| rule.pattern.matches(text));
        match rule {
            Some(rule) => rule.message_type,
            None if no_repeat => crate::interface::message::MSGTYP_NOREP,
            None => crate::interface::message::MSGTYP_NORMAL,
        }
    }

    /// Turns the rules for messages whose types are in `mask` off, or on again.
    /// C: options.c:hide_unhide_msgtypes()
    pub(crate) fn suspend_message_rules(&mut self, suspend: bool, mask: u32) {
        for rule in &mut self.state.message_rules {
            let message_type = if suspend {
                rule.message_type
            } else {
                -rule.message_type
            };
            if message_type > 0 && (1 << message_type) & mask != 0 {
                rule.message_type = -rule.message_type;
            }
        }
    }

    /// What was given for role, race, gender or alignment option `id` in
    /// `phase`.
    /// C: options.c:getoptstr()
    /// C: options.c:opt2roleopt()
    fn saved_role_value(&self, id: OptionId, phase: OptionPhase) -> Option<&str> {
        self.state.role_values[role_option_index(id)][phase as usize].as_deref()
    }

    /// C: options.c:saveoptstr()
    fn save_role_value(&mut self, id: OptionId, value: &str) {
        let phase = self.state.phase as usize;
        // Without the option's name, if the value has one.
        let value = value_start(value).map_or(value, |at| &value[at..]);
        self.state.role_values[role_option_index(id)][phase] = Some(value.to_owned());
    }

    /// The role, race, gender or alignment for a new configuration file: what
    /// the player chose in a file or the game, not just for this run.
    /// C: options.c:get_cnf_role_opt()
    fn role_value_for_file(&self, id: OptionId) -> Option<&str> {
        [
            OptionPhase::Play,
            OptionPhase::ConfigFile,
            OptionPhase::SystemConfig,
            OptionPhase::NotSet,
        ]
        .into_iter()
        .find_map(|phase| self.saved_role_value(id, phase))
    }

    /// The key that does in menus what `standard` does by default.
    /// C: options.c:get_menu_cmd_key()
    pub(crate) fn menu_key_for(&self, standard: u8) -> u8 {
        let mut keys = self.state.menu_keys.iter();
        keys.find(|&&(_, command)| command == standard)
            .map_or(standard, |&(key, _)| key)
    }

    /// Changes where option `name` can be set.
    /// C: options.c:set_option_mod_status()
    pub(crate) fn set_option_changed_by(&mut self, name: &str, changed_by: ChangedBy) {
        if let Some(at) = OPTIONS.iter().position(|info| abbreviates(name, info.name)) {
            self.state.status[at].changed_by = changed_by;
        }
    }
}

impl Display {
    /// Shows the hero's warnings as `symbols`, where 0 is no change.
    /// C: options.c:assign_warnings()
    pub(crate) fn assign_warning_symbols(&mut self, symbols: &[u8]) {
        for (shown, &symbol) in self.symbols.warning_symbols.iter_mut().zip(symbols) {
            if symbol != 0 {
                *shown = symbol;
            }
        }
    }
}

/// The words of a list of roles. One that is only "!" or "no" belongs to the
/// next, as C skips a space first.
fn split_role_values(value: &str) -> impl Iterator<Item = &str> {
    value.split(' ').filter(|word| !word.is_empty())
}

/// C: options.c:opt2roleopt()
fn role_option_index(id: OptionId) -> usize {
    match id {
        OptionId::Race => 1,
        OptionId::Gender => 2,
        OptionId::Alignment => 3,
        _ => 0,
    }
}

/// What window ports can do, as bits.
/// C: WC_*, WC2_*
pub(crate) mod capabilities {
    pub(crate) const COLOR: u64 = 0x1;
    pub(crate) const HILITE_PET: u64 = 0x2;
    pub(crate) const ASCII_MAP: u64 = 0x4;
    pub(crate) const INVERSE: u64 = 0x100;
    pub(crate) const EIGHT_BIT_INPUT: u64 = 0x400_0000;
    pub(crate) const PERMANENT_INVENTORY: u64 = 0x800_0000;
    pub(crate) const MOUSE_SUPPORT: u64 = 0x8000_0000;
    // The second group of bits.
    pub(crate) const HILITE_STATUS: u64 = 0x8;
    pub(crate) const SELECT_SAVED: u64 = 0x10;
    pub(crate) const DARK_GRAY: u64 = 0x20;
    pub(crate) const HIT_POINT_BAR: u64 = 0x40;
    pub(crate) const FLUSH_STATUS: u64 = 0x80;
    pub(crate) const RESET_STATUS: u64 = 0x100;
    pub(crate) const STATUS_LINES: u64 = 0x400;
    #[expect(dead_code, reason = "a bit of C's set that nothing uses yet")]
    const WINDOW_BORDERS: u64 = 0x800;
    pub(crate) const PET_ATTRIBUTE: u64 = 0x1000;
    #[expect(dead_code, reason = "a bit of C's set that nothing uses yet")]
    const GUI_COLOR: u64 = 0x2000;
    pub(crate) const URGENT_MESSAGES: u64 = 0x4000;
    pub(crate) const SUPPRESS_HISTORY: u64 = 0x8000;
    #[expect(dead_code, reason = "a bit of C's set that nothing uses yet")]
    const MENU_SHIFT: u64 = 0x1_0000;
    pub(crate) const UNICODE: u64 = 0x2_0000;
    pub(crate) const EXTRA_COLORS: u64 = 0x4_0000;
    pub(crate) const EXTRA_STATUS: u64 = 0x8_0000;
}

/// What window ports can do, as far as options ask: names and C's `WC_*` bits.
/// C: wc_options[]
const WINDOW_OPTIONS: [(&str, u64); 33] = [
    ("ascii_map", 0x4),
    ("color", 0x1),
    ("eight_bit_tty", 0x4000000),
    ("hilite_pet", 0x2),
    ("perm_invent", 0x8000000),
    ("perminv_mode", 0x8000000),
    ("popup_dialog", 0x1000000),
    ("player_selection", 0x40000000),
    ("preload_tiles", 0x10),
    ("tiled_map", 0x8),
    ("tile_file", 0x80),
    ("tile_width", 0x20),
    ("tile_height", 0x40),
    ("align_message", 0x200),
    ("align_status", 0x400),
    ("font_map", 0x1000),
    ("font_menu", 0x8000),
    ("font_message", 0x2000),
    ("font_size_map", 0x20000),
    ("font_size_menu", 0x100000),
    ("font_size_message", 0x40000),
    ("font_size_status", 0x80000),
    ("font_size_text", 0x200000),
    ("font_status", 0x4000),
    ("font_text", 0x10000),
    ("map_mode", 0x10000000),
    ("scroll_amount", 0x2000000),
    ("scroll_margin", 0x400000),
    ("splash_screen", 0x800000),
    ("use_inverse", 0x100),
    ("vary_msgcount", 0x800),
    ("windowcolors", 0x20000000),
    ("mouse_support", 0x80000000),
];

/// As [`WINDOW_OPTIONS`], with C's `WC2_*` bits.
/// C: wc2_options[]
const EXTRA_WINDOW_OPTIONS: [(&str, u64); 18] = [
    ("armorstatus", 0x80000),
    ("fullscreen", 0x1),
    ("guicolor", 0x2000),
    ("hilite_status", 0x8),
    ("hitpointbar", 0x40),
    ("menu_shift", 0x10000),
    ("petattr", 0x1000),
    ("softkeyboard", 0x2),
    ("status hilite rules", 0x8),
    ("statushilites", 0x8),
    ("statuslines", 0x400),
    ("term_cols", 0x200),
    ("term_rows", 0x200),
    ("terrainstatus", 0x80000),
    ("use_darkgray", 0x20),
    ("weaponstatus", 0x80000),
    ("windowborders", 0x800),
    ("wraptext", 0x4),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_menu_command_bound_twice_keeps_the_last_key() {
        // 5.0.1 add_menu_cmd_alias() replaces the command's entry; 5.0.0
        // added another, and get_menu_cmd_key() found the first.
        let mut game = Game::new(1, 1);
        assert!(game.parse_options("menu_next_page:^N", true, false));
        assert!(game.parse_options("menu_next_page:^F", true, false));
        assert_eq!(game.options.menu_key_for(MENU_NEXT_PAGE), 0x06);
        assert_eq!(game.options.state.menu_keys, vec![(0x06, MENU_NEXT_PAGE)]);
    }
}

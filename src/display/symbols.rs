// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from symbols.c, glyphs.c, files.c and
// options.c. The Git history records each change and its date.
//
// Copyright (c) Michael Allison 2024.
// Copyright (c) NetHack Development Team 2020.
// Copyright (c) Michael Allison, 2021.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Michael Allison, 2008.
// NetHack may be freely redistributed.  See license for details.

//! The map symbols in use: the built-in primary and Rogue level sets, sets
//! from the `symbols` file, the player's own symbols and switching between
//! them.
//! C: symbols.c

use std::fmt::Write as _;

use crate::display::Display;
use crate::game::Game;
use nethack_data::tables::ids::{
    MAXMCLASSES, MAXOCLASSES, MAXPCHARS, ROCK_CLASS, S_dnstair, S_hodoor,
};
use nethack_data::tables::ids::{S_ndoor, S_upstair, S_vodoor};
use nethack_data::tables::{DEF_MONSYMS, DEF_OC_SYMS, DEF_R_OC_SYMS, DEF_WARNSYMS, DEFSYMS};

/// C `WARNCOUNT`: warning levels.
pub(crate) const WARNCOUNT: usize = 6;
/// C `MAXOTHER`: the other symbols (`SYM_NOTHING` .. `SYM_HERO_OVERRIDE`).
const MAXOTHER: usize = 6;
/// C `SYM_OFF_*`: where each kind of symbol starts in a symbol array.
pub(super) const SYM_OFF_P: usize = 0;
pub(crate) const SYM_OFF_O: usize = SYM_OFF_P + MAXPCHARS as usize;
pub(crate) const SYM_OFF_M: usize = SYM_OFF_O + MAXOCLASSES as usize;
pub(crate) const SYM_OFF_W: usize = SYM_OFF_M + MAXMCLASSES as usize;
pub(crate) const SYM_OFF_X: usize = SYM_OFF_W + WARNCOUNT;
pub const SYM_MAX: usize = SYM_OFF_X + MAXOTHER;
/// C `enum misc_symbols`.
pub(crate) const SYM_NOTHING: usize = 0;
pub(crate) const SYM_UNEXPLORED: usize = 1;
pub(crate) const SYM_BOULDER: usize = 2;
pub(super) const SYM_INVISIBLE: usize = 3;
pub(super) const SYM_PET_OVERRIDE: usize = 4;
pub(super) const SYM_HERO_OVERRIDE: usize = 5;
/// C `DEF_NOTHING`, `DEF_INVISIBLE`.
const DEF_NOTHING: u8 = b' ';
const DEF_INVISIBLE: u8 = b'I';

/// C `enum graphics_sets`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GraphicsSet {
    Primary = 0,
    Rogue = 1,
}

/// What kind of terminal or window port a symbol set is for.
/// C: enum symset_handling_types
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SymbolHandling {
    #[default]
    Unknown,
    /// C: H_IBM
    Ibm,
    /// C: H_DEC
    Dec,
    /// C: H_CURS
    Curses,
    /// C: H_MAC
    Mac,
    /// C: H_UTF8
    Utf8,
}

impl SymbolHandling {
    /// Its name in symbol files, unless the kind is unknown.
    pub(crate) fn name(self) -> Option<&'static str> {
        let known = HANDLING_NAMES.iter().skip(1);
        known
            .clone()
            .find(|(_, kind)| *kind == self)
            .map(|&(name, _)| name)
    }
}

/// The names of the kinds in symbol files.
/// C: known_handling[]
const HANDLING_NAMES: [(&str, SymbolHandling); 6] = [
    ("UNKNOWN", SymbolHandling::Unknown),
    ("IBM", SymbolHandling::Ibm),
    ("DEC", SymbolHandling::Dec),
    ("CURS", SymbolHandling::Curses),
    ("MAC", SymbolHandling::Mac),
    ("UTF8", SymbolHandling::Utf8),
];

/// What is known of a symbol set besides its symbols.
/// C: struct symsetentry
#[derive(Clone, Debug, Default)]
pub(crate) struct SymbolSet {
    pub(crate) name: Option<String>,
    /// C: desc
    description: Option<String>,
    pub(crate) handling: SymbolHandling,
    /// C: nocolor
    pub(crate) no_color: bool,
    /// Only for ordinary levels, or only for the Rogue level.
    /// C: primary, rogue
    primary_only: bool,
    rogue_only: bool,
}

/// A symbol that the player set, to write it to a configuration file.
/// C: struct _savedsym
#[derive(Clone, Debug)]
struct SavedSymbol {
    name: String,
    value: String,
    set: GraphicsSet,
}

/// Where in the `symbols` file the reader is.
#[derive(Clone, Debug)]
pub(crate) struct SymbolFileReader {
    /// Read the symbols of this set's name; without a name, list all sets.
    /// C: gs.symset_which_set
    set: GraphicsSet,
    /// C: gs.symset_list
    listed: Vec<SymbolSet>,
    /// Inside the wanted set, and past it.
    /// C: gc.chosen_symset_start, gc.chosen_symset_end
    started: bool,
    ended: bool,
}

/// The symbol state: C `gs.showsyms`, `gp.primary_syms`, `gr.rogue_syms`,
/// `go.ov_primary_syms`, `go.ov_rogue_syms` and `gc.currentgraphics`.
#[derive(Clone, Debug)]
pub struct Symbols {
    /// C: showsyms
    pub shown_symbols: [u8; SYM_MAX],
    /// C: primary_syms
    pub(crate) primary_symbols: [u8; SYM_MAX],
    /// C: rogue_syms
    pub(crate) rogue_symbols: [u8; SYM_MAX],
    /// C: ov_primary_syms
    pub(crate) override_primary_symbols: [u8; SYM_MAX],
    /// C: ov_rogue_syms
    pub(crate) override_rogue_symbols: [u8; SYM_MAX],
    /// C: currentgraphics
    pub(crate) current_graphics: GraphicsSet,
    /// The set in use for ordinary levels and for the Rogue level.
    /// C: gs.symset[]
    pub(crate) sets: [SymbolSet; 2],
    /// Colors and Unicode characters for single glyphs, for each set.
    /// C: gs.sym_customizations[][]
    pub(crate) customizations: [crate::display::glyph_customization::Customizations; 2],
    /// Newest first.
    /// C: saved_symbols
    saved: Vec<SavedSymbol>,
    /// What shows how strong a monster that the hero is warned of is.
    /// C: gw.warnsyms
    pub(crate) warning_symbols: [u8; WARNCOUNT],
    pub(crate) reader: Option<SymbolFileReader>,
}

impl Default for Symbols {
    /// The state after C's `init_symbols()`.
    fn default() -> Self {
        let mut s = Self {
            shown_symbols: [0; SYM_MAX],
            primary_symbols: [0; SYM_MAX],
            rogue_symbols: [0; SYM_MAX],
            override_primary_symbols: [0; SYM_MAX],
            override_rogue_symbols: [0; SYM_MAX],
            current_graphics: GraphicsSet::Primary,
            sets: Default::default(),
            customizations: Default::default(),
            saved: Vec::new(),
            warning_symbols: std::array::from_fn(|i| DEF_WARNSYMS[i].symbol),
            reader: None,
        };
        s.init_symbols();
        s
    }
}

impl Symbols {
    /// C: symbols.c:init_symbols()
    pub(crate) fn init_symbols(&mut self) {
        self.init_override_primary_symbols();
        self.init_override_rogue_symbols();
        self.init_primary_symbols();
        self.init_shown_symbols();
        self.init_rogue_symbols();
    }

    /// The default symbols, in every part of `shown_symbols`.
    /// C: symbols.c:init_showsyms()
    fn init_shown_symbols(&mut self) {
        let mut table = [0; SYM_MAX];
        default_symbols(&mut table);
        for i in 0..MAXOTHER {
            table[i + SYM_OFF_X] = self.other_symbol(i, GraphicsSet::Primary);
        }
        self.shown_symbols = table;
    }

    /// Shows symbol set `which_set`.
    /// C: symbols.c:assign_graphics()
    pub(crate) fn assign_graphics(&mut self, which_set: GraphicsSet) {
        let (set, overrides) = match which_set {
            GraphicsSet::Rogue => (&self.rogue_symbols, &self.override_rogue_symbols),
            GraphicsSet::Primary => (&self.primary_symbols, &self.override_primary_symbols),
        };
        for (i, shown) in self.shown_symbols.iter_mut().enumerate() {
            *shown = if overrides[i] != 0 {
                overrides[i]
            } else {
                set[i]
            };
        }
        self.current_graphics = which_set;
    }

    /// C: symbols.c:init_ov_rogue_symbols()
    fn init_override_rogue_symbols(&mut self) {
        self.override_rogue_symbols = [0; SYM_MAX];
    }

    /// C: symbols.c:init_ov_primary_symbols()
    fn init_override_primary_symbols(&mut self) {
        self.override_primary_symbols = [0; SYM_MAX];
    }

    /// One of the other symbols (`SYM_NOTHING` ..) in set `which_set`,
    /// with its default if the set has none.
    /// C: symbols.c:get_othersym()
    pub(crate) fn other_symbol(&self, index: usize, which_set: GraphicsSet) -> u8 {
        let other_index = index + SYM_OFF_X;
        let mut symbol = match which_set {
            GraphicsSet::Rogue if self.override_rogue_symbols[other_index] != 0 => {
                self.override_rogue_symbols[other_index]
            }
            GraphicsSet::Rogue => self.rogue_symbols[other_index],
            GraphicsSet::Primary if self.override_primary_symbols[other_index] != 0 => {
                self.override_primary_symbols[other_index]
            }
            GraphicsSet::Primary => self.primary_symbols[other_index],
        };
        if symbol == 0 {
            symbol = match index {
                SYM_NOTHING | SYM_UNEXPLORED => DEF_NOTHING,
                SYM_BOULDER => DEF_OC_SYMS[ROCK_CLASS as usize].symbol as u8,
                SYM_INVISIBLE => DEF_INVISIBLE,
                // The overrides intentionally have no defaults.
                _ => 0,
            };
        }
        symbol
    }

    /// C: symbols.c:init_primary_symbols()
    fn init_primary_symbols(&mut self) {
        default_symbols(&mut self.primary_symbols);
        for i in 0..MAXOTHER {
            self.primary_symbols[i + SYM_OFF_X] = self.other_symbol(i, GraphicsSet::Primary);
        }
        self.clear_symset_entry(GraphicsSet::Primary, false);
    }

    /// The Rogue level's defaults: doors as '+', stairs as '%' and the old
    /// rogue object symbols, without color.
    /// C: symbols.c:init_rogue_symbols()
    pub(crate) fn init_rogue_symbols(&mut self) {
        default_symbols(&mut self.rogue_symbols);
        for i in [S_vodoor, S_hodoor, S_ndoor] {
            self.rogue_symbols[i as usize] = b'+';
        }
        self.rogue_symbols[S_upstair as usize] = b'%';
        self.rogue_symbols[S_dnstair as usize] = b'%';
        for (i, &symbol) in DEF_R_OC_SYMS.iter().enumerate() {
            self.rogue_symbols[i + SYM_OFF_O] = symbol;
        }
        for i in 0..MAXOTHER {
            self.rogue_symbols[i + SYM_OFF_X] = self.other_symbol(i, GraphicsSet::Rogue);
        }
        self.clear_symset_entry(GraphicsSet::Rogue, false);
        self.sets[GraphicsSet::Rogue as usize].no_color = true;
    }

    /// Forgets what the symbol file said of set `which_set`, and its name if
    /// `name_too`. The glyph map keeps its custom colors until
    /// [`Display::clear_symbol_set`].
    /// C: symbols.c:clear_symsetentry()
    /// C: glyphs.c:purge_custom_entries()
    fn clear_symset_entry(&mut self, which_set: GraphicsSet, name_too: bool) {
        let set = &mut self.sets[which_set as usize];
        let name = set.name.take().filter(|_| !name_too);
        *set = SymbolSet {
            name,
            ..SymbolSet::default()
        };
        self.customizations[which_set as usize] = Default::default();
    }

    /// How the symbols shown now are meant.
    /// C macro: sym.h:SYMHANDLING()
    pub(super) fn current_handling(&self) -> SymbolHandling {
        self.sets[self.current_graphics as usize].handling
    }
}

/// The built-in symbols of the map, objects, monsters and warnings.
fn default_symbols(table: &mut [u8; SYM_MAX]) {
    for (i, d) in DEFSYMS.iter().enumerate().take(MAXPCHARS as usize) {
        table[i + SYM_OFF_P] = d.symbol;
    }
    for (i, d) in DEF_OC_SYMS.iter().enumerate() {
        table[i + SYM_OFF_O] = d.symbol as u8;
    }
    for (i, d) in DEF_MONSYMS.iter().enumerate() {
        table[i + SYM_OFF_M] = d.symbol as u8;
    }
    for (i, d) in DEF_WARNSYMS.iter().enumerate() {
        table[i + SYM_OFF_W] = d.symbol;
    }
}

impl Game {
    /// Switches the symbols shown to set `set`, as on entering and
    /// leaving the Rogue level.
    /// C: symbols.c:assign_graphics()
    pub fn assign_graphics(&mut self, set: GraphicsSet) {
        let s = &mut self.display.symbols;
        for i in 0..SYM_MAX {
            s.shown_symbols[i] = match set {
                GraphicsSet::Rogue if s.override_rogue_symbols[i] != 0 => {
                    s.override_rogue_symbols[i]
                }
                GraphicsSet::Rogue => s.rogue_symbols[i],
                GraphicsSet::Primary if s.override_primary_symbols[i] != 0 => {
                    s.override_primary_symbols[i]
                }
                GraphicsSet::Primary => s.primary_symbols[i],
            };
        }
        s.current_graphics = set;
        self.reset_glyph_map(crate::display::GlyphMapTrigger::SymChange);
    }

    /// Reads symbol set `name` from the `symbols` file and shows it.
    /// C: symbols.c:load_symset()
    pub(crate) fn load_symbol_set(&mut self, name: &str, set: GraphicsSet) -> bool {
        self.display.clear_symbol_set(set, true);
        self.display.symbols.sets[set as usize].name = Some(name.to_owned());
        if !self.read_symbol_set(set) {
            self.display.clear_symbol_set(set, true);
            return false;
        }
        self.display.switch_symbols(true);
        let current = self.display.symbols.current_graphics;
        self.display
            .apply_customizations(&mut self.options, current, true, true);
        true
    }

    /// Reads the symbols of set `set`, whose name is known, from the
    /// `symbols` file; false if it is not there.
    /// C: files.c:read_sym_file()
    pub(crate) fn read_symbol_set(&mut self, set: GraphicsSet) -> bool {
        self.read_symbol_file(set).is_some()
    }

    /// Reads the `symbols` file: the symbols of set `set`, or, if it has no
    /// name, which sets there are. `None` if there is no such file or set.
    /// C: files.c:read_sym_file()
    /// C: files.c:fopen_sym_file()
    fn read_symbol_file(&mut self, set: GraphicsSet) -> Option<Vec<SymbolSet>> {
        // C opens it by HACKPREFIX, which only NOCWD_ASSUMPTIONS can set.
        let hack_directory = self.program.playground.prefixes();
        let hack_directory = hack_directory.get(crate::program::playground::FileKind::Hack);
        let text = match hack_directory {
            Some(directory) => {
                let bytes =
                    crate::program::data_library::read(std::path::Path::new(directory), "symbols")
                        .ok()?;
                crate::program::configuration::decode_text(&bytes)
            }
            None => self.program.read_data_text("symbols")?,
        };
        self.display.symbols.reader = Some(SymbolFileReader {
            set,
            listed: Vec::new(),
            started: false,
            ended: false,
        });
        self.options.begin_config_errors(true, "symbols", false);
        self.parse_config_text(&text, Self::parse_symbol_line);
        let reader = self
            .display
            .symbols
            .reader
            .take()
            .expect("the reader was set above, and only this function takes it");
        let name = self.display.symbols.sets[set as usize].name.clone();
        if !reader.started && !reader.ended {
            if let Some(name) = &name
                && (nethack_data::support::util::fuzzy_match(
                    name.as_bytes(),
                    b"Default symbols",
                    b" -_",
                    true,
                ) || name.eq_ignore_ascii_case("default"))
            {
                self.display.clear_symbol_set(set, true);
            }
            self.end_config_errors();
            return self.display.symbols.sets[set as usize]
                .name
                .is_none()
                .then_some(reader.listed);
        }
        if !reader.ended {
            let name = name.unwrap_or("unknown".to_owned());
            self.config_error(&format!("Missing finish for symset \"{name}\""));
        }
        self.end_config_errors();
        Some(reader.listed)
    }

    /// Reads one line of the `symbols` file. Like C, the result is false if
    /// the line is good, but nothing looks at it.
    /// C: symbols.c:proc_symset_line()
    /// C: symbols.c:parse_sym_line()
    /// C: symbols.c:update_primary_symset()
    /// C: symbols.c:update_rogue_symset()
    fn parse_symbol_line(&mut self, line: &str) -> bool {
        let line = &line[..line.floor_char_boundary(crate::interface::message::BUFSZ - 1)];
        let mut line = crate::interface::colors::collapsed(line);
        if let Some(at) = line.rfind(" #") {
            line.truncate(at);
        }
        let reader = self
            .display
            .symbols
            .reader
            .as_mut()
            .expect("symbol lines are parsed only while read_symbol_file() holds a reader");
        let Some((_, value)) = line.split_once(['=', ':']) else {
            if line
                .get(..6)
                .is_some_and(|word| word.eq_ignore_ascii_case("finish"))
            {
                reader.ended |= reader.started;
                reader.started = false;
                return false;
            }
            self.config_error("No \"finish\"");
            return true;
        };
        let value = value.strip_prefix(' ').unwrap_or(value);
        let (set, started) = (reader.set, reader.started);
        let Some(symbol) = find_symbol(&line) else {
            if line.starts_with("G_") {
                // C looks the glyph up once to check it, which already adds
                // the customization.
                if !started || self.add_glyph_customization_to(&line, set) {
                    return false;
                }
            }
            self.config_error("Unknown sym keyword");
            return true;
        };
        if self.display.symbols.sets[set as usize].name.is_none() {
            if symbol.range == SYM_CONTROL {
                self.display.list_symbol_set(symbol.index, value);
            }
            return false;
        }
        if symbol.range == SYM_CONTROL {
            self.display.control_symbol_file(set, symbol.index, value);
        } else if started {
            if self.display.symbols.sets[set as usize].handling == SymbolHandling::Utf8 {
                self.add_glyph_customization_to(&line, set);
            } else {
                let value = crate::options::symbol_value(value);
                let symbols = match set {
                    GraphicsSet::Primary => &mut self.display.symbols.primary_symbols,
                    GraphicsSet::Rogue => &mut self.display.symbols.rogue_symbols,
                };
                symbols[symbol.index as usize] = value;
            }
        }
        false
    }

    /// Reads symbols that the player sets, `S_name:x`, separated by commas,
    /// the last first. False if one of them is wrong.
    /// C: symbols.c:parsesymbols()
    /// C: symbols.c:savedsym_add()
    /// C: symbols.c:savedsym_find()
    /// C: symbols.c:update_ov_primary_symset()
    /// C: symbols.c:update_ov_rogue_symset()
    pub(crate) fn parse_symbols(&mut self, text: &str, set: GraphicsSet) -> bool {
        // A comma or a colon can also be the symbol, in quotes.
        let bytes = text.as_bytes();
        let mut comma = None;
        let mut colon = None;
        for at in 1..bytes.len().saturating_sub(1) {
            let (before, after) = (bytes[at - 1], bytes[at + 1]);
            let is_quoted = before == b'\'' && after == b'\'';
            match bytes[at] {
                b',' if !is_quoted && before != b'\\' => comma = comma.or(Some(at)),
                b':' if !is_quoted => colon = colon.or(Some(at)),
                _ => {}
            }
        }
        let mut first = text;
        if let Some(at) = comma {
            if !self.parse_symbols(&text[at + 1..], set) {
                return false;
            }
            first = &text[..at];
        }
        let Some(at) = colon.or_else(|| first.find('=')) else {
            return false;
        };
        // C takes the first colon even if that is after the comma: in
        // "S_a=x,S_b:y", both symbols become "y" (UB-086, bug-compatible with C).
        let (name, value) = if at < first.len() {
            (&first[..at], &first[at + 1..])
        } else {
            let rest = &text[at + 1..];
            (first, rest.split(',').next().unwrap_or(rest))
        };
        let name = crate::interface::colors::collapsed(name);
        let value = crate::interface::colors::collapsed(value);
        // The saved statement must fit the line that reads it back.
        const SAVED_LINE_LIMIT: usize = 4 * nethack_data::support::util::BUFSZ - 1;
        if name.len() + value.len() + "ROGUESYMBOLS=:\n\0".len() > SAVED_LINE_LIMIT {
            let option = match set {
                GraphicsSet::Primary => "SYMBOLS",
                GraphicsSet::Rogue => "ROGUESYMBOLS",
            };
            self.config_error(&format!(
                "{option}={name}: value ({} chars) is too long",
                value.len()
            ));
            return false;
        }
        let symbol = find_symbol(&name);
        if symbol.is_none() && !(name.starts_with("G_") && self.add_glyph_customization(&name)) {
            return false;
        }
        if let Some(symbol) = symbol.filter(|symbol| symbol.range != SYM_CONTROL) {
            let is_code = value.len() > 1 && value.as_bytes()[..2].eq_ignore_ascii_case(b"u+");
            if is_code || self.display.symbols.sets[set as usize].handling == SymbolHandling::Utf8 {
                self.add_glyph_customization(&format!("{name}:{value}"));
            } else {
                let symbols = match set {
                    GraphicsSet::Primary => &mut self.display.symbols.override_primary_symbols,
                    GraphicsSet::Rogue => &mut self.display.symbols.override_rogue_symbols,
                };
                symbols[symbol.index as usize] = crate::options::symbol_value(&value);
            }
        }
        let saved = &mut self.display.symbols.saved;
        match saved.iter_mut().find(|s| s.set == set && s.name == name) {
            Some(known) => known.value = value,
            None => saved.insert(0, SavedSymbol { name, value, set }),
        }
        true
    }

    /// Asks for a symbol set from the `symbols` file, and shows it. True
    /// unless something is wrong with the options themselves.
    /// C: symbols.c:do_symset()
    pub(crate) fn choose_symbol_set(&mut self, set: GraphicsSet) -> bool {
        use crate::interface::window_helpers::{MenuChoice, PICK_ONE};
        const DEFAULT_NAME: &str = "Default Symbols";
        let is_rogue = set == GraphicsSet::Rogue;
        // Without a name, the file is only listed.
        let current = self.display.symbols.sets[set as usize].name.take();
        let listed = self.read_symbol_file(set);
        self.display.symbols.sets[set as usize]
            .name
            .clone_from(&current);
        let Some(listed) = listed else {
            self.print_message("Unable to access \"symbols\" file.");
            return true;
        };
        if listed.is_empty() {
            self.there("were no symbol sets found in \"symbols\".");
            return true;
        }
        let offered: Vec<SymbolSet> = listed
            .into_iter()
            .filter(|entry| {
                let excluded = if is_rogue {
                    entry.primary_only
                } else {
                    entry.rogue_only
                };
                !excluded && entry.handling != SymbolHandling::Mac
            })
            .collect();
        if offered.is_empty() {
            let what = if is_rogue { "rogue level" } else { "primary" };
            self.there(&format!("are no appropriate {what} symbol sets available."));
            return true;
        }
        let names = offered.iter().filter_map(|entry| entry.name.as_deref());
        let width = names.clone().map(str::len).max().unwrap_or(0);
        let width = width.max(DEFAULT_NAME.len()) + 2;
        let tab_separated = self.options.instance_flags.menu_tab_sep;
        let lines: Vec<String> = offered
            .iter()
            .map(|entry| {
                let name = entry.name.as_deref().unwrap_or_default();
                let description = entry.description.as_deref().unwrap_or_default();
                if tab_separated {
                    format!("{name}\t{description}")
                } else {
                    format!("{name:<width$} {description}")
                }
            })
            .collect();
        // The line after the default's for each set. If names repeat, C
        // selects each of them, and the last counts.
        let is_current = |name: &str| {
            current
                .as_deref()
                .is_some_and(|current| current.eq_ignore_ascii_case(name))
        };
        let selected = match &current {
            None => Some(0),
            Some(_) => names
                .clone()
                .enumerate()
                .filter(|(_, name)| is_current(name))
                .map(|(at, _)| at + 1)
                .last(),
        };
        let mut choices = vec![MenuChoice {
            selected: current.is_none(),
            ..MenuChoice::new(0, DEFAULT_NAME)
        }];
        choices.extend(
            lines
                .iter()
                .zip(names.clone())
                .map(|(line, name)| MenuChoice {
                    selected: is_current(name),
                    ..MenuChoice::new(0, line)
                }),
        );
        let prompt = format!(
            "Select {}symbol set:",
            if is_rogue { "rogue level " } else { "" }
        );
        let picks = self.choose_from_menu(&choices, &prompt, PICK_ONE);
        let chosen = match picks.as_deref() {
            None => None,
            Some([]) => selected,
            Some([first, second]) if Some(*first) == selected => Some(*second),
            Some([first, ..]) => Some(*first),
        };
        let Some(chosen) = chosen else {
            return true;
        };
        self.display.clear_symbol_set(set, true);
        match set {
            GraphicsSet::Rogue => self.display.symbols.init_rogue_symbols(),
            GraphicsSet::Primary => self.display.symbols.init_primary_symbols(),
        }
        if chosen > 0 {
            self.display.symbols.sets[set as usize]
                .name
                .clone_from(&offered[chosen - 1].name);
            if !self.read_symbol_set(set) {
                self.display.clear_symbol_set(set, true);
                return true;
            }
            self.display.switch_symbols(true);
        }
        if self.hero.is_on_rogue_level(&self.topology) == is_rogue {
            self.assign_graphics(set);
        }
        self.display
            .apply_customizations(&mut self.options, set, true, true);
        self.window.preference_changed("symset");
        true
    }
}

impl Display {
    /// Forgets what the symbol file said of set `set`, and its name if
    /// `name_too`, and all custom colors and characters.
    /// C: symbols.c:clear_symsetentry()
    pub(crate) fn clear_symbol_set(&mut self, set: GraphicsSet, name_too: bool) {
        let other = match set {
            GraphicsSet::Primary => GraphicsSet::Rogue,
            GraphicsSet::Rogue => GraphicsSet::Primary,
        };
        let was_unicode = self.symbols.sets[set as usize].handling == SymbolHandling::Utf8;
        self.symbols.clear_symset_entry(set, name_too);
        if was_unicode && self.symbols.sets[other as usize].handling != SymbolHandling::Utf8 {
            self.clear_custom_characters();
        }
        self.clear_custom_colors();
    }

    /// Shows the symbols of the current level's set, or the defaults unless
    /// `use_set`.
    /// C: symbols.c:switch_symbols()
    pub(crate) fn switch_symbols(&mut self, use_set: bool) {
        let s = &mut self.symbols;
        if use_set {
            for i in 0..SYM_MAX {
                s.shown_symbols[i] = match s.override_primary_symbols[i] {
                    0 => s.primary_symbols[i],
                    symbol => symbol,
                };
            }
        } else {
            s.init_primary_symbols();
            s.init_shown_symbols();
        }
    }

    /// Notes what statement `statement` of the `symbols` file says of the set
    /// that it describes, for a menu of all sets.
    /// C: symbols.c:parse_sym_line()
    fn list_symbol_set(&mut self, statement: i32, value: &str) {
        let reader = self
            .symbols
            .reader
            .as_mut()
            .expect("symbol lines are parsed only while read_symbol_file() holds a reader");
        if statement == SYMBOL_FILE_START {
            reader.listed.push(SymbolSet {
                name: Some(value.to_owned()),
                ..SymbolSet::default()
            });
            return;
        }
        let Some(latest) = reader.listed.last_mut() else {
            return;
        };
        match statement {
            SYMBOL_FILE_HANDLING => {
                if let Some(handling) = handling_from_name(value) {
                    latest.handling = handling;
                }
            }
            SYMBOL_FILE_DESCRIPTION if latest.description.is_none() => {
                latest.description = Some(value.to_owned());
            }
            SYMBOL_FILE_RESTRICTIONS => restrict(latest, value),
            _ => {}
        }
    }

    /// Does what statement `statement` of the `symbols` file says, while
    /// reading set `set`.
    /// C: symbols.c:parse_sym_line()
    /// C: symbols.c:set_symhandling()
    fn control_symbol_file(&mut self, set: GraphicsSet, statement: i32, value: &str) {
        let wanted = self.symbols.sets[set as usize].name.as_deref();
        let reader = self
            .symbols
            .reader
            .as_mut()
            .expect("symbol lines are parsed only while read_symbol_file() holds a reader");
        if statement == SYMBOL_FILE_START {
            if wanted.is_some_and(|name| name.eq_ignore_ascii_case(value)) {
                reader.started = true;
                let was_unicode = self.symbols.sets[set as usize].handling == SymbolHandling::Utf8;
                match set {
                    GraphicsSet::Rogue => self.symbols.init_rogue_symbols(),
                    GraphicsSet::Primary => self.symbols.init_primary_symbols(),
                }
                if was_unicode {
                    self.clear_custom_characters();
                }
                self.clear_custom_colors();
            }
            return;
        }
        if !reader.started {
            return;
        }
        let entry = &mut self.symbols.sets[set as usize];
        match statement {
            SYMBOL_FILE_FINISH => {
                reader.ended = true;
                reader.started = false;
            }
            SYMBOL_FILE_HANDLING => {
                entry.handling = handling_from_name(value).unwrap_or_default();
            }
            SYMBOL_FILE_COLOR => {
                let is =
                    |words: [&str; 3]| words.iter().any(|word| value.eq_ignore_ascii_case(word));
                if is(["true", "yes", "on"]) {
                    entry.no_color = false;
                } else if is(["false", "no", "off"]) {
                    entry.no_color = true;
                }
            }
            SYMBOL_FILE_RESTRICTIONS => restrict(entry, value),
            _ => {}
        }
    }

    /// The symbols that the player set, as statements of a configuration file.
    /// C: symbols.c:savedsym_strbuf()
    pub(crate) fn symbol_settings(&self) -> String {
        let mut text = String::new();
        for saved in &self.symbols.saved {
            let rogue = match saved.set {
                GraphicsSet::Primary => "",
                GraphicsSet::Rogue => "ROGUE",
            };
            let _ = writeln!(text, "{rogue}SYMBOLS={}:{}", saved.name, saved.value);
        }
        text
    }

    /// What set `set` is, as the value of its option.
    /// C: options.c:optfn_symset()
    /// C: options.c:optfn_roguesymset()
    pub(crate) fn symbol_set_text(&self, set: GraphicsSet, for_file: bool) -> String {
        let entry = &self.symbols.sets[set as usize];
        let mut text = entry.name.clone().unwrap_or("default".to_owned());
        // C gives even a configuration file that the Rogue level's set is
        // active (UB-087, bug-compatible with C).
        if (set == GraphicsSet::Rogue || !for_file)
            && self.symbols.current_graphics == set
            && entry.name.is_some()
        {
            text.push_str(", active");
        }
        if set == GraphicsSet::Primary
            && !for_file
            && let Some((name, _)) = HANDLING_NAMES[1..]
                .iter()
                .find(|(_, handling)| *handling == entry.handling)
        {
            let _ = write!(text, ", handler={name}");
        }
        text
    }
}

/// Statements of the `symbols` file, by their index in C's table.
const SYMBOL_FILE_START: i32 = 0;
const SYMBOL_FILE_FINISH: i32 = 1;
const SYMBOL_FILE_HANDLING: i32 = 2;
const SYMBOL_FILE_DESCRIPTION: i32 = 3;
const SYMBOL_FILE_COLOR: i32 = 4;
const SYMBOL_FILE_RESTRICTIONS: i32 = 5;

/// The kinds of names in `LOADSYMS`.
/// C: enum symparse_range
const SYM_CONTROL: i32 = 1;
pub(super) const SYM_PCHAR: i32 = 2;
pub(super) const SYM_OC: i32 = 3;
pub(super) const SYM_MON: i32 = 4;

fn handling_from_name(name: &str) -> Option<SymbolHandling> {
    HANDLING_NAMES
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name))
        .map(|&(_, handling)| handling)
}

/// C: known_restrictions[]
fn restrict(entry: &mut SymbolSet, value: &str) {
    if value.eq_ignore_ascii_case("primary") {
        entry.primary_only = true;
    } else if value.eq_ignore_ascii_case("rogue") {
        entry.rogue_only = true;
    }
}

/// The symbol that `text` starts with, up to a colon or equals sign. Of the
/// two symbols called `S_invisible`, C's sorted search finds the monster
/// class, as a search from the start does.
/// C: symbols.c:match_sym()
/// C: symbols.c:search_loadsyms()
/// C: symbols.c:symparse_compare()
/// C: symbols.c:symparse_find()
fn find_symbol(text: &str) -> Option<&'static nethack_data::tables::SymbolParse> {
    /// Other names; the explosions are numbered like the keys of a telephone.
    const OTHER_NAMES: [(&str, &str); 10] = [
        ("S_armour", "S_armor"),
        ("S_explode1", "S_expl_tl"),
        ("S_explode2", "S_expl_tc"),
        ("S_explode3", "S_expl_tr"),
        ("S_explode4", "S_expl_ml"),
        ("S_explode5", "S_expl_mc"),
        ("S_explode6", "S_expl_mr"),
        ("S_explode7", "S_expl_bl"),
        ("S_explode8", "S_expl_bc"),
        ("S_explode9", "S_expl_br"),
    ];
    let name = text.split([':', '=']).next().unwrap_or_default();
    let name = name.strip_suffix(' ').unwrap_or(name);
    let find = |name: &str| {
        nethack_data::tables::LOADSYMS.iter().find(|known| {
            known
                .name
                .is_some_and(|known| known.eq_ignore_ascii_case(name))
        })
    };
    find(name).or_else(|| {
        let (_, other) = OTHER_NAMES
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))?;
        find(other)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_have_other_names() {
        let index = |text| find_symbol(text).map(|symbol| symbol.index);
        assert_eq!(index("S_armour:x"), index("S_armor"));
        assert_eq!(index("s_explode5 =x"), index("S_expl_mc"));
        assert_eq!(index("G_newt:x"), None);
    }

    #[test]
    fn the_players_symbols_count_more_than_the_set() {
        let mut game = Game::new(1, 1);
        assert!(game.parse_symbols("S_pool:~,S_altar:\\x5f,S_sink:','", GraphicsSet::Primary));
        game.display.switch_symbols(true);
        let shown = |symbol: u32| game.display.symbols.shown_symbols[symbol as usize];
        assert_eq!(shown(nethack_data::tables::ids::S_pool), b'~');
        assert_eq!(shown(nethack_data::tables::ids::S_altar), b'_');
        assert_eq!(shown(nethack_data::tables::ids::S_sink), b',');
        assert!(!game.parse_symbols("S_nowhere:x", GraphicsSet::Primary));
        assert_eq!(
            game.display.symbol_settings().lines().next(),
            Some("SYMBOLS=S_pool:~")
        );
    }

    /// C's get_othersym() in symbols.c: an override wins over the set's
    /// symbol; with neither, nothing and unexplored are blank, the boulder
    /// is the rock class's '`', the invisible marker 'I', and the pet and
    /// hero overrides have no default.
    #[test]
    fn other_symbols_fall_back_to_their_defaults() {
        let mut symbols = Symbols::default();
        symbols.primary_symbols[SYM_OFF_X..].fill(0);
        symbols.rogue_symbols[SYM_OFF_X..].fill(0);
        let defaults = [
            (SYM_NOTHING, b' '),
            (SYM_UNEXPLORED, b' '),
            (SYM_BOULDER, b'`'),
            (SYM_INVISIBLE, b'I'),
            (SYM_PET_OVERRIDE, 0),
            (SYM_HERO_OVERRIDE, 0),
        ];
        for (index, symbol) in defaults {
            assert_eq!(symbols.other_symbol(index, GraphicsSet::Primary), symbol);
            assert_eq!(symbols.other_symbol(index, GraphicsSet::Rogue), symbol);
        }
        symbols.primary_symbols[SYM_OFF_X + SYM_BOULDER] = b'#';
        symbols.override_primary_symbols[SYM_OFF_X + SYM_INVISIBLE] = b'?';
        symbols.primary_symbols[SYM_OFF_X + SYM_INVISIBLE] = b'!';
        symbols.override_rogue_symbols[SYM_OFF_X + SYM_HERO_OVERRIDE] = b'@';
        let set = [
            (SYM_BOULDER, GraphicsSet::Primary, b'#'),
            (SYM_INVISIBLE, GraphicsSet::Primary, b'?'),
            (SYM_BOULDER, GraphicsSet::Rogue, b'`'),
            (SYM_HERO_OVERRIDE, GraphicsSet::Rogue, b'@'),
            (SYM_HERO_OVERRIDE, GraphicsSet::Primary, 0),
        ];
        for (index, which, symbol) in set {
            assert_eq!(
                symbols.other_symbol(index, which),
                symbol,
                "{index} {which:?}"
            );
        }
    }

    /// C's init_rogue_symbols() in symbols.c: doors are '+', stairs '%',
    /// objects take the old Rogue symbols (armor ']', amulets ',', food ':',
    /// gold '*'), monsters keep theirs, and the set has no color.
    #[test]
    fn the_rogue_level_has_its_own_doors_stairs_and_objects() {
        let symbols = Symbols::default();
        let rogue = |i: usize| symbols.rogue_symbols[i];
        let primary = |i: usize| symbols.primary_symbols[i];
        for door in [S_vodoor, S_hodoor, S_ndoor] {
            assert_eq!(rogue(door as usize), b'+');
        }
        assert_eq!(primary(S_ndoor as usize), b'.');
        assert_eq!(rogue(S_upstair as usize), b'%');
        assert_eq!(rogue(S_dnstair as usize), b'%');
        assert_eq!(rogue(nethack_data::tables::ids::S_room as usize), b'.');
        let objects = [
            (3, b']'),
            (5, b','),
            (7, b':'),
            (12, b'*'),
            (13, b'*'),
            (2, b')'),
        ];
        for (class, symbol) in objects {
            assert_eq!(rogue(SYM_OFF_O + class), symbol, "class {class}");
        }
        assert_eq!(primary(SYM_OFF_O + 3), b'[');
        assert_eq!(primary(SYM_OFF_O + 12), b'$');
        assert_eq!(rogue(SYM_OFF_M + 1), primary(SYM_OFF_M + 1));
        assert!(symbols.sets[GraphicsSet::Rogue as usize].no_color);
        assert!(!symbols.sets[GraphicsSet::Primary as usize].no_color);
    }

    /// C's assign_graphics() in symbols.c: each shown symbol is the set's
    /// override if it has one, else the set's own symbol.
    #[test]
    fn shown_symbols_take_the_override_first() {
        let mut symbols = Symbols::default();
        let pool = nethack_data::tables::ids::S_pool as usize;
        symbols.override_rogue_symbols[pool] = b'~';
        symbols.override_primary_symbols[S_ndoor as usize] = b'x';
        symbols.assign_graphics(GraphicsSet::Rogue);
        assert_eq!(symbols.current_graphics, GraphicsSet::Rogue);
        assert_eq!(symbols.shown_symbols[pool], b'~');
        assert_eq!(symbols.shown_symbols[S_ndoor as usize], b'+');
        symbols.assign_graphics(GraphicsSet::Primary);
        assert_eq!(symbols.current_graphics, GraphicsSet::Primary);
        assert_eq!(symbols.shown_symbols[pool], b'}');
        assert_eq!(symbols.shown_symbols[S_ndoor as usize], b'x');
    }

    /// C's optfn_symset() and optfn_roguesymset() in options.c: the set's
    /// name or "default", ", active" for a named set in use, and the
    /// primary set's handler when it has one; for a configuration file the
    /// primary set gives only its name, while the Rogue level's set still
    /// says it is active (UB-087).
    #[test]
    fn symbol_set_option_values_match_c() {
        let mut display = Display::default();
        assert_eq!(
            display.symbol_set_text(GraphicsSet::Primary, false),
            "default"
        );
        assert_eq!(
            display.symbol_set_text(GraphicsSet::Rogue, false),
            "default"
        );
        let primary = &mut display.symbols.sets[GraphicsSet::Primary as usize];
        primary.name = Some("DECgraphics".to_owned());
        primary.handling = SymbolHandling::Dec;
        display.symbols.sets[GraphicsSet::Rogue as usize].name = Some("RogueEpyx".to_owned());
        display.symbols.current_graphics = GraphicsSet::Primary;
        let cases = [
            (
                GraphicsSet::Primary,
                false,
                "DECgraphics, active, handler=DEC",
            ),
            (GraphicsSet::Primary, true, "DECgraphics"),
            (GraphicsSet::Rogue, false, "RogueEpyx"),
        ];
        for (set, for_file, text) in cases {
            assert_eq!(display.symbol_set_text(set, for_file), text);
        }
        display.symbols.current_graphics = GraphicsSet::Rogue;
        let cases = [
            (GraphicsSet::Primary, false, "DECgraphics, handler=DEC"),
            (GraphicsSet::Rogue, false, "RogueEpyx, active"),
            (GraphicsSet::Rogue, true, "RogueEpyx, active"),
        ];
        for (set, for_file, text) in cases {
            assert_eq!(display.symbol_set_text(set, for_file), text);
        }
    }
}

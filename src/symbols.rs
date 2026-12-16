//! The map symbols in use (`symbols.c`): the built-in primary and Rogue
//! level sets and switching between them. Loading symbol sets from the
//! `symbols` file and the `SYMBOLS` options are Phase 11.2.

use crate::game::Game;
use crate::tables::ids::{MAXMCLASSES, MAXOCLASSES, MAXPCHARS, ROCK_CLASS, S_dnstair, S_hodoor};
use crate::tables::ids::{S_ndoor, S_upstair, S_vodoor};
use crate::tables::{DEF_MONSYMS, DEF_OC_SYMS, DEF_R_OC_SYMS, DEF_WARNSYMS, DEFSYMS};

/// C `WARNCOUNT`: warning levels.
pub const WARNCOUNT: usize = 6;
/// C `MAXOTHER`: the other symbols (`SYM_NOTHING` .. `SYM_HERO_OVERRIDE`).
pub const MAXOTHER: usize = 6;
/// C `SYM_OFF_*`: where each kind of symbol starts in a symbol array.
pub const SYM_OFF_P: usize = 0;
pub const SYM_OFF_O: usize = SYM_OFF_P + MAXPCHARS as usize;
pub const SYM_OFF_M: usize = SYM_OFF_O + MAXOCLASSES as usize;
pub const SYM_OFF_W: usize = SYM_OFF_M + MAXMCLASSES as usize;
pub const SYM_OFF_X: usize = SYM_OFF_W + WARNCOUNT;
pub const SYM_MAX: usize = SYM_OFF_X + MAXOTHER;
/// C `enum misc_symbols`.
pub const SYM_NOTHING: usize = 0;
pub const SYM_UNEXPLORED: usize = 1;
pub const SYM_BOULDER: usize = 2;
pub const SYM_INVISIBLE: usize = 3;
pub const SYM_PET_OVERRIDE: usize = 4;
pub const SYM_HERO_OVERRIDE: usize = 5;
/// C `DEF_NOTHING`, `DEF_INVISIBLE`.
const DEF_NOTHING: u8 = b' ';
const DEF_INVISIBLE: u8 = b'I';

/// C `enum graphics_sets`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GraphicsSet {
    Primary = 0,
    Rogue = 1,
}

/// The symbol state: C `gs.showsyms`, `gp.primary_syms`, `gr.rogue_syms`,
/// `go.ov_primary_syms`, `go.ov_rogue_syms`, `gc.currentgraphics` and
/// each set's `no_color` (`gs.symset[].nocolor`).
#[derive(Clone, Debug)]
pub struct Symbols {
    /// C: showsyms
    pub shown_symbols: [u8; SYM_MAX],
    /// C: primary_syms
    pub primary_symbols: [u8; SYM_MAX],
    /// C: rogue_syms
    pub rogue_symbols: [u8; SYM_MAX],
    /// C: ov_primary_syms
    pub override_primary_symbols: [u8; SYM_MAX],
    /// C: ov_rogue_syms
    pub override_rogue_symbols: [u8; SYM_MAX],
    /// C: currentgraphics
    pub current_graphics: GraphicsSet,
    /// C: nocolor
    pub no_color: [bool; 2],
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
            no_color: [false; 2],
        };
        s.init_symbols();
        s
    }
}

impl Symbols {
    /// C: symbols.c:init_symbols()
    pub fn init_symbols(&mut self) {
        self.init_override_primary_symbols();
        self.init_override_rogue_symbols();
        self.init_primary_symbols();
        self.init_shown_symbols();
        self.init_rogue_symbols();
    }

    /// The default symbols, in every part of `shown_symbols`.
    /// C: symbols.c:init_showsyms()
    pub fn init_shown_symbols(&mut self) {
        let mut table = [0; SYM_MAX];
        default_symbols(&mut table);
        for i in 0..MAXOTHER {
            table[i + SYM_OFF_X] = self.other_symbol(i, GraphicsSet::Primary);
        }
        self.shown_symbols = table;
    }

    /// Shows symbol set `which_set`.
    /// C: symbols.c:assign_graphics()
    pub fn assign_graphics(&mut self, which_set: GraphicsSet) {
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
    pub fn init_override_rogue_symbols(&mut self) {
        self.override_rogue_symbols = [0; SYM_MAX];
    }

    /// C: symbols.c:init_ov_primary_symbols()
    pub fn init_override_primary_symbols(&mut self) {
        self.override_primary_symbols = [0; SYM_MAX];
    }

    /// One of the other symbols (`SYM_NOTHING` ..) in set `which_set`,
    /// with its default if the set has none.
    /// C: symbols.c:get_othersym()
    pub fn other_symbol(&self, index: usize, which_set: GraphicsSet) -> u8 {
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
    pub fn init_primary_symbols(&mut self) {
        default_symbols(&mut self.primary_symbols);
        for i in 0..MAXOTHER {
            self.primary_symbols[i + SYM_OFF_X] = self.other_symbol(i, GraphicsSet::Primary);
        }
        self.clear_symset_entry(GraphicsSet::Primary);
    }

    /// The Rogue level's defaults: doors as '+', stairs as '%' and the old
    /// rogue object symbols, without color.
    /// C: symbols.c:init_rogue_symbols()
    pub fn init_rogue_symbols(&mut self) {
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
        self.clear_symset_entry(GraphicsSet::Rogue);
        self.no_color[GraphicsSet::Rogue as usize] = true;
    }

    /// Forgets set `which_set`'s symbol set file settings; only `no_color`
    /// is kept here (C also clears its name, handling and custom colors).
    /// C: symbols.c:clear_symsetentry()
    fn clear_symset_entry(&mut self, which_set: GraphicsSet) {
        self.no_color[which_set as usize] = false;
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
        let s = &mut self.symbols;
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
}

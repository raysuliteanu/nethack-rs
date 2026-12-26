// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from display.c. The Git history records each
// change and its date.
//
// Copyright (c) Dean Luick, with acknowledgements to Kevin Darcy and Dave
//     Cohrs, 1990.
// NetHack may be freely redistributed.  See license for details.

//! The glyph map: how each glyph is drawn with the symbols and colors in
//! use (`reset_glyphmap()`).
//! C: display.c

use super::{
    ALTARCOLORS, CLR_BRIGHT_BLUE, CLR_BROWN, CLR_GRAY, CLR_GREEN, CLR_MAGENTA, CLR_RED, CLR_WHITE,
    CLR_YELLOW, EXPLODECOLORS, GLYPH_UNEXPLORED, GMAP_ROGUELEVEL, GMAP_SET, GlyphInfo, GlyphMap,
    GlyphMapTrigger, HI_DOMESTIC, MG_BW_ENGR, MG_BW_ICE, MG_BW_LAVA, MG_BW_SINK, MG_CORPSE,
    MG_DETECT, MG_FEMALE, MG_FLAG_NOOVERRIDE, MG_HERO, MG_INVIS, MG_MALE, MG_NOTHING, MG_OBJPILE,
    MG_PET, MG_RIDDEN, MG_STATUE, MG_UNEXPL, NO_COLOR, WALLCOLORS, ZAPCOLORS, glyph_is_monster,
    glyph_map_symbol, glyph_species,
};
use crate::display::Display;
use crate::display::symbols::{
    GraphicsSet, SYM_BOULDER, SYM_HERO_OVERRIDE, SYM_INVISIBLE, SYM_MAX, SYM_NOTHING, SYM_OFF_M,
    SYM_OFF_O, SYM_OFF_P, SYM_OFF_W, SYM_OFF_X, SYM_PET_OVERRIDE, SYM_UNEXPLORED, SymbolHandling,
};
use crate::game::Catalog;
use crate::game::Game;
use nethack_data::tables::DEFSYMS;
use nethack_data::tables::ids::*;

impl Game {
    /// How `glyph` is drawn at (`x`, `y`): from the glyph map, with the
    /// hero's own glyph flagged (and recolored for `showrace`).
    /// C: display.c:map_glyphinfo()
    pub(crate) fn glyph_info(&self, x: i16, y: i16, glyph: i32, glyph_flags: u32) -> GlyphInfo {
        // An out-of-range glyph (a forged `\G` escape, say) is drawn as
        // unexplored rather than read past the glyph map.
        let glyph = if (0..MAX_GLYPH).contains(&glyph) {
            glyph
        } else {
            GLYPH_UNEXPLORED
        };
        let is_you = self.hero.is_at(x, y) && glyph_is_monster(glyph);
        let mut mapping = self.display.glyph_map[glyph as usize];
        if is_you {
            if !self.options.instance_flags.wc_color
                || self.hero.is_polymorphed()
                || glyph != self.hero_glyph()
            {
                // No color tweak.
            } else if self.display.has_rogue_colors() {
                mapping.color = CLR_YELLOW;
            } else if self.flags.showrace {
                mapping.color = HI_DOMESTIC;
            }
            // A symbol for the hero that screen readers know.
            if self.options.system.accessibility && glyph_flags & MG_FLAG_NOOVERRIDE == 0 {
                let symbol = SYM_HERO_OVERRIDE + SYM_OFF_X;
                if self.display.level_symbol_overrides()[symbol] != 0 {
                    mapping.symbol_index = symbol as u16;
                }
            }
            mapping.glyph_flags |= MG_HERO;
        }
        if self.options.system.accessibility
            && glyph_flags & MG_FLAG_NOOVERRIDE != 0
            && (GLYPH_PET_OFF..GLYPH_INVIS_OFF).contains(&glyph)
            && let Some(species) = glyph_species(glyph)
        {
            let class = self.catalog.monster_types[species.index()].symbol;
            mapping.symbol_index = (class as usize + SYM_OFF_M) as u16;
        }
        GlyphInfo {
            glyph,
            tty_char: self.display.symbols.shown_symbols[mapping.symbol_index as usize],
            glyph_map: mapping,
        }
    }

    /// Recomputes how every glyph is drawn, after a level change or a
    /// change of symbols or options.
    /// C: display.c:reset_glyphmap()
    pub fn reset_glyph_map(&mut self, trigger: GlyphMapTrigger) {
        let has_rogue_color = self.display.has_rogue_colors();
        if trigger == GlyphMapTrigger::LevelChange {
            self.display.glyph_map_level_flags = 0;
        }
        if self.display.glyph_map_level_flags == 0 {
            self.display.glyph_map_level_flags |= GMAP_SET;
            if self.topology.is_named(self.hero.level, "rogue") {
                self.display.glyph_map_level_flags |= GMAP_ROGUELEVEL;
            }
        }
        let use_color = self.options.instance_flags.wc_color;
        let shown_symbols = self.display.symbols.shown_symbols;
        let monster = |i: i32| &self.catalog.monster_types[i as usize];
        let object_color = |i: i32| self.catalog.object_types.types[i as usize].color;
        // What screen readers know pets by. C looks up the symbol's value as if
        // it were a place in the table (UB-094, bug-compatible with C).
        let pet_override = self.display.level_symbol_overrides()[SYM_PET_OVERRIDE + SYM_OFF_X];
        let overrides_pets =
            self.options.system.accessibility && shown_symbols[pet_override as usize] != b' ';
        let mut map = std::mem::take(&mut self.display.glyph_map);
        map.resize(MAX_GLYPH as usize, GlyphMap::default());
        for glyph in 0..MAX_GLYPH {
            let mut flags = 0;
            let mut symbol_position;
            let mut color;
            if glyph >= GLYPH_NOTHING_OFF {
                symbol_position = SYM_NOTHING + SYM_OFF_X;
                color = NO_COLOR;
                flags |= MG_NOTHING;
            } else if glyph >= GLYPH_UNEXPLORED_OFF {
                symbol_position = SYM_UNEXPLORED + SYM_OFF_X;
                color = NO_COLOR;
                flags |= MG_UNEXPL;
            } else if glyph >= GLYPH_STATUE_FEM_PILETOP_OFF {
                symbol_position =
                    monster(glyph - GLYPH_STATUE_FEM_PILETOP_OFF).symbol as usize + SYM_OFF_M;
                color = object_color(i32::from(STATUE.0));
                flags |= MG_STATUE | MG_FEMALE | MG_OBJPILE;
            } else if glyph >= GLYPH_STATUE_MALE_PILETOP_OFF {
                symbol_position =
                    monster(glyph - GLYPH_STATUE_MALE_PILETOP_OFF).symbol as usize + SYM_OFF_M;
                color = object_color(i32::from(STATUE.0));
                flags |= MG_STATUE | MG_MALE | MG_OBJPILE;
            } else if glyph >= GLYPH_BODY_PILETOP_OFF {
                symbol_position =
                    self.catalog.object_types.types[CORPSE.index()].class as usize + SYM_OFF_O;
                color = monster(glyph - GLYPH_BODY_PILETOP_OFF).color;
                flags |= MG_CORPSE | MG_OBJPILE;
            } else if glyph >= GLYPH_OBJ_PILETOP_OFF {
                let offset = glyph - GLYPH_OBJ_PILETOP_OFF;
                symbol_position = if offset == i32::from(BOULDER.0) {
                    SYM_BOULDER + SYM_OFF_X
                } else {
                    self.catalog.object_types.types[offset as usize].class as usize + SYM_OFF_O
                };
                color = object_color(offset);
                flags |= MG_OBJPILE;
            } else if glyph >= GLYPH_STATUE_FEM_OFF {
                symbol_position = monster(glyph - GLYPH_STATUE_FEM_OFF).symbol as usize + SYM_OFF_M;
                color = object_color(i32::from(STATUE.0));
                flags |= MG_STATUE | MG_FEMALE;
            } else if glyph >= GLYPH_STATUE_MALE_OFF {
                symbol_position =
                    monster(glyph - GLYPH_STATUE_MALE_OFF).symbol as usize + SYM_OFF_M;
                color = object_color(i32::from(STATUE.0));
                flags |= MG_STATUE | MG_MALE;
            } else if glyph >= GLYPH_WARNING_OFF {
                let offset = (glyph - GLYPH_WARNING_OFF) as usize;
                symbol_position = offset + SYM_OFF_W;
                color = nethack_data::tables::DEF_WARNSYMS[offset].color;
            } else if glyph >= GLYPH_EXPLODE_OFF {
                let kind = ((glyph - GLYPH_EXPLODE_OFF) / 9) as usize;
                let offset = (glyph - GLYPH_EXPLODE_OFF) % 9;
                symbol_position = S_expl_tl as usize + offset as usize + SYM_OFF_P;
                color = EXPLODECOLORS[kind];
            } else if glyph >= GLYPH_SWALLOW_OFF {
                let offset = glyph - GLYPH_SWALLOW_OFF;
                symbol_position = (S_sw_tl as usize + (offset & 0x7) as usize) + SYM_OFF_P;
                color = monster(offset >> 3).color;
            } else if glyph >= GLYPH_CMAP_C_OFF {
                let map_symbol = S_digbeam as usize + (glyph - GLYPH_CMAP_C_OFF) as usize;
                symbol_position = map_symbol + SYM_OFF_P;
                color = DEFSYMS[map_symbol].color;
            } else if glyph >= GLYPH_ZAP_OFF {
                let offset = glyph - GLYPH_ZAP_OFF;
                symbol_position = (S_vbeam as usize + (offset & 0x3) as usize) + SYM_OFF_P;
                color = ZAPCOLORS[(offset >> 2) as usize];
            } else if glyph >= GLYPH_CMAP_B_OFF {
                let map_symbol = S_grave + (glyph - GLYPH_CMAP_B_OFF) as u32;
                let symbol = shown_symbols[map_symbol as usize + SYM_OFF_P];
                symbol_position = map_symbol as usize + SYM_OFF_P;
                color = DEFSYMS[map_symbol as usize].color;
                if !use_color {
                    let same = |c: u32| symbol == shown_symbols[c as usize + SYM_OFF_P];
                    if (map_symbol == S_lava || map_symbol == S_lavawall)
                        && (same(S_pool) || same(S_water))
                    {
                        flags |= MG_BW_LAVA;
                    } else if map_symbol == S_ice && (same(S_room) || same(S_darkroom)) {
                        flags |= MG_BW_ICE;
                    } else if map_symbol == S_sink && same(S_fountain) {
                        flags |= MG_BW_SINK;
                    }
                }
            } else if glyph >= GLYPH_ALTAR_OFF {
                symbol_position = S_altar as usize + SYM_OFF_P;
                color = ALTARCOLORS[(glyph - GLYPH_ALTAR_OFF) as usize];
            } else if glyph >= GLYPH_CMAP_A_OFF {
                let map_symbol = S_ndoor + (glyph - GLYPH_CMAP_A_OFF) as u32;
                symbol_position = map_symbol as usize + SYM_OFF_P;
                let symbol = shown_symbols[symbol_position];
                let mut c = DEFSYMS[map_symbol as usize].color;
                if map_symbol == S_litcorr && symbol == shown_symbols[S_corr as usize + SYM_OFF_P] {
                    c = CLR_WHITE;
                } else if map_symbol == S_engrcorr
                    && (symbol == shown_symbols[S_corr as usize + SYM_OFF_P]
                        || symbol == shown_symbols[S_litcorr as usize + SYM_OFF_P])
                {
                    flags |= MG_BW_ENGR;
                }
                color = c;
            } else if glyph >= GLYPH_CMAP_MAIN_OFF {
                // The walls of the main dungeon, the Mines, Gehennom, Fort
                // Ludios and Sokoban, in that order.
                let offset = ((glyph - GLYPH_CMAP_MAIN_OFF) % 11) as usize;
                let set = ((glyph - GLYPH_CMAP_MAIN_OFF) / 11) as usize;
                symbol_position = S_vwall as usize + offset + SYM_OFF_P;
                color = WALLCOLORS[set];
            } else if glyph >= GLYPH_CMAP_STONE_OFF {
                symbol_position = SYM_OFF_P;
                color = DEFSYMS[S_stone as usize].color;
            } else if glyph >= GLYPH_OBJ_OFF {
                let offset = glyph - GLYPH_OBJ_OFF;
                symbol_position = if offset == i32::from(BOULDER.0) {
                    SYM_BOULDER + SYM_OFF_X
                } else {
                    self.catalog.object_types.types[offset as usize].class as usize + SYM_OFF_O
                };
                color = object_color(offset);
            } else if glyph >= GLYPH_RIDDEN_FEM_OFF {
                symbol_position = monster(glyph - GLYPH_RIDDEN_FEM_OFF).symbol as usize + SYM_OFF_M;
                color = monster(glyph - GLYPH_RIDDEN_FEM_OFF).color;
                flags |= MG_RIDDEN | MG_FEMALE;
            } else if glyph >= GLYPH_RIDDEN_MALE_OFF {
                symbol_position =
                    monster(glyph - GLYPH_RIDDEN_MALE_OFF).symbol as usize + SYM_OFF_M;
                color = monster(glyph - GLYPH_RIDDEN_MALE_OFF).color;
                flags |= MG_RIDDEN | MG_MALE;
            } else if glyph >= GLYPH_BODY_OFF {
                symbol_position =
                    self.catalog.object_types.types[CORPSE.index()].class as usize + SYM_OFF_O;
                color = monster(glyph - GLYPH_BODY_OFF).color;
                flags |= MG_CORPSE;
            } else if glyph >= GLYPH_DETECT_FEM_OFF {
                symbol_position = monster(glyph - GLYPH_DETECT_FEM_OFF).symbol as usize + SYM_OFF_M;
                color = monster(glyph - GLYPH_DETECT_FEM_OFF).color;
                flags |= MG_DETECT | MG_FEMALE;
            } else if glyph >= GLYPH_DETECT_MALE_OFF {
                symbol_position =
                    monster(glyph - GLYPH_DETECT_MALE_OFF).symbol as usize + SYM_OFF_M;
                color = monster(glyph - GLYPH_DETECT_MALE_OFF).color;
                flags |= MG_DETECT | MG_MALE;
            } else if glyph >= GLYPH_INVIS_OFF {
                symbol_position = SYM_INVISIBLE + SYM_OFF_X;
                color = NO_COLOR;
                flags |= MG_INVIS;
            } else if glyph >= GLYPH_PET_FEM_OFF {
                symbol_position = monster(glyph - GLYPH_PET_FEM_OFF).symbol as usize + SYM_OFF_M;
                color = monster(glyph - GLYPH_PET_FEM_OFF).color;
                flags |= MG_PET | MG_FEMALE;
            } else if glyph >= GLYPH_PET_MALE_OFF {
                symbol_position = monster(glyph - GLYPH_PET_MALE_OFF).symbol as usize + SYM_OFF_M;
                color = monster(glyph - GLYPH_PET_MALE_OFF).color;
                flags |= MG_PET | MG_MALE;
            } else if glyph >= GLYPH_MON_FEM_OFF {
                symbol_position = monster(glyph - GLYPH_MON_FEM_OFF).symbol as usize + SYM_OFF_M;
                color = monster(glyph - GLYPH_MON_FEM_OFF).color;
                flags |= MG_FEMALE;
            } else {
                symbol_position = monster(glyph).symbol as usize + SYM_OFF_M;
                color = monster(glyph).color;
                flags |= MG_MALE;
            }
            if overrides_pets && flags & MG_PET != 0 {
                symbol_position = SYM_PET_OVERRIDE + SYM_OFF_X;
            }
            if has_rogue_color
                && let Some(rogue_color) = self.display.rogue_glyph_color(&self.catalog, glyph)
            {
                color = rogue_color;
            }
            // No color on the Rogue level without its IBM graphics, or
            // without color; every ported window port has all 16 colors
            // (C has_color()).
            let color = if (self.display.glyph_map_level_flags & GMAP_ROGUELEVEL != 0
                && !has_rogue_color)
                || !use_color
                || color as usize >= 16
            {
                NO_COLOR
            } else {
                color
            };
            map[glyph as usize] = GlyphMap {
                glyph_flags: flags,
                symbol_index: symbol_position as u16,
                color,
                // These stay.
                ..map[glyph as usize]
            };
        }
        self.display.glyph_map = map;
    }
}

impl Display {
    /// The color of `glyph` in the Rogue level's IBM colors; `None` if it is
    /// as elsewhere.
    /// C: display.c:reset_glyphmap()
    fn rogue_glyph_color(&self, catalog: &Catalog, glyph: i32) -> Option<u8> {
        let is_monster_remains = (GLYPH_BODY_OFF..GLYPH_RIDDEN_OFF).contains(&glyph)
            || (GLYPH_STATUE_OFF..GLYPH_OBJ_PILETOP_OFF).contains(&glyph)
            || (GLYPH_BODY_PILETOP_OFF..GLYPH_UNEXPLORED_OFF).contains(&glyph);
        if is_monster_remains {
            return Some(CLR_RED);
        }
        let object = if (GLYPH_OBJ_OFF..GLYPH_CMAP_OFF).contains(&glyph) {
            Some(glyph - GLYPH_OBJ_OFF)
        } else if (GLYPH_OBJ_PILETOP_OFF..GLYPH_BODY_PILETOP_OFF).contains(&glyph) {
            Some(glyph - GLYPH_OBJ_PILETOP_OFF)
        } else {
            None
        };
        if let Some(object) = object {
            return Some(match catalog.object_types.types[object as usize].class {
                COIN_CLASS => CLR_YELLOW,
                FOOD_CLASS => CLR_RED,
                _ => CLR_BRIGHT_BLUE,
            });
        }
        match glyph {
            GLYPH_MON_MALE_OFF..GLYPH_MON_FEM_OFF => Some(CLR_YELLOW),
            // The other monsters and the "I" of an unseen one.
            GLYPH_MON_FEM_OFF..GLYPH_OBJ_OFF => Some(NO_COLOR),
            // Beams and the insides of engulfers.
            GLYPH_ZAP_OFF..GLYPH_CMAP_C_OFF | GLYPH_SWALLOW_OFF..GLYPH_EXPLODE_OFF => {
                Some(NO_COLOR)
            }
            GLYPH_WARNING_OFF..GLYPH_STATUE_OFF => Some(NO_COLOR),
            GLYPH_CMAP_MAIN_OFF..GLYPH_CMAP_MINES_OFF
            | GLYPH_CMAP_A_OFF..GLYPH_ZAP_OFF
            | GLYPH_CMAP_C_OFF..GLYPH_SWALLOW_OFF => {
                let no_color = self.symbols.sets[GraphicsSet::Rogue as usize].no_color;
                Some(map_symbol_rogue_color(glyph_map_symbol(glyph), no_color))
            }
            _ => None,
        }
    }

    /// Whether the Rogue level shows as on an IBM PC, in its colors.
    /// C macro: display.c:HAS_ROGUE_IBM_GRAPHICS()
    fn has_rogue_colors(&self) -> bool {
        self.symbols.current_graphics == GraphicsSet::Rogue
            && self.symbols.current_handling() == SymbolHandling::Ibm
            && !self.symbols.sets[GraphicsSet::Rogue as usize].no_color
    }

    /// The player's own symbols for the hero's level.
    fn level_symbol_overrides(&self) -> &[u8; SYM_MAX] {
        if self.glyph_map_level_flags & GMAP_ROGUELEVEL != 0 {
            &self.symbols.override_rogue_symbols
        } else {
            &self.symbols.override_primary_symbols
        }
    }
}

/// The color the Rogue level's IBM graphics give map symbol `map_symbol`
/// (`no_color` is that symbol set's setting).
/// C: display.c:cmap_to_roguecolor()
fn map_symbol_rogue_color(map_symbol: u32, no_color: bool) -> u8 {
    if no_color {
        return NO_COLOR;
    }
    if (S_vwall..=S_hcdoor).contains(&map_symbol) {
        CLR_BROWN
    } else if (S_arrow_trap..=S_polymorph_trap).contains(&map_symbol) {
        CLR_MAGENTA
    } else if map_symbol == S_corr || map_symbol == S_litcorr {
        CLR_GRAY
    } else if (S_room..=S_water).contains(&map_symbol) && map_symbol != S_darkroom {
        CLR_GREEN
    } else {
        NO_COLOR
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's cmap_to_roguecolor() in display.c: walls and doors are brown,
    /// traps magenta, corridors gray, the rest of the floor through water
    /// green except the dark part of a room; a set without color has none.
    #[test]
    fn rogue_level_map_colors_match_c() {
        let cases = [
            (S_stone, NO_COLOR),
            (S_vwall, CLR_BROWN),
            (S_hcdoor, CLR_BROWN),
            (S_bars, NO_COLOR),
            (S_tree, NO_COLOR),
            (S_room, CLR_GREEN),
            (S_darkroom, NO_COLOR),
            (S_engroom, CLR_GREEN),
            (S_corr, CLR_GRAY),
            (S_litcorr, CLR_GRAY),
            (S_engrcorr, CLR_GREEN),
            (S_water, CLR_GREEN),
            (S_arrow_trap, CLR_MAGENTA),
            (S_polymorph_trap, CLR_MAGENTA),
            (S_vibrating_square, NO_COLOR),
            (S_digbeam, NO_COLOR),
        ];
        for (symbol, color) in cases {
            assert_eq!(
                map_symbol_rogue_color(symbol, false),
                color,
                "symbol {symbol}"
            );
            assert_eq!(
                map_symbol_rogue_color(symbol, true),
                NO_COLOR,
                "symbol {symbol}"
            );
        }
    }
}

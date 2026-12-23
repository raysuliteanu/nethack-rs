// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from display.c, glyphs.c, dungeon.c,
// region.c, mon.c, worm.c, engrave.c, invent.c and mkroom.c. The Git history
// records each change and its date.
//
// Copyright (c) Dean Luick, with acknowledgements to Kevin Darcy and Dave
//     Cohrs, 1990.
// Copyright (c) Michael Allison, 2021.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) 1996 by Jean-Christophe Collet
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2009.
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! What the hero sees drawn on the map (`display.c`, and `glyph_map_symbol()`
//! from `glyphs.c`): the hero's memory of each position, the glyph buffer,
//! `update_location()` for what the hero sees, senses or remembers (hallucination
//! draws on the display RNG), temporary glyphs (`temporary_glyph_at()`), the engulfed
//! and underwater views, the glyph map (how each glyph is drawn with the
//! symbols in use), and the redraw (`redraw_screen()`) and flush
//! (`flush_screen()`) that send glyphs to the window port.
//!
//! The rest of `glyphs.c`, which customizes glyphs from options and symbol
//! set files, is in `glyph_customization.rs`.
//! C: display.c
//! C: glyphs.c

pub mod glyph_customization;
pub mod light;
pub mod symbols;
pub mod vision;

use crate::display::symbols::{
    GraphicsSet, SYM_BOULDER, SYM_HERO_OVERRIDE, SYM_INVISIBLE, SYM_MAX, SYM_NOTHING, SYM_OFF_M,
    SYM_OFF_O, SYM_OFF_P, SYM_OFF_W, SYM_OFF_X, SYM_PET_OVERRIDE, SYM_UNEXPLORED, SymbolHandling,
};
use crate::display::vision::{SV0, SV1, SV2, SV3, SV4, SV5, SV6, SV7};
use crate::dungeon::drawbridge::{DB_ICE, DB_LAVA, DB_MOAT, DB_UNDER};
use crate::dungeon::level::{COLNO, Coord, ROWNO, Terrain};
use crate::game::{Game, MonsterId, ObjectId};
use crate::object::OBJ_FLOOR;
use crate::tables::DEFSYMS;
use crate::tables::ids::*;

/// C: NO_GLYPH
pub const NO_GLYPH: i32 = MAX_GLYPH;
/// C: GLYPH_UNEXPLORED, GLYPH_INVISIBLE
pub const GLYPH_UNEXPLORED: i32 = GLYPH_UNEXPLORED_OFF;
pub const GLYPH_INVISIBLE: i32 = GLYPH_INVIS_OFF;

/// The number of trap symbols.
/// C: MAXTCHARS
const MAXTCHARS: u32 = TRAPNUM as u32 - 1;

/// C: PHYSICALLY_SEEN, DETECTED
const PHYSICALLY_SEEN: i32 = 0x1;
const DETECTED: i32 = 0x2;

/// C: M_AP_*
const APPEARANCE_NOTHING: u8 = 0;
pub(crate) const APPEARANCE_FURNITURE: u8 = 1;
pub(crate) const APPEARANCE_OBJECT: u8 = 2;
const APPEARANCE_MONSTER: u8 = 3;

/// The wall modes.
/// C: WM_MASK
pub(crate) const WM_MASK: u8 = 0x07;
const WM_C_OUTER: u8 = 1;
const WM_C_INNER: u8 = 2;
const WM_T_LONG: u8 = 1;
const WM_T_BL: u8 = 2;
const WM_T_BR: u8 = 3;
const WM_X_TL: u8 = 1;
const WM_X_TR: u8 = 2;
const WM_X_BL: u8 = 3;
const WM_X_BR: u8 = 4;
const WM_X_TLBR: u8 = 5;
const WM_X_BLTR: u8 = 6;

/// Door states, and which way a ladder goes.
/// C: D_BROKEN, D_ISOPEN, LA_DOWN
const D_BROKEN: u8 = 0x01;
const D_ISOPEN: u8 = 0x02;

/// Altar alignments.
/// C: AM_MASK, enum altar_types
const AM_MASK: u8 = 0x07;
const AM_CHAOTIC: u8 = 0x01;
const AM_NEUTRAL: u8 = 0x02;
const AM_LAWFUL: u8 = 0x04;
pub const AM_SANCTUM: u8 = 0x10;

/// Rows `T_d`, `T_l`, `T_u`, `T_r`.
/// C: wall_matrix[][]
const WALL_MATRIX: [[u32; 5]; 4] = [
    [S_stone, S_tlcorn, S_trcorn, S_hwall, S_tdwall],
    [S_stone, S_trcorn, S_brcorn, S_vwall, S_tlwall],
    [S_stone, S_brcorn, S_blcorn, S_hwall, S_tuwall],
    [S_stone, S_blcorn, S_tlcorn, S_vwall, S_trwall],
];
const T_D: usize = 0;
const T_L: usize = 1;
const T_U: usize = 2;
const T_R: usize = 3;
const T_STONE: usize = 0;
const T_TLCORN: usize = 1;
const T_TRCORN: usize = 2;
const T_HWALL: usize = 3;
const T_TDWALL: usize = 4;

/// Rows `C_bl`, `C_tl`, `C_tr`, `C_br`.
/// C: cross_matrix[][]
const CROSS_MATRIX: [[u32; 6]; 4] = [
    [S_brcorn, S_blcorn, S_tlcorn, S_tuwall, S_trwall, S_crwall],
    [S_blcorn, S_tlcorn, S_trcorn, S_trwall, S_tdwall, S_crwall],
    [S_tlcorn, S_trcorn, S_brcorn, S_tdwall, S_tlwall, S_crwall],
    [S_trcorn, S_brcorn, S_blcorn, S_tlwall, S_tuwall, S_crwall],
];
const C_BL: usize = 0;
const C_TL: usize = 1;
const C_TR: usize = 2;
const C_BR: usize = 3;
const C_TRCORN: usize = 0;
const C_BRCORN: usize = 1;
const C_BLCORN: usize = 2;
const C_TLWALL: usize = 3;
const C_TUWALL: usize = 4;
const C_CRWALL: usize = 5;

/// How a glyph is drawn: its symbol, color and `MG_*` flags. (without the
/// tile and custom color, which no ported window port uses).
/// C: glyph_map
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GlyphMap {
    /// C: glyphflags
    pub glyph_flags: u32,
    /// C: symidx
    pub symbol_index: u16,
    pub color: u8,
    /// A color that the symbol set or the player gave it, or 0.
    /// C: customcolor
    pub custom_color: u32,
    /// The closest of a terminal's 256 colors to that, or 0.
    /// C: color256idx
    pub terminal_color: u16,
    /// A character that the symbol set or the player gave it.
    /// C: u
    pub character: Option<char>,
}

/// A glyph with how it is drawn at one position.
/// C: glyph_info
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GlyphInfo {
    pub glyph: i32,
    /// C: ttychar
    pub tty_char: u8,
    /// C: gm
    pub glyph_map: GlyphMap,
}

/// Glyph flags.
/// C: MG_HERO, MG_CORPSE and the other `MG_*`
pub const MG_HERO: u32 = 0x00001;
pub const MG_CORPSE: u32 = 0x00002;
pub const MG_INVIS: u32 = 0x00004;
pub const MG_DETECT: u32 = 0x00008;
pub const MG_PET: u32 = 0x00010;
pub const MG_RIDDEN: u32 = 0x00020;
pub const MG_STATUE: u32 = 0x00040;
pub const MG_OBJPILE: u32 = 0x00080;
pub const MG_BW_LAVA: u32 = 0x00100;
pub const MG_BW_ICE: u32 = 0x00200;
pub const MG_BW_SINK: u32 = 0x00200;
pub const MG_BW_ENGR: u32 = 0x00200;
pub const MG_NOTHING: u32 = 0x00400;
pub const MG_UNEXPL: u32 = 0x00800;
pub const MG_MALE: u32 = 0x01000;
pub const MG_FEMALE: u32 = 0x02000;

/// Ignore the accessibility symbol overrides.
/// C: MG_FLAG_NOOVERRIDE
pub const MG_FLAG_NOOVERRIDE: u32 = 0x01;

/// C: enum glyphmap_change_triggers
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GlyphMapTrigger {
    LevelChange,
    SymChange,
    OptionChange,
    NewGame,
    AccessibilityChange,
}

/// Bits of the glyph map's flags for a level.
/// C: gg.glyphmap_perlevel_flags
const GMAP_SET: u32 = 0x0001;
const GMAP_ROGUELEVEL: u32 = 0x0002;

/// Colors.
/// C: CLR_BLACK and the other colors of `color.h`
const CLR_BLACK: u8 = 0;
const CLR_RED: u8 = 1;
const CLR_GREEN: u8 = 2;
const CLR_BROWN: u8 = 3;
const CLR_BLUE: u8 = 4;
const CLR_MAGENTA: u8 = 5;
const CLR_GRAY: u8 = 7;
pub const NO_COLOR: u8 = 8;
const CLR_ORANGE: u8 = 9;
const CLR_YELLOW: u8 = 11;
const CLR_BRIGHT_BLUE: u8 = 12;
const CLR_BRIGHT_MAGENTA: u8 = 13;
const CLR_WHITE: u8 = 15;
const HI_DOMESTIC: u8 = CLR_WHITE;
const HI_ZAP: u8 = CLR_BRIGHT_BLUE;

/// The colors of rays, altars, explosions and walls (without
/// `USE_GENERAL_ALTAR_COLORS`).
/// C: zapcolors[], altarcolors[], explodecolors[], wallcolors[]
const ZAPCOLORS: [u8; 8] = [
    HI_ZAP, CLR_ORANGE, CLR_WHITE, HI_ZAP, CLR_BLACK, CLR_WHITE, CLR_GREEN, CLR_YELLOW,
];
const ALTARCOLORS: [u8; 5] = [CLR_RED, CLR_GRAY, CLR_GRAY, CLR_GRAY, CLR_BRIGHT_MAGENTA];
const EXPLODECOLORS: [u8; 7] = [
    CLR_BLACK,
    CLR_GREEN,
    CLR_BROWN,
    CLR_BLUE,
    CLR_MAGENTA,
    CLR_ORANGE,
    CLR_WHITE,
];
const WALLCOLORS: [u8; 5] = [CLR_GRAY; 5];

/// One entry of the glyph buffer: what the map window shows at a position,
/// and whether it changed since the last flush.
/// C: gbuf_entry
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GlyphBufferEntry {
    pub glyph: i32,
    /// C: ttychar
    pub tty_char: u8,
    /// C: gm
    pub glyph_map: GlyphMap,
    /// C: gnew
    pub changed: bool,
}

/// C: gg.gbuf, gg.gbuf_start, gg.gbuf_stop
#[derive(Clone, Debug)]
pub struct GlyphBuffer {
    pub rows: [[GlyphBufferEntry; COLNO]; ROWNO],
    pub start: [i16; ROWNO],
    pub stop: [i16; ROWNO],
}

impl Default for GlyphBuffer {
    fn default() -> Self {
        Self {
            rows: [[NUL_GBUF; COLNO]; ROWNO],
            start: [0; ROWNO],
            stop: [COLNO as i16 - 1; ROWNO],
        }
    }
}

/// An unexplored spot drawn as a blank.
/// C: nul_gbuf
const NUL_GBUF: GlyphBufferEntry = GlyphBufferEntry {
    glyph: GLYPH_UNEXPLORED,
    tty_char: b' ',
    glyph_map: GlyphMap {
        glyph_flags: MG_UNEXPL,
        symbol_index: 0,
        color: NO_COLOR,
        custom_color: 0,
        terminal_color: 0,
        character: None,
    },
    changed: false,
};

/// Whether `glyph` shows a monster: ordinary, pet, detected or ridden.
/// C macro: display.h:glyph_is_monster()
pub(crate) fn glyph_is_monster(glyph: i32) -> bool {
    (GLYPH_MON_OFF..GLYPH_INVIS_OFF).contains(&glyph)
        || (GLYPH_DETECT_OFF..GLYPH_BODY_OFF).contains(&glyph)
        || (GLYPH_RIDDEN_OFF..GLYPH_OBJ_OFF).contains(&glyph)
}

/// The monster type that `glyph` shows, if any.
/// C macro: display.h:glyph_to_mon()
pub(crate) fn glyph_species(glyph: i32) -> Option<i16> {
    let offset = if (GLYPH_MON_OFF..GLYPH_INVIS_OFF).contains(&glyph) {
        glyph - GLYPH_MON_OFF
    } else if (GLYPH_DETECT_OFF..GLYPH_BODY_OFF).contains(&glyph) {
        glyph - GLYPH_DETECT_OFF
    } else if (GLYPH_RIDDEN_OFF..GLYPH_OBJ_OFF).contains(&glyph) {
        glyph - GLYPH_RIDDEN_OFF
    } else {
        return None;
    };
    // Males, then females, of each kind of glyph.
    Some((offset % i32::from(NUMMONS)) as i16)
}

/// An object class's generic glyph, on its own or on top of a pile.
/// C macro: display.h:glyph_is_generic_object()
fn glyph_is_generic_object(glyph: i32) -> bool {
    let first = i32::from(FIRST_OBJECT);
    (glyph > GLYPH_OBJ_OFF && glyph < GLYPH_OBJ_OFF + first - 1)
        || (glyph > GLYPH_OBJ_PILETOP_OFF && glyph < GLYPH_OBJ_PILETOP_OFF + first - 1)
}

/// What kind of glyph `glyph` is, and its place among those of its kind, for
/// `show_glyph()`'s complaint about a bad position.
/// C: display.c:show_glyph()
fn glyph_kind(glyph: i32) -> (&'static str, i32) {
    if !(0..MAX_GLYPH).contains(&glyph) {
        return ("invalid", -1);
    }
    let first_object = i32::from(FIRST_OBJECT);
    let kinds: [(i32, &str); 39] = [
        (GLYPH_NOTHING_OFF, "nothing"),
        (GLYPH_UNEXPLORED_OFF, "unexplored"),
        (
            GLYPH_STATUE_FEM_PILETOP_OFF,
            "statue of a female monster at top of a pile",
        ),
        (
            GLYPH_STATUE_MALE_PILETOP_OFF,
            "statue of a male monster at top of a pile",
        ),
        (GLYPH_BODY_PILETOP_OFF, "body at top of a pile"),
        (
            GLYPH_OBJ_PILETOP_OFF,
            if glyph > GLYPH_OBJ_PILETOP_OFF && glyph < GLYPH_OBJ_PILETOP_OFF + first_object - 1 {
                "generic object at top of a pile"
            } else {
                "object at top of a pile"
            },
        ),
        (GLYPH_STATUE_FEM_OFF, "statue of female monster"),
        (GLYPH_STATUE_MALE_OFF, "statue of male monster"),
        (GLYPH_WARNING_OFF, "warning explosion"),
        (GLYPH_EXPLODE_FROSTY_OFF, "frosty explosion"),
        (GLYPH_EXPLODE_FIERY_OFF, "fiery explosion"),
        (GLYPH_EXPLODE_MAGICAL_OFF, "magical explosion"),
        (GLYPH_EXPLODE_WET_OFF, "wet explosion"),
        (GLYPH_EXPLODE_MUDDY_OFF, "muddy explosion"),
        (GLYPH_EXPLODE_NOXIOUS_OFF, "noxious explosion"),
        (GLYPH_EXPLODE_DARK_OFF, "dark explosion"),
        (GLYPH_SWALLOW_OFF, "swallow"),
        (GLYPH_CMAP_C_OFF, "cmap C"),
        (GLYPH_ZAP_OFF, "zap"),
        (GLYPH_CMAP_B_OFF, "cmap B"),
        (GLYPH_ALTAR_OFF, "altar"),
        (GLYPH_CMAP_A_OFF, "cmap A"),
        (GLYPH_CMAP_SOKO_OFF, "sokoban dungeon walls"),
        (GLYPH_CMAP_KNOX_OFF, "knox dungeon walls"),
        (GLYPH_CMAP_GEH_OFF, "gehennom dungeon walls"),
        (GLYPH_CMAP_MINES_OFF, "gnomish mines dungeon walls"),
        (GLYPH_CMAP_MAIN_OFF, "main dungeon walls"),
        (GLYPH_CMAP_STONE_OFF, "stone"),
        (
            GLYPH_OBJ_OFF,
            if glyph > GLYPH_OBJ_OFF && glyph < GLYPH_OBJ_OFF + first_object - 1 {
                "generic object"
            } else {
                "object"
            },
        ),
        (GLYPH_RIDDEN_FEM_OFF, "ridden female monster"),
        (GLYPH_RIDDEN_MALE_OFF, "ridden male monster"),
        (GLYPH_BODY_OFF, "body"),
        (GLYPH_DETECT_FEM_OFF, "detected female monster"),
        (GLYPH_DETECT_MALE_OFF, "detected male monster"),
        (GLYPH_INVIS_OFF, "invisible monster"),
        (GLYPH_PET_FEM_OFF, "female pet"),
        (GLYPH_PET_MALE_OFF, "male pet"),
        (GLYPH_MON_FEM_OFF, "female monster"),
        (GLYPH_MON_MALE_OFF, "male monster"),
    ];
    let &(first, text) = kinds
        .iter()
        .find(|(first, _)| glyph >= *first)
        .expect("the last kind starts at glyph 0");
    (text, glyph - first)
}

/// C macro: display.h:monnum_to_glyph()
/// C macro: display.h:petnum_to_glyph()
fn monster_glyph(species: i16, female: bool) -> i32 {
    i32::from(species)
        + if female {
            GLYPH_MON_FEM_OFF
        } else {
            GLYPH_MON_MALE_OFF
        }
}

fn pet_glyph(species: i16, female: bool) -> i32 {
    i32::from(species)
        + if female {
            GLYPH_PET_FEM_OFF
        } else {
            GLYPH_PET_MALE_OFF
        }
}

impl Game {
    /// C macro: youprop.h:Hallucination
    pub fn hallucination(&self) -> bool {
        let h = self.hero.properties[HALLUC];
        let r = self.hero.properties[HALLUC_RES];
        h.intrinsic != 0 && r.intrinsic == 0 && r.extrinsic == 0
    }

    /// The glyph of map symbol `index` (`S_*`) on the hero's level: the walls
    /// differ by dungeon.
    /// C macro: display.h:cmap_to_glyph()
    /// C: display.c:fn_cmap_to_glyph()
    pub fn map_symbol_glyph(&self, index: u32) -> i32 {
        let hero_level = self.hero.level;
        if index == S_stone {
            GLYPH_CMAP_STONE_OFF
        } else if index <= S_trwall {
            let base = if self.topology.in_mines(hero_level) {
                GLYPH_CMAP_MINES_OFF
            } else if self.topology.in_hell(hero_level) {
                GLYPH_CMAP_GEH_OFF
            } else if self.topology.is_named(hero_level, "knox") {
                GLYPH_CMAP_KNOX_OFF
            } else if self.topology.in_sokoban(hero_level) {
                GLYPH_CMAP_SOKO_OFF
            } else {
                GLYPH_CMAP_MAIN_OFF
            };
            (index - S_vwall) as i32 + base
        } else if index < S_altar {
            (index - S_ndoor) as i32 + GLYPH_CMAP_A_OFF
        } else if index == S_altar {
            altar_to_glyph(AM_NEUTRAL)
        } else if index < S_arrow_trap + MAXTCHARS {
            (index - S_grave) as i32 + GLYPH_CMAP_B_OFF
        } else if index <= S_goodpos {
            (index - S_digbeam) as i32 + GLYPH_CMAP_C_OFF
        } else {
            NO_GLYPH
        }
    }

    /// The glyph of the terrain at (`x`, `y`), as the hero sees it.
    /// C: display.c:back_to_glyph()
    pub fn back_to_glyph(&mut self, x: i16, y: i16) -> i32 {
        let position = Coord { x, y };
        let cell = *self.level.cell(position).expect("on the map");
        let seen_angles = self.level.seen_angles_at(position);
        let flags = cell.door_flags;
        let index = match cell.terrain {
            Terrain::SecretCorridor | Terrain::Stone => {
                if self.level.arboreal {
                    S_tree
                } else {
                    S_stone
                }
            }
            Terrain::Room => S_room,
            Terrain::Corridor => {
                if self.level.was_lit_at(position) || self.flags.lit_corridor {
                    S_litcorr
                } else {
                    S_corr
                }
            }
            Terrain::SecretDoor if cell.can_dig => S_tree,
            Terrain::SecretDoor
            | Terrain::HorizontalWall
            | Terrain::VerticalWall
            | Terrain::TopLeftCorner
            | Terrain::TopRightCorner
            | Terrain::BottomLeftCorner
            | Terrain::BottomRightCorner
            | Terrain::CrossWall
            | Terrain::TUpWall
            | Terrain::TDownWall
            | Terrain::TLeftWall
            | Terrain::TRightWall => {
                if seen_angles != 0 {
                    wall_angle(&cell, seen_angles).unwrap_or_else(|complaint| {
                        self.impossible(&complaint);
                        S_stone
                    })
                } else {
                    S_stone
                }
            }
            Terrain::Door => {
                if flags != 0 {
                    if flags & D_BROKEN != 0 {
                        S_ndoor
                    } else if flags & D_ISOPEN != 0 {
                        if cell.horizontal { S_hodoor } else { S_vodoor }
                    } else if cell.horizontal {
                        S_hcdoor
                    } else {
                        S_vcdoor
                    }
                } else {
                    S_ndoor
                }
            }
            Terrain::IronBars => S_bars,
            Terrain::Tree => S_tree,
            Terrain::Pool | Terrain::Moat => S_pool,
            Terrain::Stairs | Terrain::Ladder => {
                let down = flags & 2 != 0; // C LA_DOWN
                let ladder = cell.terrain == Terrain::Ladder;
                let stairway = self.level.stairs.iter().find(|s| s.position == position);
                let known_branch = stairway.is_some_and(|s| {
                    s.destination.dungeon != self.hero.level.dungeon && s.traversed
                });
                match (ladder, known_branch, down) {
                    (false, true, true) => S_brdnstair,
                    (false, true, false) => S_brupstair,
                    (false, false, true) => S_dnstair,
                    (false, false, false) => S_upstair,
                    (true, true, true) => S_brdnladder,
                    (true, true, false) => S_brupladder,
                    (true, false, true) => S_dnladder,
                    (true, false, false) => S_upladder,
                }
            }
            Terrain::Fountain => S_fountain,
            Terrain::Sink => S_sink,
            Terrain::Altar => return altar_to_glyph(flags),
            Terrain::Grave => S_grave,
            Terrain::Throne => S_throne,
            Terrain::LavaPool => S_lava,
            Terrain::LavaWall => S_lavawall,
            Terrain::Ice => S_ice,
            Terrain::Air => S_air,
            Terrain::Cloud => S_cloud,
            Terrain::Water => S_water,
            Terrain::DrawbridgeWall => {
                if cell.horizontal {
                    S_hcdbridge
                } else {
                    S_vcdbridge
                }
            }
            Terrain::DrawbridgeUp => match flags & DB_UNDER {
                DB_MOAT => S_pool,
                DB_LAVA => S_lava,
                DB_ICE => S_ice,
                _ => S_room,
            },
            Terrain::DrawbridgeDown => {
                if cell.horizontal {
                    S_hodbridge
                } else {
                    S_vodbridge
                }
            }
        };
        self.map_symbol_glyph(index)
    }

    /// C macro: display.h:hero_glyph
    pub(crate) fn hero_glyph(&self) -> i32 {
        let species = if self.hero_polymorphed() || !self.flags.showrace {
            self.hero.current_species
        } else {
            self.race.species
        };
        monster_glyph(species, self.hero_own_form_is_female())
    }

    /// The glyph of the hero's form; something random while hallucinating.
    /// C macro: display.h:mon_to_glyph(), for the hero
    pub(crate) fn hero_as_monster_glyph(&mut self) -> i32 {
        let species = self.what_monster(self.hero.current_species);
        monster_glyph(species, false) // C does not keep gy.youmonst.female.
    }

    /// Whether floor object `object` is on top of a pile.
    /// C macro: display.h:obj_is_piletop()
    fn object_is_pile_top(&self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        if o.location != OBJ_FLOOR {
            return false;
        }
        let top = self.level.objects_at[o.x as usize * ROWNO + o.y as usize]
            .expect("a floor object is on the floor");
        match self.objects.get(top).next_here {
            Some(next) => o.kind != BOULDER || self.objects.get(next).kind == BOULDER,
            None => false,
        }
    }

    /// Always on but for the endgame's Plane of Water and some special
    /// levels.
    /// C: svl.level.flags.hero_memory
    pub(crate) fn remember_glyph(&mut self, x: i16, y: i16, glyph: i32) {
        if self.level.hero_memory {
            self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph = glyph;
        }
    }

    /// The squared distance from the hero.
    /// C macro: hack.h:distu()
    pub fn distance_to_hero(&self, x: i16, y: i16) -> i32 {
        let dx = i32::from(self.hero.position.x - x);
        let dy = i32::from(self.hero.position.y - y);
        dx * dx + dy * dy
    }

    /// Records the terrain the hero last saw at (`x`, `y`).
    /// C: dungeon.c:update_lastseentyp()
    pub(crate) fn update_last_seen_terrain(&mut self, x: i16, y: i16) {
        let mut terrain = self.surface_at(x, y);
        if let Some(m) = self.monster_at_position(x, y)
            && self.monsters.get(m).appearance_kind() == APPEARANCE_FURNITURE
            && self.can_see_monster(m)
        {
            terrain = map_symbol_terrain(self.monsters.get(m).appearance);
        }
        self.level.memory[crate::dungeon::level::cell_index(x, y)].last_seen_terrain = terrain;
    }

    /// The visible gas cloud at (`x`, `y`), if any.
    /// C: region.c:visible_region_at()
    pub fn visible_region_at(&self, x: i16, y: i16) -> Option<usize> {
        self.level
            .regions
            .iter()
            .position(|r| r.visible && r.time_to_live != -2 && r.contains(x, y))
    }

    /// How `glyph` is drawn at (`x`, `y`): from the glyph map, with the
    /// hero's own glyph flagged (and recolored for `showrace`).
    /// C: display.c:map_glyphinfo()
    pub fn glyph_info(&self, x: i16, y: i16, glyph: i32, glyph_flags: u32) -> GlyphInfo {
        let is_you = self.hero_at(x, y) && glyph_is_monster(glyph);
        let mut mapping = self.glyph_map[glyph as usize];
        if is_you {
            if !self.instance_flags.wc_color
                || self.hero_polymorphed()
                || glyph != self.hero_glyph()
            {
                // No color tweak.
            } else if self.has_rogue_colors() {
                mapping.color = CLR_YELLOW;
            } else if self.flags.showrace {
                mapping.color = HI_DOMESTIC;
            }
            // A symbol for the hero that screen readers know.
            if self.system_options.accessibility && glyph_flags & MG_FLAG_NOOVERRIDE == 0 {
                let symbol = SYM_HERO_OVERRIDE + SYM_OFF_X;
                if self.level_symbol_overrides()[symbol] != 0 {
                    mapping.symbol_index = symbol as u16;
                }
            }
            mapping.glyph_flags |= MG_HERO;
        }
        if self.system_options.accessibility
            && glyph_flags & MG_FLAG_NOOVERRIDE != 0
            && (GLYPH_PET_OFF..GLYPH_INVIS_OFF).contains(&glyph)
            && let Some(species) = glyph_species(glyph)
        {
            let class = self.monster_types[species as usize].symbol;
            mapping.symbol_index = (class as usize + SYM_OFF_M) as u16;
        }
        GlyphInfo {
            glyph,
            tty_char: self.symbols.shown_symbols[mapping.symbol_index as usize],
            glyph_map: mapping,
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

    /// Recomputes how every glyph is drawn, after a level change or a
    /// change of symbols or options.
    /// C: display.c:reset_glyphmap()
    pub fn reset_glyph_map(&mut self, trigger: GlyphMapTrigger) {
        let has_rogue_color = self.has_rogue_colors();
        if trigger == GlyphMapTrigger::LevelChange {
            self.glyph_map_level_flags = 0;
        }
        if self.glyph_map_level_flags == 0 {
            self.glyph_map_level_flags |= GMAP_SET;
            if self.topology.is_named(self.hero.level, "rogue") {
                self.glyph_map_level_flags |= GMAP_ROGUELEVEL;
            }
        }
        let use_color = self.instance_flags.wc_color;
        let shown_symbols = self.symbols.shown_symbols;
        let monster = |i: i32| &self.monster_types[i as usize];
        let object_color = |i: i32| self.object_types.types[i as usize].color;
        // What screen readers know pets by. C looks up the symbol's value as if
        // it were a place in the table (UB-094, bug-compatible with C).
        let pet_override = self.level_symbol_overrides()[SYM_PET_OVERRIDE + SYM_OFF_X];
        let overrides_pets =
            self.system_options.accessibility && shown_symbols[pet_override as usize] != b' ';
        let mut map = std::mem::take(&mut self.glyph_map);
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
                color = object_color(i32::from(STATUE));
                flags |= MG_STATUE | MG_FEMALE | MG_OBJPILE;
            } else if glyph >= GLYPH_STATUE_MALE_PILETOP_OFF {
                symbol_position =
                    monster(glyph - GLYPH_STATUE_MALE_PILETOP_OFF).symbol as usize + SYM_OFF_M;
                color = object_color(i32::from(STATUE));
                flags |= MG_STATUE | MG_MALE | MG_OBJPILE;
            } else if glyph >= GLYPH_BODY_PILETOP_OFF {
                symbol_position =
                    self.object_types.types[CORPSE as usize].class as usize + SYM_OFF_O;
                color = monster(glyph - GLYPH_BODY_PILETOP_OFF).color;
                flags |= MG_CORPSE | MG_OBJPILE;
            } else if glyph >= GLYPH_OBJ_PILETOP_OFF {
                let offset = glyph - GLYPH_OBJ_PILETOP_OFF;
                symbol_position = if offset == i32::from(BOULDER) {
                    SYM_BOULDER + SYM_OFF_X
                } else {
                    self.object_types.types[offset as usize].class as usize + SYM_OFF_O
                };
                color = object_color(offset);
                flags |= MG_OBJPILE;
            } else if glyph >= GLYPH_STATUE_FEM_OFF {
                symbol_position = monster(glyph - GLYPH_STATUE_FEM_OFF).symbol as usize + SYM_OFF_M;
                color = object_color(i32::from(STATUE));
                flags |= MG_STATUE | MG_FEMALE;
            } else if glyph >= GLYPH_STATUE_MALE_OFF {
                symbol_position =
                    monster(glyph - GLYPH_STATUE_MALE_OFF).symbol as usize + SYM_OFF_M;
                color = object_color(i32::from(STATUE));
                flags |= MG_STATUE | MG_MALE;
            } else if glyph >= GLYPH_WARNING_OFF {
                let offset = (glyph - GLYPH_WARNING_OFF) as usize;
                symbol_position = offset + SYM_OFF_W;
                color = crate::tables::DEF_WARNSYMS[offset].color;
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
                symbol_position = if offset == i32::from(BOULDER) {
                    SYM_BOULDER + SYM_OFF_X
                } else {
                    self.object_types.types[offset as usize].class as usize + SYM_OFF_O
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
                    self.object_types.types[CORPSE as usize].class as usize + SYM_OFF_O;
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
            if has_rogue_color && let Some(rogue_color) = self.rogue_glyph_color(glyph) {
                color = rogue_color;
            }
            // No color on the Rogue level without its IBM graphics, or
            // without color; every ported window port has all 16 colors
            // (C has_color()).
            let color = if (self.glyph_map_level_flags & GMAP_ROGUELEVEL != 0 && !has_rogue_color)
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
        self.glyph_map = map;
    }

    /// The color of `glyph` in the Rogue level's IBM colors; `None` if it is
    /// as elsewhere.
    /// C: display.c:reset_glyphmap()
    fn rogue_glyph_color(&self, glyph: i32) -> Option<u8> {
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
            return Some(match self.object_types.types[object as usize].class {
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

    /// Puts `glyph` in the glyph buffer at (`x`, `y`), marking it changed
    /// if it differs from what is there.
    /// C: display.c:show_glyph()
    pub fn show_glyph(&mut self, x: i16, y: i16, glyph: i32) {
        if self.making_level {
            return;
        }
        if !crate::dungeon::teleport::is_on_map(x, y) {
            // Column 0 is invalid, but it's often used as a flag.
            if x != 0 {
                let (text, offset) = glyph_kind(glyph);
                self.impossible(&format!(
                    "show_glyph:  bad pos <{x},{y}> with glyph {glyph} [{text} {offset}]."
                ));
            }
            return;
        }
        if !(0..MAX_GLYPH).contains(&glyph) {
            self.impossible(&format!(
                "show_glyph:  bad glyph {glyph} [max {MAX_GLYPH}] at <{x},{y}>."
            ));
            return;
        }
        let info = self.glyph_info(x, y, glyph, 0);
        let tells = self.tells_glyph_change(x, y, glyph);
        let mut buffer = self.glyph_buffer.borrow_mut();
        let entry = &mut buffer.rows[y as usize][x as usize];
        if entry.glyph != glyph
            || entry.tty_char != info.tty_char
            || entry.glyph_map.custom_color != info.glyph_map.custom_color
            || entry.glyph_map.glyph_flags != info.glyph_map.glyph_flags
            || entry.glyph_map.color != info.glyph_map.color
            || self.instance_flags.use_background_glyph
        {
            *entry = GlyphBufferEntry {
                glyph,
                tty_char: info.tty_char,
                glyph_map: info.glyph_map,
                changed: true,
            };
            let g = &mut *buffer;
            if g.start[y as usize] > x {
                g.start[y as usize] = x;
            }
            if g.stop[y as usize] < x {
                g.stop[y as usize] = x;
            }
        }
        drop(buffer);
        if tells {
            let old_locations = std::mem::replace(&mut self.message_state.tells_locations, true);
            let (.., what, _) = self.do_screen_description(Coord { x, y }, true, 0);
            self.print_message_at(x, y, &format!("{what}."));
            self.message_state.tells_locations = old_locations;
        }
    }

    /// Whether option `mention_map` tells of `glyph` appearing at (`x`, `y`).
    /// C: display.c:show_glyph()
    fn tells_glyph_change(&self, x: i16, y: i16, glyph: i32) -> bool {
        let state = &self.program_state;
        if !self.accessibility.map_changes
            || self.accessibility.notices_blocked != 0
            || state.redrawing
            || state.game_over
            || state.output_stopped
            || self.suppress_map_output()
        {
            return false;
        }
        let old = self.glyph_buffer.borrow().rows[y as usize][x as usize];
        if old.glyph == glyph && !old.changed {
            return false;
        }
        let symbol = glyph_map_symbol(glyph);
        let was_plain = old.glyph == GLYPH_NOTHING_OFF
            || old.glyph == GLYPH_UNEXPLORED
            || (S_upstair..=S_fountain).contains(&symbol);
        let is_plain =
            (S_stone..=S_trwall).contains(&symbol) || (S_room..=S_darkroom).contains(&symbol);
        was_plain
            && !is_plain
            && !(self.accessibility.monster_notices && glyph_is_monster(glyph))
            && !glyph_is_monster(old.glyph)
            && !self.hero_at(x, y)
    }

    /// The hero's steed, or the hero as themselves, or what they mimic.
    /// C macro: display.h:display_self()
    /// C macro: display.h:maybe_display_usteed()
    /// C macro: display.h:ridden_mon_to_glyph()
    pub(crate) fn display_self(&mut self) {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        if let Some(steed) = self.hero.steed.filter(|&s| self.monster_visible(s)) {
            let m = self.monsters.get(steed);
            let (species, female) = (m.species, m.female);
            let offset = if female {
                GLYPH_RIDDEN_FEM_OFF
            } else {
                GLYPH_RIDDEN_MALE_OFF
            };
            let glyph = i32::from(self.what_monster(species)) + offset;
            self.show_glyph(x, y, glyph);
            return;
        }
        let appearance = self.hero.appearance;
        let glyph = match self.hero.appearance_type {
            APPEARANCE_NOTHING => self.hero_glyph(),
            APPEARANCE_FURNITURE => self.map_symbol_glyph(appearance),
            APPEARANCE_OBJECT => appearance as i32 + GLYPH_OBJ_OFF,
            _ => monster_glyph(appearance as i16, self.hero_own_form_is_female()),
        };
        self.show_glyph(x, y, glyph);
    }

    /// C macro: display.h:canspotself()
    pub(crate) fn can_spot_self(&self) -> bool {
        let p = &self.hero.properties;
        let is_invisible =
            (p[INVIS].intrinsic != 0 || p[INVIS].extrinsic != 0) && p[INVIS].blocked == 0;
        let invisible = is_invisible && !self.see_invisible();
        let can_see_self =
            self.blind() || self.hero.swallowed || (!invisible && !self.hero.undetected);
        can_see_self || self.senses_self()
    }

    /// C macro: display.h:senseself()
    pub(crate) fn senses_self(&self) -> bool {
        self.hero.properties[TELEPAT].extrinsic != 0 || self.detect_monsters()
    }

    /// C macro: youprop.h:Detect_monsters
    pub(crate) fn detect_monsters(&self) -> bool {
        let p = self.hero.properties[DETECT_MONSTERS];
        p.intrinsic != 0 || p.extrinsic != 0
    }

    /// Not invisible to the hero, hiding or buried.
    /// C: display.c:mon_visible()
    pub(crate) fn monster_visible(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        (!m.invisible || self.see_invisible()) && !m.undetected && !m.buried
    }

    /// C: display.c:see_with_infrared()
    pub(crate) fn see_with_infrared(&self, monster: MonsterId) -> bool {
        let p = self.hero.properties[INFRAVISION];
        let m = self.monsters.get(monster);
        !self.blind()
            && (p.intrinsic != 0 || p.extrinsic != 0)
            && self.monster_types[m.species as usize].flags3 & M3_INFRAVISIBLE != 0
            && self.vision.could_see(m.x, m.y)
    }

    /// Telepathy senses the monster.
    /// C: display.c:tp_sensemon()
    pub(crate) fn telepathy_senses_monster(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        let p = self.hero.properties[TELEPAT];
        let mindless = self.monster_types[m.species as usize].mindless();
        let d = self.distance_to_hero(m.x, m.y);
        !mindless
            && ((self.blind() && (p.intrinsic != 0 || p.extrinsic != 0))
                || (p.extrinsic != 0 && d <= self.hero.unblind_telepathy_range))
    }

    /// C macro: hack.h:MATCH_WARN_OF_MON()
    pub(crate) fn match_warn_of_monster(&self, monster: MonsterId) -> bool {
        let p = self.hero.properties[WARN_OF_MON];
        if p.intrinsic == 0 && p.extrinsic == 0 {
            return false;
        }
        let data = self.monsters.get(monster).species;
        let flags2 = self.monster_types[data as usize].flags2;
        let w = &self.action_context.warning_type;
        w.object & flags2 != 0 || w.polymorphed & flags2 != 0 || w.species == Some(data as usize)
    }

    /// Whether the hero sees monster `monster` (not just senses it).
    /// C: display.c:canseemon()
    pub fn can_see_monster(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        let seen = if m.worm_number != 0 {
            self.worm_known(monster)
        } else {
            self.vision.can_see_location(m.x, m.y) || self.see_with_infrared(monster)
        };
        seen && self.monster_visible(monster)
    }

    /// Whether the hero senses monster `monster` other than by sight.
    /// C: display.c:sensemon()
    pub fn senses_monster(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        (!self.hero.swallowed || self.hero.stuck_to == Some(monster))
            && (!self.underwater()
                || (self.distance_to_hero(m.x, m.y) <= 2 && self.is_pool(m.x, m.y)))
            && (self.detect_monsters()
                || self.telepathy_senses_monster(monster)
                || self.match_warn_of_monster(monster))
    }

    /// The hero sees or senses monster `monster`.
    /// C macro: display.h:canspotmon()
    pub fn can_spot_monster(&self, monster: MonsterId) -> bool {
        self.can_see_monster(monster) || self.senses_monster(monster)
    }

    /// Whether the hero knows that monster `monster` is invisible.
    /// C: display.c:knowninvisible()
    pub fn known_invisible(&self, monster: MonsterId) -> bool {
        const BOLT_LIM: i32 = 8;
        // C `INTRINSIC`: FROMOUTSIDE | FROMRACE | FROMEXPER.
        const INTRINSIC: i64 = 0x0700_0000;
        let m = self.monsters.get(monster);
        let p = self.hero.properties[TELEPAT];
        m.invisible
            && ((self.vision.can_see_location(m.x, m.y)
                && (self.see_invisible() || self.detect_monsters()))
                || (!self.blind()
                    && (p.intrinsic & !INTRINSIC) != 0
                    && self.distance_to_hero(m.x, m.y) <= BOLT_LIM * BOLT_LIM))
    }

    /// Whether moving into peaceful monster `monster` should not attack it.
    /// C: display.c:is_safemon()
    pub fn is_safe_monster(&self, monster: MonsterId) -> bool {
        let prop = |i: u8| {
            let p = self.hero.properties[i];
            p.intrinsic != 0 || p.extrinsic != 0
        };
        self.flags.safe_pet
            && self.monsters.get(monster).peaceful
            && self.can_spot_monster(monster)
            && !prop(CONFUSION)
            && !self.hallucination()
            && !prop(STUNNED)
    }

    /// C: display.c:mon_warning()
    pub(crate) fn monster_warning(&self, monster: MonsterId) -> bool {
        let p = self.hero.properties[WARNING];
        let m = self.monsters.get(monster);
        (p.intrinsic != 0 || p.extrinsic != 0)
            && !m.peaceful
            && self.distance_to_hero(m.x, m.y) < 100
            && i32::from(m.level) / 4 >= self.action_context.warning_level
    }

    /// Resets the glyph buffer to C's `nul_gbuf` (unexplored, drawn as a
    /// blank) everywhere, marked changed if the buffer's unused corner
    /// held something else.
    /// C: display.c:clear_glyph_buffer()
    pub fn clear_glyph_buffer(&mut self) {
        let corner = self.glyph_buffer.borrow().rows[0][0];
        let has_changed = corner.tty_char != NUL_GBUF.tty_char
            || corner.glyph_map.color != NUL_GBUF.glyph_map.color
            || corner.glyph_map.glyph_flags != NUL_GBUF.glyph_map.glyph_flags;
        let entry = GlyphBufferEntry {
            changed: has_changed,
            ..NUL_GBUF
        };
        let mut g = self.glyph_buffer.borrow_mut();
        g.rows = [[entry; COLNO]; ROWNO];
        g.start = [1; ROWNO];
        g.stop = [COLNO as i16 - 1; ROWNO];
    }
}

/// Reports a T wall whose seen angles make no sense. C reports it with
/// `impossible()` and goes on; no consistent level can get here.
/// C: display.c:t_warn()
fn warn_of_bad_wall(level: &crate::dungeon::level::Cell) {
    let wall_name = match level.terrain {
        Terrain::TUpWall => "tuwall",
        Terrain::TLeftWall => "tlwall",
        Terrain::TRightWall => "trwall",
        Terrain::TDownWall => "tdwall",
        Terrain::VerticalWall => "vwall",
        Terrain::HorizontalWall => "hwall",
        Terrain::TopLeftCorner => "tlcorner",
        Terrain::TopRightCorner => "trcorner",
        Terrain::BottomLeftCorner => "blcorner",
        Terrain::BottomRightCorner => "brcorner",
        _ => "unknown",
    };
    panic!(
        "wall_angle: {wall_name}: case {}: (impossible)",
        level.door_flags & WM_MASK
    );
}

/// C macro: display.h:altar_to_glyph()
fn altar_to_glyph(altar_mask: u8) -> i32 {
    // C enum altar_types: unaligned, chaotic, neutral, lawful, other.
    let offset = if altar_mask & AM_SANCTUM == AM_SANCTUM {
        4
    } else {
        match altar_mask & AM_MASK {
            AM_LAWFUL => 3,
            AM_NEUTRAL => 2,
            AM_CHAOTIC => 1,
            _ => 0,
        }
    };
    GLYPH_ALTAR_OFF + offset
}

/// Which wall symbol a wall shows, from the angles it was seen from and
/// its wall mode.
/// C: display.c:wall_angle()
fn wall_angle(cell: &crate::dungeon::level::Cell, seen_angles: u8) -> Result<u32, String> {
    let only = |angles: u8, bits: u8| angles & bits != 0 && angles & !bits == 0;
    let mode = cell.door_flags & WM_MASK;
    let mut seen_angles = seen_angles;
    Ok(match cell.terrain {
        Terrain::TUpWall | Terrain::TLeftWall | Terrain::TRightWall | Terrain::TDownWall => {
            let row = match cell.terrain {
                Terrain::TUpWall => {
                    seen_angles = seen_angles.rotate_right(4);
                    WALL_MATRIX[T_U]
                }
                Terrain::TLeftWall => {
                    seen_angles = seen_angles.rotate_right(2);
                    WALL_MATRIX[T_L]
                }
                Terrain::TRightWall => {
                    seen_angles = seen_angles.rotate_right(6);
                    WALL_MATRIX[T_R]
                }
                _ => WALL_MATRIX[T_D],
            };
            let column = match mode {
                0 => {
                    if seen_angles == SV4 {
                        T_TLCORN
                    } else if seen_angles == SV6 {
                        T_TRCORN
                    } else if seen_angles & (SV3 | SV5 | SV7) != 0
                        || (seen_angles & SV4 != 0 && seen_angles & SV6 != 0)
                    {
                        T_TDWALL
                    } else if seen_angles & (SV0 | SV1 | SV2) != 0 {
                        if seen_angles & (SV4 | SV6) != 0 {
                            T_TDWALL
                        } else {
                            T_HWALL
                        }
                    } else {
                        warn_of_bad_wall(cell);
                        T_STONE
                    }
                }
                WM_T_LONG => {
                    if seen_angles & (SV3 | SV4) != 0 && seen_angles & (SV5 | SV6 | SV7) == 0 {
                        T_TLCORN
                    } else if seen_angles & (SV6 | SV7) != 0 && seen_angles & (SV3 | SV4 | SV5) == 0
                    {
                        T_TRCORN
                    } else if seen_angles & SV5 != 0
                        || (seen_angles & (SV3 | SV4) != 0 && seen_angles & (SV6 | SV7) != 0)
                    {
                        T_TDWALL
                    } else {
                        if !only(seen_angles, SV0 | SV1 | SV2) {
                            warn_of_bad_wall(cell);
                        }
                        T_STONE
                    }
                }
                WM_T_BL => {
                    if only(seen_angles, SV4 | SV5) {
                        T_TLCORN
                    } else if seen_angles & (SV0 | SV1 | SV2 | SV7) != 0
                        && seen_angles & (SV3 | SV4 | SV5) == 0
                    {
                        T_HWALL
                    } else if only(seen_angles, SV6) {
                        T_STONE
                    } else {
                        T_TDWALL
                    }
                }
                WM_T_BR => {
                    if only(seen_angles, SV5 | SV6) {
                        T_TRCORN
                    } else if seen_angles & (SV0 | SV1 | SV2 | SV3) != 0
                        && seen_angles & (SV5 | SV6 | SV7) == 0
                    {
                        T_HWALL
                    } else if only(seen_angles, SV4) {
                        T_STONE
                    } else {
                        T_TDWALL
                    }
                }
                _ => return Err(format!("wall_angle: unknown T wall mode {mode}")),
            };
            row[column]
        }
        Terrain::SecretDoor if cell.can_dig => S_tree,
        Terrain::SecretDoor if cell.horizontal => horizontal_wall_angle(mode, seen_angles)?,
        Terrain::SecretDoor | Terrain::VerticalWall => match mode {
            0 => {
                if seen_angles != 0 {
                    S_vwall
                } else {
                    S_stone
                }
            }
            1 if seen_angles & (SV1 | SV2 | SV3 | SV4 | SV5) != 0 => S_vwall,
            2 if seen_angles & (SV0 | SV1 | SV5 | SV6 | SV7) != 0 => S_vwall,
            1 | 2 => S_stone,
            _ => return Err(format!("wall_angle: unknown vwall mode {mode}")),
        },
        Terrain::HorizontalWall => horizontal_wall_angle(mode, seen_angles)?,
        Terrain::TopLeftCorner => corner(mode, seen_angles, S_tlcorn, SV3 | SV4 | SV5, SV4)?,
        Terrain::TopRightCorner => corner(mode, seen_angles, S_trcorn, SV5 | SV6 | SV7, SV6)?,
        Terrain::BottomLeftCorner => corner(mode, seen_angles, S_blcorn, SV1 | SV2 | SV3, SV2)?,
        Terrain::BottomRightCorner => corner(mode, seen_angles, S_brcorn, SV7 | SV0 | SV1, SV0)?,
        Terrain::CrossWall => match mode {
            0 => {
                if seen_angles == SV0 {
                    S_brcorn
                } else if seen_angles == SV2 {
                    S_blcorn
                } else if seen_angles == SV4 {
                    S_tlcorn
                } else if seen_angles == SV6 {
                    S_trcorn
                } else if seen_angles & !(SV0 | SV1 | SV2) == 0
                    && (seen_angles & SV1 != 0 || seen_angles == (SV0 | SV2))
                {
                    S_tuwall
                } else if seen_angles & !(SV2 | SV3 | SV4) == 0
                    && (seen_angles & SV3 != 0 || seen_angles == (SV2 | SV4))
                {
                    S_trwall
                } else if seen_angles & !(SV4 | SV5 | SV6) == 0
                    && (seen_angles & SV5 != 0 || seen_angles == (SV4 | SV6))
                {
                    S_tdwall
                } else if seen_angles & !(SV0 | SV6 | SV7) == 0
                    && (seen_angles & SV7 != 0 || seen_angles == (SV0 | SV6))
                {
                    S_tlwall
                } else {
                    S_crwall
                }
            }
            WM_X_TL | WM_X_TR | WM_X_BL | WM_X_BR => {
                let row = match mode {
                    WM_X_TL => {
                        seen_angles = seen_angles.rotate_right(4);
                        CROSS_MATRIX[C_TL]
                    }
                    WM_X_TR => {
                        seen_angles = seen_angles.rotate_right(6);
                        CROSS_MATRIX[C_TR]
                    }
                    WM_X_BL => {
                        seen_angles = seen_angles.rotate_right(2);
                        CROSS_MATRIX[C_BL]
                    }
                    _ => CROSS_MATRIX[C_BR],
                };
                if seen_angles == SV4 {
                    S_stone
                } else {
                    seen_angles &= !SV4;
                    let column = if seen_angles == SV0 {
                        C_BRCORN
                    } else if seen_angles & (SV2 | SV3) != 0 {
                        if seen_angles & (SV5 | SV6 | SV7) != 0 {
                            C_CRWALL
                        } else if seen_angles & (SV0 | SV1) != 0 {
                            C_TUWALL
                        } else {
                            C_BLCORN
                        }
                    } else if seen_angles & (SV5 | SV6) != 0 {
                        if seen_angles & (SV1 | SV2 | SV3) != 0 {
                            C_CRWALL
                        } else if seen_angles & (SV0 | SV7) != 0 {
                            C_TLWALL
                        } else {
                            C_TRCORN
                        }
                    } else if seen_angles & SV1 != 0 {
                        if seen_angles & SV7 != 0 {
                            C_CRWALL
                        } else {
                            C_TUWALL
                        }
                    } else if seen_angles & SV7 != 0 {
                        if seen_angles & SV1 != 0 {
                            C_CRWALL
                        } else {
                            C_TLWALL
                        }
                    } else {
                        panic!("wall_angle: bottom of crwall check");
                    };
                    row[column]
                }
            }
            WM_X_TLBR => {
                if only(seen_angles, SV1 | SV2 | SV3) {
                    S_blcorn
                } else if only(seen_angles, SV5 | SV6 | SV7) {
                    S_trcorn
                } else if only(seen_angles, SV0 | SV4) {
                    S_stone
                } else {
                    S_crwall
                }
            }
            WM_X_BLTR => {
                if only(seen_angles, SV0 | SV1 | SV7) {
                    S_brcorn
                } else if only(seen_angles, SV3 | SV4 | SV5) {
                    S_tlcorn
                } else if only(seen_angles, SV2 | SV6) {
                    S_stone
                } else {
                    S_crwall
                }
            }
            _ => return Err("wall_angle: unknown crosswall mode".to_owned()),
        },
        other => panic!("wall_angle: unexpected wall type {other:?}"),
    })
}

/// The horizontal-wall case of `wall_angle()`.
fn horizontal_wall_angle(mode: u8, seen_angles: u8) -> Result<u32, String> {
    Ok(match mode {
        0 => {
            if seen_angles != 0 {
                S_hwall
            } else {
                S_stone
            }
        }
        1 if seen_angles & (SV3 | SV4 | SV5 | SV6 | SV7) != 0 => S_hwall,
        2 if seen_angles & (SV0 | SV1 | SV2 | SV3 | SV7) != 0 => S_hwall,
        1 | 2 => S_stone,
        _ => return Err(format!("wall_angle: unknown hwall mode {mode}")),
    })
}

/// C macro: display.c:set_corner()
fn corner(mode: u8, seen_angles: u8, which: u32, outer: u8, inner: u8) -> Result<u32, String> {
    Ok(match mode {
        0 => which,
        WM_C_OUTER => {
            if seen_angles & outer != 0 {
                which
            } else {
                S_stone
            }
        }
        WM_C_INNER => {
            if seen_angles & !inner != 0 {
                which
            } else {
                S_stone
            }
        }
        _ => return Err(format!("wall_angle: unknown corner mode {mode}")),
    })
}

/// `temporary_glyph_at()` styles and controls.
/// C: DISP_*
pub const DISP_BEAM: i16 = -1;
pub const DISP_ALL: i16 = -2;
pub const DISP_TETHER: i16 = -3;
pub const DISP_FLASH: i16 = -4;
pub const DISP_ALWAYS: i16 = -5;
pub const DISP_CHANGE: i16 = -6;
pub const DISP_END: i16 = -7;
pub const DISP_FREEMEM: i16 = -8;
/// A tethered object comes back along its path.
/// C: BACKTRACK
pub const BACKTRACK: i16 = -1;

/// C: TMP_AT_MAX_GLYPHS
const TMP_AT_MAX_GLYPHS: usize = COLNO * 2;

/// One `temporary_glyph_at()` effect in progress (C chains nested ones
/// through `prev`).
/// C: struct tmp_glyph
#[derive(Clone, Debug)]
pub struct TemporaryGlyph {
    saved: Vec<Coord>,
    style: i16,
    glyph: i32,
}

/// `display.c`'s function statics: `swallowed()`'s and `under_water()`'s
/// last position, the delayed full updates of `under_water()` and
/// `under_ground()`, `clear_screen()`'s and `flush_screen()`'s guards, and
/// `temporary_glyph_at()`'s effects, innermost last.
#[derive(Clone, Debug, Default)]
pub struct DisplayStatics {
    swallow_last: Coord,
    water_last: Coord,
    /// C: dela
    water_delay: bool,
    /// C: dela
    ground_delay: bool,
    /// C: in_cls
    clearing_screen: bool,
    delay_flushing: bool,
    /// C: tglyph
    temporary_glyphs: Vec<TemporaryGlyph>,
}

/// C macro: display.h:glyph_is_invisible()
pub fn glyph_is_invisible(glyph: i32) -> bool {
    glyph == GLYPH_INVISIBLE
}

/// C macro: display.h:glyph_is_trap()
pub fn glyph_is_trap(glyph: i32) -> bool {
    let off = GLYPH_CMAP_B_OFF + (S_arrow_trap - S_grave) as i32;
    (off..off + MAXTCHARS as i32).contains(&glyph)
}

/// C macro: display.h:glyph_is_cmap()
pub fn glyph_is_map_symbol(glyph: i32) -> bool {
    glyph >= GLYPH_CMAP_STONE_OFF && glyph < GLYPH_CMAP_C_OFF + (S_goodpos - S_digbeam) as i32 + 1
}

/// The map symbol (`S_*`) glyph `glyph` shows, or `MAXPCHARS` if it is
/// not a map symbol.
/// C: glyphs.c:glyph_to_cmap()
pub fn glyph_map_symbol(glyph: i32) -> u32 {
    let walls = [
        GLYPH_CMAP_MAIN_OFF,
        GLYPH_CMAP_MINES_OFF,
        GLYPH_CMAP_GEH_OFF,
        GLYPH_CMAP_KNOX_OFF,
        GLYPH_CMAP_SOKO_OFF,
    ];
    let wall_count = (S_trwall - S_vwall + 1) as i32;
    if glyph == GLYPH_CMAP_STONE_OFF {
        S_stone
    } else if let Some(&off) = walls
        .iter()
        .find(|&&off| (off..off + wall_count).contains(&glyph))
    {
        (glyph - off) as u32 + S_vwall
    } else if (GLYPH_CMAP_A_OFF..GLYPH_ALTAR_OFF).contains(&glyph) {
        (glyph - GLYPH_CMAP_A_OFF) as u32 + S_ndoor
    } else if (GLYPH_ALTAR_OFF..GLYPH_CMAP_B_OFF).contains(&glyph) {
        S_altar
    } else if (GLYPH_CMAP_B_OFF..GLYPH_ZAP_OFF).contains(&glyph) {
        (glyph - GLYPH_CMAP_B_OFF) as u32 + S_grave
    } else if (GLYPH_CMAP_C_OFF..GLYPH_CMAP_C_OFF + (S_goodpos - S_digbeam) as i32 + 1)
        .contains(&glyph)
    {
        (glyph - GLYPH_CMAP_C_OFF) as u32 + S_digbeam
    } else if (GLYPH_ZAP_OFF..GLYPH_CMAP_C_OFF).contains(&glyph) {
        ((glyph - GLYPH_ZAP_OFF) % 4) as u32 + S_vbeam
    } else if (GLYPH_SWALLOW_OFF..GLYPH_EXPLODE_OFF).contains(&glyph) {
        ((glyph - GLYPH_SWALLOW_OFF) & 0x7) as u32 + S_sw_tl
    } else if (GLYPH_EXPLODE_OFF..GLYPH_WARNING_OFF).contains(&glyph) {
        ((glyph - GLYPH_EXPLODE_OFF) % (S_expl_br - S_expl_tl + 1) as i32) as u32 + S_expl_tl
    } else {
        MAXPCHARS
    }
}

/// C macro: display.h:objnum_to_glyph()
pub(crate) fn object_glyph(object_type: i16) -> i32 {
    i32::from(object_type) + GLYPH_OBJ_OFF
}

/// C macro: display.h:detected_monnum_to_glyph()
fn detected_monster_glyph(species: i16, female: bool) -> i32 {
    i32::from(species)
        + if female {
            GLYPH_DETECT_FEM_OFF
        } else {
            GLYPH_DETECT_MALE_OFF
        }
}

/// C macro: display.h:warning_to_glyph()
fn warning_to_glyph(level: i32) -> i32 {
    level + GLYPH_WARNING_OFF
}

/// The glyph of a beam of type `beam_type` going
/// in direction (`dx`, `dy`).
/// C: display.c:zapdir_to_glyph()
pub fn zap_direction_glyph(dx: i32, dy: i32, beam_type: i32) -> i32 {
    const NUM_ZAP: i32 = 8;
    assert!(beam_type < NUM_ZAP, "zapdir_to_glyph:  illegal beam type");
    let dx = if dx == dy {
        2
    } else if dx != 0 && dy != 0 {
        3
    } else if dx != 0 {
        1
    } else {
        0
    };
    ((beam_type << 2) | dx) + GLYPH_ZAP_OFF
}

/// The color the Rogue level's IBM graphics give map symbol `map_symbol`
/// (`no_color` is that symbol set's setting).
/// C: display.c:cmap_to_roguecolor()
pub fn map_symbol_rogue_color(map_symbol: u32, no_color: bool) -> u8 {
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

impl Game {
    // display.h's glyph macros, with the display RNG for hallucination.

    /// C macro: display.h:random_monster()
    fn random_monster(&mut self) -> i16 {
        self.rng.below_on_display_rng(i32::from(NUMMONS)) as i16
    }

    /// C macro: display.h:random_object()
    fn random_object(&mut self) -> i16 {
        (self
            .rng
            .below_on_display_rng(NUM_OBJECTS as i32 - i32::from(FIRST_OBJECT))
            + i32::from(FIRST_OBJECT)) as i16
    }

    /// A random monster type while hallucinating.
    /// C macro: display.h:what_mon()
    fn what_monster(&mut self, monster: i16) -> i16 {
        if self.hallucination() {
            self.random_monster()
        } else {
            monster
        }
    }

    /// C macro: display.h:random_obj_to_glyph()
    fn random_object_glyph(&mut self) -> i32 {
        let random_type = self.random_object();
        if random_type == CORPSE {
            i32::from(self.random_monster()) + GLYPH_BODY_OFF
        } else {
            i32::from(random_type) + GLYPH_OBJ_OFF
        }
    }

    /// Flashes monster `monster`, sensed but not seen, where it is.
    /// C: mon.c:flash_mon()
    pub fn flash_monster(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        let (x, y) = (m.x, m.y);
        let mut count = if self.vision.could_see(x, y) { 8 } else { 4 };
        if !self.flags.sparkle {
            count /= 2;
        }
        let saved = self.vision.vision_array(x, y);
        self.vision.set_vision_array(
            x,
            y,
            saved | crate::display::vision::IN_SIGHT | crate::display::vision::COULD_SEE,
        );
        let glyph = self.monster_glyph_at(monster, GLYPH_MON_MALE_OFF, GLYPH_MON_FEM_OFF);
        self.flash_glyph_at(x, y, glyph, count);
        self.vision.set_vision_array(x, y, saved);
        self.update_location(x, y);
    }

    /// Offset `male_off`/`female_off`.
    /// C macro: display.h:mon_to_glyph()
    /// C macro: display.h:pet_to_glyph()
    /// C macro: display.h:detected_mon_to_glyph()
    fn monster_glyph_at(&mut self, monster: MonsterId, male_off: i32, female_off: i32) -> i32 {
        let m = self.monsters.get(monster);
        let (species, female) = (
            self.monster_types[m.species as usize].species_index_of(),
            m.female,
        );
        i32::from(self.what_monster(species)) + if female { female_off } else { male_off }
    }

    /// The glyph for monster `monster`, as if plainly seen.
    /// C macro: display.h:mon_to_glyph()
    pub(crate) fn true_monster_glyph(&mut self, monster: MonsterId) -> i32 {
        self.monster_glyph_at(monster, GLYPH_MON_MALE_OFF, GLYPH_MON_FEM_OFF)
    }

    /// The glyph for monster `monster` that detection shows.
    /// C macro: display.h:detected_mon_to_glyph()
    pub(crate) fn detected_monster_glyph(&mut self, monster: MonsterId) -> i32 {
        self.monster_glyph_at(monster, GLYPH_DETECT_MALE_OFF, GLYPH_DETECT_FEM_OFF)
    }

    /// The glyph for tame monster `monster`.
    /// C macro: display.h:pet_to_glyph()
    pub(crate) fn pet_monster_glyph(&mut self, monster: MonsterId) -> i32 {
        self.monster_glyph_at(monster, GLYPH_PET_MALE_OFF, GLYPH_PET_FEM_OFF)
    }

    /// Shows the tail of long worm `worm`, whether or not the hero sees it.
    /// C: worm.c:detect_wsegs()
    pub(crate) fn show_worm_tail(&mut self, worm: MonsterId) {
        let species = self.what_monster(PM_LONG_WORM_TAIL);
        let m = self.monsters.get(worm);
        let glyph = if m.tameness != 0 {
            pet_glyph(species, m.female)
        } else {
            monster_glyph(species, m.female)
        };
        let mut segments = self.level.worms.segments[m.worm_number as usize]
            .clone()
            .unwrap_or_default();
        segments.pop(); // The head.
        for at in segments {
            self.show_glyph(at.x, at.y, glyph);
        }
    }

    /// The glyph for monster `monster`'s type, whatever its gender.
    pub(crate) fn monster_glyph_as_male(&mut self, monster: MonsterId) -> i32 {
        self.monster_glyph_at(monster, GLYPH_MON_MALE_OFF, GLYPH_MON_MALE_OFF)
    }

    /// The glyph object `object` shows as; hallucination shows a random
    /// object, or for a statue a random monster.
    /// C macro: display.h:obj_to_glyph()
    pub(crate) fn object_to_glyph(&mut self, object: ObjectId) -> i32 {
        let on_pile = self.object_is_pile_top(object);
        let o = self.objects.get(object);
        let (object_type, class, corpse_species, special, description_known) = (
            o.kind,
            o.class,
            o.corpse_species,
            o.special,
            o.description_known,
        );
        if object_type == STATUE {
            if self.hallucination() {
                // C leaves the order of these two draws to the compiler,
                // as one expression; the oracle's compilers take them left
                // to right.
                let species = i32::from(self.random_monster());
                let male = self.rng.below_on_display_rng(2) == 0;
                return species
                    + if male {
                        GLYPH_MON_MALE_OFF
                    } else {
                        GLYPH_MON_FEM_OFF
                    };
            }
            const CORPSTAT_GENDER: i8 = 0x03;
            const CORPSTAT_FEMALE: i8 = 0x01;
            let female = special & CORPSTAT_GENDER == CORPSTAT_FEMALE;
            let base = match (female, on_pile) {
                (true, true) => GLYPH_STATUE_FEM_PILETOP_OFF,
                (true, false) => GLYPH_STATUE_FEM_OFF,
                (false, true) => GLYPH_STATUE_MALE_PILETOP_OFF,
                (false, false) => GLYPH_STATUE_MALE_OFF,
            };
            return corpse_species + base;
        }
        if self.hallucination() {
            return self.random_object_glyph();
        }
        if object_type == CORPSE {
            return corpse_species
                + if on_pile {
                    GLYPH_BODY_PILETOP_OFF
                } else {
                    GLYPH_BODY_OFF
                };
        }
        let generic = !description_known
            && (class == POTION_CLASS
                || (FIRST_REAL_GEM..=LAST_GLASS_GEM).contains(&object_type)
                || (FIRST_SPELL..=LAST_SPELL).contains(&object_type));
        let base = if on_pile {
            GLYPH_OBJ_PILETOP_OFF
        } else {
            GLYPH_OBJ_OFF
        };
        if generic {
            i32::from(class) + base
        } else {
            i32::from(object_type) + base
        }
    }

    /// The top object at (`x`, `y`).
    /// C macro: display.h:vobj_at()
    pub fn visible_object_at(&self, x: i16, y: i16) -> Option<ObjectId> {
        self.level.objects_at[x as usize * ROWNO + y as usize]
    }

    /// Water (unless the hero is in it) and lava hide what is under them.
    /// C macro: display.h:covers_objects()
    /// C macro: display.h:covers_traps()
    pub(crate) fn covers_objects(&self, x: i16, y: i16) -> bool {
        let terrain = self.level.cell(Coord { x, y }).expect("on the map").terrain;
        (self.is_pool(x, y) && !self.underwater())
            || terrain == Terrain::LavaPool
            || terrain == Terrain::LavaWall
    }

    /// C macro: engrave.h:spot_shows_engravings()
    fn spot_shows_engravings(&self, x: i16, y: i16) -> bool {
        matches!(
            self.level.cell(Coord { x, y }).expect("on the map").terrain,
            Terrain::Corridor | Terrain::Ice | Terrain::Room
        )
    }

    /// No map output while a level is made or a game is saved or restored.
    /// C: display.c:suppress_map_output()
    pub fn suppress_map_output(&self) -> bool {
        self.making_level
            || self.program_state.saving
            || self.program_state.restoring != crate::game::Restoring::No
    }

    /// Remembers terrain the hero cannot see as magic mapping shows it:
    /// unlit floor and corridors stay dark.
    /// C: display.c:magic_map_background()
    pub fn magic_map_background(&mut self, x: i16, y: i16, show: bool) {
        let mut glyph = self.back_to_glyph(x, y);
        let position = Coord { x, y };
        let terrain = self.level.cell(position).expect("on the map").terrain;
        if !self.vision.can_see_location(x, y) && !self.level.was_lit_at(position) {
            if terrain == Terrain::Room && glyph == self.map_symbol_glyph(S_room) {
                glyph = if self.flags.dark_room && self.instance_flags.wc_color {
                    self.map_symbol_glyph(self.dark_room_symbol())
                } else {
                    GLYPH_NOTHING_OFF
                };
            } else if terrain == Terrain::Corridor && glyph == self.map_symbol_glyph(S_litcorr) {
                glyph = self.map_symbol_glyph(S_corr);
            }
        }
        let index = crate::dungeon::level::cell_index(x, y);
        let remembered = self.level.memory[index].glyph;
        if self.level.hero_memory
            && (remembered == GLYPH_UNEXPLORED || glyph_is_map_symbol(remembered))
        {
            self.level.memory[index].glyph = glyph;
        }
        if show {
            self.show_glyph(x, y, glyph);
        }
        self.update_last_seen_terrain(x, y);
    }

    /// Dark floor on the Rogue level is blank.
    /// C macro: sym.h:DARKROOMSYM
    fn dark_room_symbol(&self) -> u32 {
        if self.topology.is_named(self.hero.level, "rogue") {
            S_stone
        } else {
            S_darkroom
        }
    }

    /// Remembers and maybe shows the terrain at (`x`, `y`).
    /// C: display.c:map_background()
    pub fn map_background(&mut self, x: i16, y: i16, show: bool) {
        let glyph = self.back_to_glyph(x, y);
        self.remember_glyph(x, y, glyph);
        if show {
            self.show_glyph(x, y, glyph);
        }
    }

    /// Remembers and maybe shows trap `trap`.
    /// C: display.c:map_trap()
    pub fn map_trap(&mut self, trap: usize, show: bool) {
        let t = &self.level.traps[trap];
        let (x, y) = (t.position.x, t.position.y);
        let glyph = self.map_symbol_glyph(S_arrow_trap + u32::from(t.kind) - 1);
        self.remember_glyph(x, y, glyph);
        if show {
            self.show_glyph(x, y, glyph);
        }
    }

    /// The glyph for engraving `engraving`.
    /// C macro: engrave.h:engraving_to_defsym()
    pub(crate) fn engraving_glyph(&self, engraving: usize) -> i32 {
        let shown_engraving = &self.level.engravings[engraving];
        let terrain = self.terrain_at(shown_engraving.x, shown_engraving.y);
        self.map_symbol_glyph(if terrain == Terrain::Corridor {
            S_engrcorr
        } else {
            S_engroom
        })
    }

    /// Remembers and maybe shows engraving `engraving`.
    /// C: display.c:map_engraving()
    pub fn map_engraving(&mut self, engraving: usize, show: bool) {
        let glyph = self.engraving_glyph(engraving);
        let shown_engraving = &self.level.engravings[engraving];
        let (x, y) = (shown_engraving.x, shown_engraving.y);
        self.remember_glyph(x, y, glyph);
        if show {
            self.show_glyph(x, y, glyph);
        }
    }

    /// Remembers and maybe shows object `object`, which the hero looks at
    /// closely if it is near and still unidentified by appearance. A
    /// hallucinating hero remembers a statue as a random object.
    /// C: display.c:map_object()
    pub fn map_object(&mut self, object: ObjectId, show: bool) {
        let (x, y, object_type) = {
            let o = self.objects.get(object);
            (o.x, o.y, o.kind)
        };
        let mut glyph = self.object_to_glyph(object);
        if glyph_is_generic_object(glyph)
            && self.vision.can_see_location(x, y)
            && !self.hallucination()
        {
            let r = if self.hero.xray_range > 2 {
                self.hero.xray_range
            } else {
                2
            };
            let near_distance = (r * r) * 2 - r;
            if self.distance_to_hero(x, y) <= near_distance {
                self.observe_object(object);
                glyph = self.object_to_glyph(object);
            }
        }
        if self.level.hero_memory {
            let remembered = if self.hallucination() && object_type == STATUE {
                self.random_object_glyph()
            } else {
                glyph
            };
            self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph = remembered;
        }
        if show {
            self.show_glyph(x, y, glyph);
        }
    }

    /// Remembers an unseen monster at (`x`, `y`) (not the hero's spot).
    /// C: display.c:map_invisible()
    pub fn map_invisible(&mut self, x: i16, y: i16) {
        if !self.hero_at(x, y) {
            self.remember_glyph(x, y, GLYPH_INVISIBLE);
            self.show_glyph(x, y, GLYPH_INVISIBLE);
        }
    }

    /// Forgets a remembered unseen monster at (`x`, `y`), if any.
    /// C: display.c:unmap_invisible()
    pub fn unmap_invisible(&mut self, x: i16, y: i16) -> bool {
        if crate::dungeon::teleport::is_on_map(x, y)
            && glyph_is_invisible(self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph)
        {
            self.unmap_object(x, y);
            self.update_location(x, y);
            return true;
        }
        false
    }

    /// Forgets what the hero remembered at (`x`, `y`) above the terrain,
    /// keeping a known trap or engraving.
    /// C: display.c:unmap_object()
    pub fn unmap_object(&mut self, x: i16, y: i16) {
        if !self.level.hero_memory {
            return;
        }
        let position = Coord { x, y };
        let index = crate::dungeon::level::cell_index(x, y);
        if let Some(t) = self.trap_at(position)
            && self.level.traps[t].seen
            && !self.covers_objects(x, y)
        {
            self.map_trap(t, false);
        } else if self.level.seen_angles_at(position) != 0 {
            if self.spot_shows_engravings(x, y)
                && let Some(e) = self.engraving_at(x, y)
                && !self.covers_objects(x, y)
            {
                if self.vision.can_see_location(x, y) {
                    self.level.engravings[e].revealed = true;
                }
                self.map_engraving(e, false);
            } else {
                self.map_background(x, y, false);
            }
            let terrain = self.level.cell(position).expect("on the map").terrain;
            if !self.level.was_lit_at(position)
                && self.level.memory[index].glyph == self.map_symbol_glyph(S_room)
                && terrain == Terrain::Room
            {
                self.level.memory[index].glyph = self.map_symbol_glyph(S_stone);
            }
        } else {
            self.level.memory[index].glyph = self.map_symbol_glyph(S_stone);
        }
    }

    /// Remembers (and with `show`, shows) the top thing at (`x`, `y`): an
    /// object, a seen trap, a revealed engraving, else the terrain.
    /// C: display.c:map_location()
    /// C: region.c:show_region()
    pub fn map_location(&mut self, x: i16, y: i16, show: bool) {
        let position = Coord { x, y };
        if let Some(object) = self.visible_object_at(x, y)
            && !self.covers_objects(x, y)
        {
            self.map_object(object, show);
        } else if let Some(t) = self.trap_at(position)
            && self.level.traps[t].seen
            && !self.covers_objects(x, y)
        {
            self.map_trap(t, show);
        } else if self.spot_shows_engravings(x, y)
            && let Some(e) = self.engraving_at(x, y)
            && self.level.engravings[e].revealed
            && !self.covers_objects(x, y)
        {
            self.map_engraving(e, show);
        } else {
            self.map_background(x, y, show);
        }
        self.update_last_seen_terrain(x, y);
        if show
            && !self.blind()
            && let Some(r) = self.visible_region_at(x, y)
        {
            let glyph = self.level.regions[r].glyph;
            self.show_glyph(x, y, glyph);
        }
    }

    /// The monster type that the map shows at (`x`, `y`), if any.
    pub(crate) fn species_shown_at(&self, x: i16, y: i16) -> Option<i16> {
        glyph_species(self.glyph_at(x, y))
    }

    /// Shows monster `monster` where it is, seen or not.
    /// C macro: display.h:mon_to_glyph()
    pub(crate) fn show_monster_as_is(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        let (x, y) = (m.x, m.y);
        let glyph = self.monster_glyph_at(monster, GLYPH_MON_MALE_OFF, GLYPH_MON_FEM_OFF);
        self.show_glyph(x, y, glyph);
    }

    /// Shows `monster_glyph` on the monster layer, forgetting a remembered
    /// unseen monster there.
    /// C: display.c:show_mon_or_warn()
    fn show_monster_or_warning(&mut self, x: i16, y: i16, monster_glyph: i32) {
        if glyph_is_invisible(self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph) {
            self.unmap_object(x, y);
            if self.vision.can_see_location(x, y)
                && let Some(o) = self.visible_object_at(x, y)
            {
                self.map_object(o, false);
            }
        }
        self.show_glyph(x, y, monster_glyph);
    }

    /// Shows monster `monster` at (`x`, `y`) (a long worm's tail when
    /// `worm_tail`), seen (`PHYSICALLY_SEEN`) or detected (`DETECTED`), or
    /// what a mimic poses as.
    /// C: display.c:display_monster()
    fn display_monster(
        &mut self,
        x: i16,
        y: i16,
        monster: MonsterId,
        sight_flags: i32,
        worm_tail: bool,
    ) {
        let m = self.monsters.get(monster).clone();
        let is_mimicking = m.appearance_kind() != APPEARANCE_NOTHING;
        let p = self.hero.properties[PROT_FROM_SHAPE_CHANGERS];
        let sensed =
            is_mimicking && (p.intrinsic != 0 || p.extrinsic != 0 || self.senses_monster(monster));
        if is_mimicking && sight_flags == PHYSICALLY_SEEN {
            match m.appearance_kind() {
                APPEARANCE_FURNITURE => {
                    let symbol = m.appearance;
                    let glyph = self.map_symbol_glyph(symbol);
                    let index = crate::dungeon::level::cell_index(x, y);
                    self.level.memory[index].glyph = glyph;
                    if !sensed {
                        self.show_glyph(x, y, glyph);
                        self.level.memory[index].last_seen_terrain = map_symbol_terrain(symbol);
                    }
                }
                APPEARANCE_OBJECT => {
                    // Make a fake object to send to map_object(); it has no
                    // class, and no object has id 0.
                    let species = m
                        .extensions
                        .as_ref()
                        .map_or(i32::from(NON_PM), |e| e.corpse_species);
                    let fake = self.objects.insert(crate::object::Object {
                        x,
                        y,
                        kind: m.appearance as i16,
                        corpse_species: if species == i32::from(NON_PM) {
                            i32::from(PM_TENGU)
                        } else {
                            species // Might be mimicking a corpse or statue.
                        },
                        ..Default::default()
                    });
                    self.map_object(fake, !sensed);
                    self.objects.remove(fake);
                }
                APPEARANCE_MONSTER => {
                    let species = self.what_monster(m.appearance as i16);
                    self.show_glyph(x, y, monster_glyph(species, m.female));
                }
                _ => {
                    // Should not happen; shown as the monster.
                    let glyph =
                        self.monster_glyph_at(monster, GLYPH_MON_MALE_OFF, GLYPH_MON_FEM_OFF);
                    self.show_glyph(x, y, glyph);
                }
            }
        }
        if !is_mimicking || sensed {
            let count = if m.tameness != 0 && !self.hallucination() {
                if worm_tail {
                    pet_glyph(PM_LONG_WORM_TAIL, m.female)
                } else {
                    self.monster_glyph_at(monster, GLYPH_PET_MALE_OFF, GLYPH_PET_FEM_OFF)
                }
            } else if sight_flags == DETECTED {
                if worm_tail {
                    let t = self.what_monster(PM_LONG_WORM_TAIL);
                    detected_monster_glyph(t, m.female)
                } else {
                    self.monster_glyph_at(monster, GLYPH_DETECT_MALE_OFF, GLYPH_DETECT_FEM_OFF)
                }
            } else if worm_tail {
                let t = self.what_monster(PM_LONG_WORM_TAIL);
                monster_glyph(t, m.female)
            } else {
                self.monster_glyph_at(monster, GLYPH_MON_MALE_OFF, GLYPH_MON_FEM_OFF)
            };
            self.show_monster_or_warning(x, y, count);
            self.monsters.get_mut(monster).ever_seen = true;
        }
    }

    /// Shows the warning symbol for monster `monster` (not for a worm's tail).
    /// C: display.c:display_warning()
    fn display_warning(&mut self, monster: MonsterId) {
        let (x, y) = {
            let m = self.monsters.get(monster);
            (m.x, m.y)
        };
        let glyph = if self.monster_warning(monster) {
            let warning_level = if self.hallucination() {
                self.rng
                    .below_on_display_rng(crate::display::symbols::WARNCOUNT as i32 - 1)
                    + 1
            } else {
                self.warning_of(monster)
            };
            warning_to_glyph(warning_level)
        } else if self.match_warn_of_monster(monster) {
            self.monster_glyph_at(monster, GLYPH_MON_MALE_OFF, GLYPH_MON_FEM_OFF)
        } else {
            panic!("display_warning did not match warning type?");
        };
        self.show_monster_or_warning(x, y, glyph);
    }

    /// How strongly the hero is warned of monster `monster`.
    /// C: display.c:warning_of()
    pub fn warning_of(&self, monster: MonsterId) -> i32 {
        if self.monster_warning(monster) {
            let tmp = i32::from(self.monsters.get(monster).level) / 4;
            tmp.min(crate::display::symbols::WARNCOUNT as i32 - 1)
        } else {
            0
        }
    }

    /// Whether monster `monster` (or a remembered unseen one) shows through a
    /// gas cloud at (`monster_x`, `monster_y`).
    /// C: display.c:mon_overrides_region()
    fn monster_overrides_region(
        &self,
        monster: Option<MonsterId>,
        monster_x: i16,
        monster_y: i16,
    ) -> bool {
        if self.hero.swallowed && (monster.is_none() || monster != self.hero.stuck_to) {
            return false;
        }
        if let Some(m) = monster {
            let monster_info = self.monsters.get(m);
            if monster_x == monster_info.x
                && monster_y == monster_info.y
                && (self.senses_monster(m) || self.monster_warning(m))
            {
                return true;
            }
            let r = self.hero.xray_range.max(1);
            if !self.blind()
                && self.monster_visible(m)
                && monster_info.appearance_kind() != APPEARANCE_FURNITURE
                && monster_info.appearance_kind() != APPEARANCE_OBJECT
                && self.distance_to_hero(monster_x, monster_y) <= r * (r + 1)
            {
                return true;
            }
        }
        glyph_is_invisible(
            self.level.memory[crate::dungeon::level::cell_index(monster_x, monster_y)].glyph,
        )
    }

    /// Redraws (`x`, `y`) by touch if the hero is blind, else by sight.
    /// C: display.c:feel_newsym()
    pub fn feel_or_update_location(&mut self, x: i16, y: i16) {
        if self.blind() {
            self.feel_location(x, y);
        } else {
            self.update_location(x, y);
        }
    }

    /// Updates the hero's memory of (`x`, `y`) by touch, for a blind hero
    /// next to it.
    /// C: display.c:feel_location()
    /// C: display.c:set_seenv()
    /// C: engrave.c:engr_can_be_felt()
    pub fn feel_location(&mut self, x: i16, y: i16) {
        if self.suppress_map_output() || !crate::dungeon::teleport::is_on_map(x, y) {
            return;
        }
        let position = Coord { x, y };
        let index = crate::dungeon::level::cell_index(x, y);
        if glyph_is_invisible(self.level.memory[index].glyph)
            && self.monster_at_position(x, y).is_some()
        {
            return;
        }
        if self.underwater()
            && !self.topology.is_named(self.hero.level, "water")
            && !(self.is_pool(x, y) || self.is_lava(x, y))
            && !self.is_ice(x, y)
        {
            return;
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let angles = crate::display::vision::SEENV_MATRIX[((hero_y - y).signum() + 1) as usize]
            [((x - hero_x).signum() + 1) as usize];
        let seen_angles = self.level.seen_angles_at(position);
        self.level.set_seen_angles(position, seen_angles | angles);

        let cell = *self.level.cell(position).expect("on the map");
        if !self.can_reach_floor(false) {
            // Levitating: walls, closed doors and boulders can be felt,
            // and whether the hero is in a room, doorway or corridor.
            const D_CLOSED: u8 = 0x04;
            const D_LOCKED: u8 = 0x08;
            if cell.terrain.is_obstructed()
                || (cell.terrain == Terrain::Door && cell.door_flags & (D_LOCKED | D_CLOSED) != 0)
            {
                self.map_background(x, y, true);
            } else if let Some(boulder) = self.object_kind_id_at(BOULDER, x, y) {
                self.map_object(boulder, true);
            } else if cell.terrain == Terrain::Door {
                self.map_background(x, y, true);
            } else if cell.terrain.is_room() || cell.terrain.is_pool_type() {
                let glyph = self.level.memory[index].glyph;
                let mut do_room_glyph = false;
                if glyph == object_glyph(BOULDER) || glyph_is_invisible(glyph) {
                    if cell.terrain != Terrain::Room && self.level.seen_angles_at(position) != 0 {
                        self.map_background(x, y, true);
                    } else {
                        do_room_glyph = true;
                    }
                } else if glyph >= self.map_symbol_glyph(S_stone)
                    && glyph < self.map_symbol_glyph(S_darkroom)
                {
                    do_room_glyph = true;
                }
                if do_room_glyph {
                    let g = if self.flags.dark_room
                        && self.instance_flags.wc_color
                        && !self.topology.is_named(self.hero.level, "rogue")
                    {
                        self.map_symbol_glyph(S_darkroom)
                    } else if self.level.was_lit_at(position) {
                        self.map_symbol_glyph(S_room)
                    } else {
                        self.map_symbol_glyph(S_stone)
                    };
                    self.level.memory[index].glyph = g;
                    self.show_glyph(x, y, g);
                }
            } else {
                // Hallways: felt, never as lit unless remembered so.
                self.map_background(x, y, true);
                let glyph = self.level.memory[index].glyph;
                if cell.terrain == Terrain::Corridor
                    && glyph == self.map_symbol_glyph(S_litcorr)
                    && !self.level.was_lit_at(position)
                {
                    let g = self.map_symbol_glyph(S_corr);
                    self.level.memory[index].glyph = g;
                    self.show_glyph(x, y, g);
                } else if cell.terrain == Terrain::Room
                    && self.flags.dark_room
                    && self.instance_flags.wc_color
                    && glyph == self.map_symbol_glyph(S_room)
                {
                    let g = self.map_symbol_glyph(S_darkroom);
                    self.level.memory[index].glyph = g;
                    self.show_glyph(x, y, g);
                }
            }
        } else {
            if let Some(e) = self.engraving_at(x, y) {
                use crate::action::engrave::{BURN, ENGRAVE, HEADSTONE};
                let kind = self.level.engravings[e].kind;
                if kind == ENGRAVE || kind == HEADSTONE || kind == BURN {
                    self.level.engravings[e].revealed = true;
                }
            }
            self.map_location(x, y, true);
            if self.worn.ball.is_some() {
                // A ball or chain is only felt if it is first on the object
                // location list. Otherwise, we need to clear the felt bit --
                // something has been dropped on the ball/chain. If the bit is
                // not cleared, then when the ball/chain is moved it will drop
                // the wrong glyph.
                let top = self.level.objects_at[index];
                use crate::hero::ball_and_chain::{BC_BALL, BC_CHAIN};
                for (object, bit) in [(self.worn.chain, BC_CHAIN), (self.worn.ball, BC_BALL)] {
                    if object.is_some() && object == top {
                        self.hero.ball_and_chain_felt |= bit;
                    } else {
                        self.hero.ball_and_chain_felt &= !bit;
                    }
                }
            }
            let glyph = self.level.memory[index].glyph;
            let was_lit = self.level.was_lit_at(position);
            if cell.terrain == Terrain::Room
                && glyph == self.map_symbol_glyph(S_room)
                && (!was_lit || (self.flags.dark_room && self.instance_flags.wc_color))
            {
                let symbol = if self.flags.dark_room {
                    S_darkroom
                } else {
                    S_stone
                };
                let g = self.map_symbol_glyph(symbol);
                self.level.memory[index].glyph = g;
                self.show_glyph(x, y, g);
            } else if cell.terrain == Terrain::Corridor
                && glyph == self.map_symbol_glyph(S_litcorr)
                && !was_lit
            {
                let g = self.map_symbol_glyph(S_corr);
                self.level.memory[index].glyph = g;
                self.show_glyph(x, y, g);
            }
        }
        if !self.hero_at(x, y)
            && let Some(m) = self.monster_at_position(x, y)
            && self.senses_monster(m)
        {
            let sight = if self.telepathy_senses_monster(m) || self.match_warn_of_monster(m) {
                PHYSICALLY_SEEN
            } else {
                DETECTED
            };
            let tail = self.is_worm_tail(m, x, y);
            self.display_monster(x, y, m, sight, tail);
        }
    }

    /// Monster `monster` shows at (`x`, `y`) by a tail segment, not its
    /// head.
    /// C macro: display.c:is_worm_tail()
    fn is_worm_tail(&self, monster: MonsterId, x: i16, y: i16) -> bool {
        let m = self.monsters.get(monster);
        x != m.x || y != m.y
    }

    /// The first object of type `object_type` at (`x`, `y`).
    pub(crate) fn object_kind_id_at(&self, object_type: i16, x: i16, y: i16) -> Option<ObjectId> {
        let mut o = self.visible_object_at(x, y);
        while let Some(id) = o {
            let object = self.objects.get(id);
            if object.kind == object_type {
                return Some(id);
            }
            o = object.next_here;
        }
        None
    }

    /// Redraws map position (`x`, `y`) from what the hero sees, senses or
    /// remembers there.
    /// C: display.c:newsym()
    /// C: region.c:show_region()
    pub fn update_location(&mut self, x: i16, y: i16) {
        if self.suppress_map_output() {
            return;
        }
        if !crate::dungeon::teleport::is_on_map(x, y) {
            let problem = format!("newsym: attempting screen update for <{x},{y}>");
            // Misuse of column 0 is less severe.
            assert!(x == 0 && (0..ROWNO as i16).contains(&y), "{problem}");
            self.impossible(&problem);
            return;
        }
        if self.hero.swallowed {
            if self.hero_at(x, y) {
                self.display_self();
            }
            return;
        }
        if self.underwater()
            && !self.topology.is_named(self.hero.level, "water")
            && (!(self.is_pool(x, y) || self.is_lava(x, y) || self.is_ice(x, y))
                || self.distance_to_hero(x, y) > 2)
        {
            return;
        }
        let position = Coord { x, y };
        let index = crate::dungeon::level::cell_index(x, y);
        if self.vision.can_see_location(x, y) {
            let region = self.visible_region_at(x, y);
            let lit = self.level.cell(position).expect("on the map").lit;
            self.level.set_was_lit(position, lit);
            let monster = self.monster_at_position(x, y);
            let worm_tail = monster.is_some_and(|m| self.is_worm_tail(m, x, y));
            if let Some(e) = self.engraving_at(x, y) {
                self.level.engravings[e].revealed = true;
            }
            if let Some(r) = region {
                let terrain = self.level.cell(position).expect("on the map").terrain;
                let visible = self.level.regions[r].visible;
                if (terrain >= Terrain::Door
                    || (visible && (self.is_pool(x, y) || self.is_lava(x, y))))
                    && !self.monster_overrides_region(monster, x, y)
                {
                    let glyph = self.level.regions[r].glyph;
                    self.show_glyph(x, y, glyph);
                    return;
                }
            }
            if self.hero_at(x, y) {
                let see_self = self.can_spot_self();
                self.map_location(x, y, !see_self);
                if see_self {
                    self.display_self();
                }
            } else {
                let see_it = monster.is_some_and(|m| {
                    self.monster_visible(m)
                        || (!worm_tail
                            && (self.telepathy_senses_monster(m) || self.match_warn_of_monster(m)))
                });
                if let Some(m) = monster
                    && (see_it || (!worm_tail && self.detect_monsters()))
                {
                    if self.monsters.get(m).trapped
                        && let Some(t) = self.trap_at(position)
                    {
                        let trap_type = self.level.traps[t].kind;
                        if trap_type == BEAR_TRAP as u8
                            || trap_type == PIT as u8
                            || trap_type == SPIKED_PIT as u8
                            || trap_type == WEB as u8
                        {
                            self.level.traps[t].seen = true;
                        }
                    }
                    self.map_location(x, y, false);
                    let sight = if see_it { PHYSICALLY_SEEN } else { DETECTED };
                    self.display_monster(x, y, m, sight, worm_tail);
                } else if let Some(m) = monster
                    && self.monster_warning(m)
                    && !worm_tail
                {
                    self.display_warning(m);
                } else if glyph_is_invisible(self.level.memory[index].glyph) {
                    self.map_invisible(x, y);
                } else {
                    self.map_location(x, y, true);
                }
            }
        } else if self.hero_at(x, y) {
            let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
            self.feel_location(hero_x, hero_y);
            if self.can_spot_self() {
                self.display_self();
            }
        } else if let Some(m) = self.monster_at_position(x, y)
            && {
                let see_it = self.telepathy_senses_monster(m)
                    || self.match_warn_of_monster(m)
                    || (self.see_with_infrared(m) && self.monster_visible(m));
                see_it || (self.detect_monsters() && !self.is_worm_tail(m, x, y))
            }
        {
            let see_it = self.telepathy_senses_monster(m)
                || self.match_warn_of_monster(m)
                || (self.see_with_infrared(m) && self.monster_visible(m));
            let tail = self.is_worm_tail(m, x, y);
            self.display_monster(x, y, m, if see_it { 0 } else { DETECTED }, tail);
        } else if let Some(m) = self.monster_at_position(x, y)
            && self.monster_warning(m)
            && !self.is_worm_tail(m, x, y)
        {
            self.display_warning(m);
        } else {
            // The hero remembers lit floor and corridors that are out of
            // sight as dark if they were not lit when last seen.
            let glyph = self.level.memory[index].glyph;
            let terrain = self.level.cell(position).expect("on the map").terrain;
            let was_lit = self.level.was_lit_at(position);
            let darken = if self.topology.is_named(self.hero.level, "rogue") {
                if glyph == self.map_symbol_glyph(S_litcorr) && terrain == Terrain::Corridor {
                    Some(S_corr)
                } else if glyph == self.map_symbol_glyph(S_room)
                    && terrain == Terrain::Room
                    && !was_lit
                {
                    Some(S_stone)
                } else {
                    None
                }
            } else if !was_lit || (self.flags.dark_room && self.instance_flags.wc_color) {
                if glyph == self.map_symbol_glyph(S_litcorr) && terrain == Terrain::Corridor {
                    Some(S_corr)
                } else if glyph == self.map_symbol_glyph(S_room) && terrain == Terrain::Room {
                    Some(self.dark_room_symbol())
                } else {
                    None
                }
            } else {
                None
            };
            match darken {
                Some(symbol) => {
                    let g = self.map_symbol_glyph(symbol);
                    self.level.memory[index].glyph = g;
                    self.show_glyph(x, y, g);
                }
                None => self.show_glyph(x, y, glyph),
            }
        }
    }

    /// Flashes the magic shield at (`x`, `y`), if the hero sees it.
    /// C: display.c:shieldeff()
    pub fn shield_effect(&mut self, x: i16, y: i16) {
        const SHIELD_STATIC: [u32; 7] = [S_ss1, S_ss2, S_ss3, S_ss2, S_ss1, S_ss2, S_ss4];
        if !self.flags.sparkle {
            return;
        }
        if self.vision.can_see_location(x, y) {
            // C's array holds the sequence three times.
            for &s in SHIELD_STATIC.repeat(3).iter() {
                let g = self.map_symbol_glyph(s);
                self.show_glyph(x, y, g);
                self.flush_screen(true);
                self.window.delay_output();
            }
            self.update_location(x, y);
        }
    }

    /// The tether glyph at (`x`, `y`), pointing at the hero.
    /// C: display.c:tether_glyph()
    fn tether_glyph(&self, x: i16, y: i16) -> i32 {
        let target_dx = i32::from(self.hero.position.x - x);
        let target_dy = i32::from(self.hero.position.y - y);
        zap_direction_glyph(target_dx.signum(), target_dy.signum(), 2)
    }

    /// Temporarily shows glyphs: `x` is a `DISP_*` control (`y` then a
    /// glyph, or for `DISP_END` maybe `BACKTRACK`), or a position to show
    /// the current effect's glyph at. Like C, the glyph passes through
    /// the coordinate type.
    /// C: display.c:tmp_at()
    pub fn temporary_glyph_at(&mut self, x: i16, y: i16) {
        match x {
            DISP_BEAM | DISP_ALL | DISP_TETHER | DISP_FLASH | DISP_ALWAYS => {
                self.display_statics.temporary_glyphs.push(TemporaryGlyph {
                    saved: Vec::new(),
                    style: x,
                    glyph: i32::from(y),
                });
                self.flush_screen(false);
                return;
            }
            DISP_FREEMEM => {
                self.display_statics.temporary_glyphs.clear();
                return;
            }
            _ => {}
        }
        let Some(temporary) = self.display_statics.temporary_glyphs.last().cloned() else {
            panic!("tmp_at: tglyph not initialized");
        };
        match x {
            DISP_CHANGE => {
                self.display_statics
                    .temporary_glyphs
                    .last_mut()
                    .expect("an effect")
                    .glyph = i32::from(y);
            }
            DISP_END => {
                if temporary.style == DISP_BEAM || temporary.style == DISP_ALL {
                    for c in &temporary.saved {
                        self.update_location(c.x, c.y);
                    }
                } else if temporary.style == DISP_TETHER {
                    let mut saved = temporary.saved.clone();
                    if y == BACKTRACK && saved.len() > 1 {
                        for i in (1..saved.len()).rev() {
                            self.update_location(saved[i].x, saved[i].y);
                            self.show_glyph(saved[i - 1].x, saved[i - 1].y, temporary.glyph);
                            self.flush_screen(false);
                            self.window.delay_output();
                        }
                        saved.truncate(1);
                    }
                    for c in &saved {
                        self.update_location(c.x, c.y);
                    }
                } else if let Some(c) = temporary.saved.first() {
                    self.update_location(c.x, c.y);
                }
                self.display_statics.temporary_glyphs.pop();
            }
            _ => {
                if !crate::dungeon::teleport::is_on_map(x, y) {
                    return;
                }
                let style = temporary.style;
                if style == DISP_BEAM || style == DISP_ALL {
                    if style != DISP_ALL && !self.vision.can_see_location(x, y) {
                        return;
                    }
                    if temporary.saved.len() >= TMP_AT_MAX_GLYPHS {
                        return;
                    }
                    self.display_statics
                        .temporary_glyphs
                        .last_mut()
                        .expect("an effect")
                        .saved
                        .push(Coord { x, y });
                } else if style == DISP_TETHER {
                    if temporary.saved.len() >= TMP_AT_MAX_GLYPHS {
                        return;
                    }
                    if let Some(&p) = temporary.saved.last() {
                        let g = self.tether_glyph(p.x, p.y);
                        self.show_glyph(p.x, p.y, g);
                    }
                    self.display_statics
                        .temporary_glyphs
                        .last_mut()
                        .expect("an effect")
                        .saved
                        .push(Coord { x, y });
                } else {
                    if let Some(&p) = temporary.saved.first() {
                        self.update_location(p.x, p.y);
                        self.display_statics
                            .temporary_glyphs
                            .last_mut()
                            .expect("an effect")
                            .saved
                            .clear();
                    }
                    if !self.vision.can_see_location(x, y) && style != DISP_ALWAYS {
                        return;
                    }
                    let t = self
                        .display_statics
                        .temporary_glyphs
                        .last_mut()
                        .expect("an effect");
                    t.saved.clear();
                    t.saved.push(Coord { x, y });
                }
                let glyph = self
                    .display_statics
                    .temporary_glyphs
                    .last()
                    .expect("an effect")
                    .glyph;
                self.show_glyph(x, y, glyph);
                self.flush_screen(false);
            }
        }
    }

    /// Flashes glyph `temporary` at (`x`, `y`) `repeats` times, ending with what the
    /// hero remembers there.
    /// C: display.c:flash_glyph_at()
    pub fn flash_glyph_at(&mut self, x: i16, y: i16, temporary: i32, repeats: i32) {
        let glyph = [
            temporary,
            if self.level.hero_memory {
                self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph
            } else {
                self.back_to_glyph(x, y)
            },
        ];
        for i in 0..repeats * 2 {
            self.show_glyph(x, y, glyph[(i % 2) as usize]);
            self.flush_screen(true);
            self.window.delay_output();
        }
    }

    /// The glyph of part `symbol` (`S_sw_tl` ..) of monster `species`'s
    /// stomach.
    /// C: display.c:swallow_to_glyph()
    pub fn swallow_to_glyph(&mut self, species: i16, symbol: u32) -> i32 {
        let m_3 = i32::from(self.what_monster(species)) << 3;
        let symbol = if (S_sw_tl..=S_sw_br).contains(&symbol) {
            symbol
        } else {
            S_sw_br
        };
        (m_3 | (symbol - S_sw_tl) as i32) + GLYPH_SWALLOW_OFF
    }

    /// Shows the engulfed hero inside the engulfer; `first` redraws the
    /// whole screen.
    /// C: display.c:swallowed()
    pub fn swallowed(&mut self, first: bool) {
        if first {
            self.clear_screen();
            self.update_status_lines();
        } else {
            let last = self.display_statics.swallow_last;
            for y in last.y - 1..=last.y + 1 {
                for x in last.x - 1..=last.x + 1 {
                    if crate::dungeon::teleport::is_on_map(x, y) {
                        self.show_glyph(x, y, GLYPH_UNEXPLORED);
                    }
                }
            }
        }
        let stuck = self
            .hero
            .stuck_to
            .expect("a swallowed hero has an engulfer");
        let swallower =
            self.monster_types[self.monsters.get(stuck).species as usize].species_index_of();
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let left_ok = crate::dungeon::teleport::is_on_map(hero_x - 1, hero_y);
        let right_ok = crate::dungeon::teleport::is_on_map(hero_x + 1, hero_y);
        if crate::dungeon::teleport::is_on_map(hero_x, hero_y - 1) {
            if left_ok {
                let g = self.swallow_to_glyph(swallower, S_sw_tl);
                self.show_glyph(hero_x - 1, hero_y - 1, g);
            }
            let g = self.swallow_to_glyph(swallower, S_sw_tc);
            self.show_glyph(hero_x, hero_y - 1, g);
            if right_ok {
                let g = self.swallow_to_glyph(swallower, S_sw_tr);
                self.show_glyph(hero_x + 1, hero_y - 1, g);
            }
        }
        if left_ok {
            let g = self.swallow_to_glyph(swallower, S_sw_ml);
            self.show_glyph(hero_x - 1, hero_y, g);
        }
        self.display_self();
        if right_ok {
            let g = self.swallow_to_glyph(swallower, S_sw_mr);
            self.show_glyph(hero_x + 1, hero_y, g);
        }
        if crate::dungeon::teleport::is_on_map(hero_x, hero_y + 1) {
            if left_ok {
                let g = self.swallow_to_glyph(swallower, S_sw_bl);
                self.show_glyph(hero_x - 1, hero_y + 1, g);
            }
            let g = self.swallow_to_glyph(swallower, S_sw_bc);
            self.show_glyph(hero_x, hero_y + 1, g);
            if right_ok {
                let g = self.swallow_to_glyph(swallower, S_sw_br);
                self.show_glyph(hero_x + 1, hero_y + 1, g);
            }
        }
        self.display_statics.swallow_last = Coord {
            x: hero_x,
            y: hero_y,
        };
    }

    /// Shows only the water next to a hero who is under water: `mode` 1
    /// redraws the screen, 2 delays that to the next call.
    /// C: display.c:under_water()
    pub fn under_water(&mut self, mode: i32) {
        if self.topology.is_named(self.hero.level, "water") || self.hero.swallowed {
            return;
        }
        if mode == 1 || self.display_statics.water_delay {
            self.clear_screen();
            self.display_statics.water_delay = false;
        } else if mode == 2 {
            self.display_statics.water_delay = true;
            return;
        } else {
            let last = self.display_statics.water_last;
            for y in last.y - 1..=last.y + 1 {
                for x in last.x - 1..=last.x + 1 {
                    if crate::dungeon::teleport::is_on_map(x, y) {
                        self.show_glyph(x, y, GLYPH_UNEXPLORED);
                    }
                }
            }
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        for x in hero_x - 1..=hero_x + 1 {
            for y in hero_y - 1..=hero_y + 1 {
                if crate::dungeon::teleport::is_on_map(x, y)
                    && (self.is_pool(x, y) || self.is_lava(x, y) || self.is_ice(x, y))
                {
                    if self.blind() && !self.hero_at(x, y) {
                        self.show_glyph(x, y, GLYPH_UNEXPLORED);
                    } else {
                        self.update_location(x, y);
                    }
                }
            }
        }
        self.display_statics.water_last = Coord {
            x: hero_x,
            y: hero_y,
        };
    }

    /// Shows only a buried hero: `mode` 1 redraws the screen, 2 delays
    /// that to the next call.
    /// C: display.c:under_ground()
    pub fn under_ground(&mut self, mode: i32) {
        if self.hero.swallowed {
            return;
        }
        if mode == 1 || self.display_statics.ground_delay {
            self.clear_screen();
            self.display_statics.ground_delay = false;
        } else if mode == 2 {
            self.display_statics.ground_delay = true;
        } else {
            let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
            self.update_location(hero_x, hero_y);
        }
    }

    /// Redraws every monster, then the hero.
    /// C: display.c:see_monsters()
    pub fn see_monsters(&mut self) {
        if self.defer_see_monsters {
            return;
        }
        if let Some(s) = self.hero.steed {
            self.monsters.get_mut(s).ever_seen = true;
        }
        if let Some(s) = self.hero.stuck_to {
            self.monsters.get_mut(s).ever_seen = true;
        }
        const MON_STILL_ARRIVING: i64 = 0x100;
        let mut new_warned_objects = 0;
        let mut monster = self.level.monsters;
        while let Some(m) = monster {
            let monster_info = self.monsters.get(m);
            monster = monster_info.next;
            if monster_info.hit_points < 1 || monster_info.state & MON_STILL_ARRIVING != 0 {
                continue;
            }
            let (x, y, worm, data) = (
                monster_info.x,
                monster_info.y,
                monster_info.worm_number,
                monster_info.species,
            );
            self.update_location(x, y);
            if worm != 0 {
                self.see_worm_segments(m);
            }
            let p = self.hero.properties[WARN_OF_MON];
            if (p.intrinsic != 0 || p.extrinsic != 0)
                && self.action_context.warning_type.object
                    & self.monster_types[data as usize].flags2
                    != 0
            {
                new_warned_objects += 1;
            }
        }
        if new_warned_objects != self.warned_monster_count {
            self.warning_blade_glows(new_warned_objects);
            self.warned_monster_count = new_warned_objects;
        }
        if self.hero.steed.is_none() {
            let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
            self.update_location(hero_x, hero_y);
        }
    }

    /// Blocks or unblocks sight at an invisible mimic posing as something
    /// that blocks it, as See_invisible changes.
    /// C: display.c:mimic_light_blocking()
    /// C macro: monst.h:is_lightblocker_mappear()
    fn mimic_light_blocking(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        let blocker = (m.appearance_kind() == APPEARANCE_OBJECT && m.appearance == BOULDER as u32)
            || (m.appearance_kind() == APPEARANCE_FURNITURE
                && (m.appearance == S_hcdoor
                    || m.appearance == S_vcdoor
                    || m.appearance < S_ndoor
                    || m.appearance == S_tree));
        if m.invisible && blocker {
            let (x, y) = (m.x, m.y);
            if self.see_invisible() {
                self.block_point(x, y);
            } else {
                self.unblock_point(x, y);
            }
        }
    }

    /// C: display.c:set_mimic_blocking()
    pub fn set_mimic_blocking(&mut self) {
        let mut monster = self.level.monsters;
        while let Some(m) = monster {
            monster = self.monsters.get(m).next;
            if self.monsters.get(m).hit_points > 0 {
                self.mimic_light_blocking(m);
            }
        }
    }

    /// Redraws every spot with a floor object on top, as hallucination
    /// starts or stops.
    /// C: display.c:see_objects()
    pub fn see_objects(&mut self) {
        let mut object = self.level.floor_objects;
        while let Some(o) = object {
            let item = self.objects.get(o);
            object = item.next;
            let (x, y) = (item.x, item.y);
            if self.visible_object_at(x, y) == Some(o) {
                self.update_location(x, y);
            }
        }
        self.update_inventory();
    }

    /// Looks closely at the top object of each pile near the hero, and
    /// redraws one shown as a generic object.
    /// C: display.c:see_nearby_objects()
    pub fn see_nearby_objects(&mut self) {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let r = if self.hero.xray_range > 2 {
            self.hero.xray_range as i16
        } else {
            2
        };
        let near_distance = i32::from(r * r) * 2 - i32::from(r);
        for near_y in y - r..=y + r {
            for near_x in x - r..=x + r {
                if !crate::dungeon::teleport::is_on_map(near_x, near_y) {
                    continue;
                }
                let Some(object) = self.visible_object_at(near_x, near_y) else {
                    continue;
                };
                if self.objects.get(object).description_known {
                    continue;
                }
                if !self.vision.can_see_location(near_x, near_y)
                    || self.distance_to_hero(near_x, near_y) > near_distance
                {
                    continue;
                }
                self.observe_object(object);
                let glyph =
                    self.level.memory[crate::dungeon::level::cell_index(near_x, near_y)].glyph;
                if glyph_is_generic_object(glyph) {
                    self.update_location_forced(near_x, near_y);
                }
            }
        }
    }

    /// Redraws the traps shown, as hallucination starts or stops.
    /// C: display.c:see_traps()
    pub fn see_traps(&mut self) {
        for i in 0..self.level.traps.len() {
            let p = self.level.traps[i].position;
            if glyph_is_trap(self.glyph_buffer.borrow().rows[p.y as usize][p.x as usize].glyph) {
                self.update_location(p.x, p.y);
            }
        }
    }

    /// C: display.c:curs_on_u()
    pub fn cursor_on_hero(&mut self) {
        self.flush_screen(true);
    }

    /// The `^R` command.
    /// C: display.c:doredraw()
    pub fn redraw_command(&mut self) -> i32 {
        self.redraw_screen();
        crate::command::ECMD_OK
    }

    /// Redraws the whole map from memory, then what the hero now sees.
    /// C: display.c:docrt()
    pub fn redraw_screen(&mut self) {
        self.redraw_screen_with_flags(DOCRT_RECALC);
    }

    /// [`Game::redraw_screen`] with C's `docrt*` flags.
    /// C: display.c:docrt_flags()
    pub fn redraw_screen_with_flags(&mut self, refresh_flags: u32) {
        let map_only = refresh_flags & DOCRT_MAP_ONLY != 0;
        let redraw_only = refresh_flags & DOCRT_REFRESH != 0;
        let no_clearing = refresh_flags & DOCRT_NOCLS != 0;
        if self.hero.position.x == 0 || self.program_state.redrawing {
            return;
        }
        self.program_state.redrawing = true;
        if redraw_only {
            self.redraw_map(false);
        } else if self.hero.swallowed {
            self.swallowed(true);
        } else if self.underwater() && !self.topology.is_named(self.hero.level, "water") {
            self.under_water(1);
        } else if self.hero.buried {
            self.under_ground(1);
        } else {
            self.recalculate_vision(2);
            if !no_clearing {
                self.clear_screen();
            }
            for x in 1..COLNO as i16 {
                for y in 0..ROWNO as i16 {
                    let glyph = self.level.memory[crate::dungeon::level::cell_index(x, y)].glyph;
                    self.show_glyph(x, y, glyph);
                }
            }
            self.recalculate_vision(0);
            self.see_monsters();
        }
        if !map_only {
            self.update_inventory();
            self.display_state.redraw_status = true;
        }
        self.program_state.redrawing = false;
    }

    /// Resends the map the glyph buffer holds to the window port.
    /// C: display.c:redraw_map()
    pub fn redraw_map(&mut self, cursor_on_u: bool) {
        if self.hero.position.x == 0
            || self.suppress_map_output()
            || self.hero.previous_level != self.hero.level
        {
            return;
        }
        for y in 0..ROWNO as i16 {
            for x in 1..COLNO as i16 {
                let (background, frame_color) = self.background_glyph_and_frame_color(x, y);
                self.print_buffered_glyph(x, y, background, frame_color);
            }
        }
        self.flush_screen(cursor_on_u);
    }

    /// Redoes the remembered dark floor and corridors after the
    /// `dark_room` option changes.
    /// C: display.c:reglyph_darkroom()
    pub fn reglyph_dark_room(&mut self) {
        use crate::display::symbols::{SYM_NOTHING, SYM_OFF_X};
        let rogue = self.topology.is_named(self.hero.level, "rogue");
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let position = Coord { x, y };
                let index = crate::dungeon::level::cell_index(x, y);
                let was_lit = self.level.was_lit_at(position);
                let can_see = self.vision.can_see_location(x, y);
                let seen_angles = self.level.seen_angles_at(position);
                let terrain = self.level.cell(position).expect("on the map").terrain;
                let mut glyph = self.level.memory[index].glyph;
                if !self.flags.dark_room {
                    if glyph == self.map_symbol_glyph(S_corr) && was_lit {
                        glyph = self.map_symbol_glyph(S_litcorr);
                    }
                } else if glyph == self.map_symbol_glyph(S_litcorr) && !can_see {
                    glyph = self.map_symbol_glyph(S_corr);
                }
                if !self.flags.dark_room || !self.instance_flags.wc_color || rogue {
                    if glyph == self.map_symbol_glyph(S_darkroom) {
                        glyph = if was_lit {
                            self.map_symbol_glyph(S_room)
                        } else {
                            GLYPH_NOTHING_OFF
                        };
                    }
                } else if (glyph == self.map_symbol_glyph(S_room)
                    && seen_angles != 0
                    && was_lit
                    && !can_see)
                    || (glyph == GLYPH_NOTHING_OFF
                        && terrain == Terrain::Room
                        && seen_angles != 0
                        && !can_see)
                {
                    glyph = self.map_symbol_glyph(S_darkroom);
                }
                self.level.memory[index].glyph = glyph;
            }
        }
        let s = &mut self.symbols.shown_symbols;
        s[S_darkroom as usize] = if self.flags.dark_room && self.instance_flags.wc_color {
            s[S_room as usize]
        } else {
            s[SYM_NOTHING + SYM_OFF_X]
        };
    }

    /// [`Game::update_location`], then marks the spot changed even if its glyph is
    /// the same.
    /// C: display.c:newsym_force()
    pub fn update_location_forced(&mut self, x: i16, y: i16) {
        self.update_location(x, y);
        let mut g = self.glyph_buffer.borrow_mut();
        g.rows[y as usize][x as usize].changed = true;
        if g.start[y as usize] > x {
            g.start[y as usize] = x;
        }
        if g.stop[y as usize] < x {
            g.stop[y as usize] = x;
        }
    }

    /// Resends columns `start..=stop` of row `y` of the glyph buffer to
    /// the window port, for a port that erased them.
    /// C: display.c:row_refresh()
    pub fn row_refresh(&mut self, start: i16, stop: i16, y: i16) {
        let corner = self.glyph_buffer.borrow().rows[0][0];
        let force = corner.tty_char != NUL_GBUF.tty_char
            || corner.glyph_map.color != NUL_GBUF.glyph_map.color
            || corner.glyph_map.glyph_flags != NUL_GBUF.glyph_map.glyph_flags;
        for x in start..=stop {
            let glyph = self.glyph_buffer.borrow().rows[y as usize][x as usize].glyph;
            let (background, frame_color) = self.background_glyph_and_frame_color(x, y);
            if force || glyph != GLYPH_UNEXPLORED || frame_color != NO_COLOR {
                self.print_buffered_glyph(x, y, background, frame_color);
            }
        }
    }

    /// Sends what the glyph buffer has at (`x`, `y`) to the map window.
    /// C macro: display.c:Glyphinfo_at()
    fn print_buffered_glyph(&mut self, x: i16, y: i16, background: i32, frame_color: u8) {
        let entry = self.glyph_buffer.borrow().rows[y as usize][x as usize];
        let glyph = GlyphInfo {
            glyph: entry.glyph,
            tty_char: entry.tty_char,
            glyph_map: entry.glyph_map,
        };
        let background = self.glyph_info(x, y, background, 0);
        let window = self.windows.map;
        self.window
            .print_glyph(window, x, y, &glyph, &background, frame_color);
    }

    /// Clears the screen and the glyph buffer.
    /// C: display.c:cls()
    pub fn clear_screen(&mut self) {
        if self.display_statics.clearing_screen {
            return;
        }
        self.display_statics.clearing_screen = true;
        let win_message = self.windows.message;
        self.window.display_window(win_message, false);
        self.display_state.redraw_status = true;
        let win_map = self.windows.map;
        self.window.clear_window(win_map);
        self.clear_glyph_buffer();
        self.display_statics.clearing_screen = false;
    }

    /// Sends the changed glyphs to the map window, row by row, then puts
    /// the cursor on the hero (with `cursor_on_u`), after redrawing the
    /// status lines if they changed. C's `-1` (toggling a delay of all
    /// flushing) is [`Game::toggle_delay_flushing`].
    /// C: display.c:flush_screen()
    /// C macro: display.c:reset_glyph_bbox()
    pub fn flush_screen(&mut self, cursor_on_u: bool) {
        if self.suppress_map_output() || self.display_statics.delay_flushing || self.flushing {
            return;
        }
        self.flushing = true;
        self.tell_port_settings();
        if self.display_state.update_status || self.display_state.redraw_status {
            self.update_status_lines();
        } else if self.display_state.update_status_time {
            self.update_time_status();
        }
        let win_map = self.windows.map;
        for y in 0..ROWNO {
            let (start, stop) = {
                let buffer = self.glyph_buffer.borrow();
                (buffer.start[y], buffer.stop[y])
            };
            let mut x = start;
            while x <= stop {
                let (background, frame_color) = self.background_glyph_and_frame_color(x, y as i16);
                let changed = self.glyph_buffer.borrow().rows[y][x as usize].changed;
                if changed || frame_color != NO_COLOR {
                    self.print_buffered_glyph(x, y as i16, background, frame_color);
                    self.glyph_buffer.borrow_mut().rows[y][x as usize].changed = false;
                }
                x += 1;
            }
        }
        let mut buffer = self.glyph_buffer.borrow_mut();
        buffer.start = [COLNO as i16 - 1; ROWNO];
        buffer.stop = [0; ROWNO];
        drop(buffer);
        if cursor_on_u {
            let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
            self.window.set_cursor(win_map, hero_x, hero_y);
        }
        self.window.display_window(win_map, false);
        self.flushing = false;
    }

    /// Toggles holding back all flushing, and flushes when that ends.
    /// C: display.c:flush_screen()
    pub fn flush_screen_postpone(&mut self) {
        if self.suppress_map_output() {
            return;
        }
        self.toggle_delay_flushing();
        if !self.display_statics.delay_flushing {
            self.flush_screen(true);
        }
    }

    /// Toggles holding back all flushing.
    /// C: display.c:flush_screen()
    pub fn toggle_delay_flushing(&mut self) {
        self.display_statics.delay_flushing = !self.display_statics.delay_flushing;
    }

    /// The glyph shown at (`x`, `y`).
    /// C: display.c:glyph_at()
    pub fn glyph_at(&self, x: i16, y: i16) -> i32 {
        if x < 0 || y < 0 || x >= COLNO as i16 || y >= ROWNO as i16 {
            return self.map_symbol_glyph(S_room);
        }
        self.glyph_buffer.borrow().rows[y as usize][x as usize].glyph
    }

    /// The background glyph a graphical port may draw under (`x`, `y`)
    /// (with the `use_background_glyph` option), and the frame color.
    /// C: display.c:get_bkglyph_and_framecolor()
    fn background_glyph_and_frame_color(&self, x: i16, y: i16) -> (i32, u8) {
        let mut temporary_background = GLYPH_UNEXPLORED;
        let position = Coord { x, y };
        if self.instance_flags.use_background_glyph
            && self.level.seen_angles_at(position) != 0
            && self.glyph_buffer.borrow().rows[y as usize][x as usize].glyph != GLYPH_UNEXPLORED
        {
            let terrain = self.level.cell(position).expect("on the map").terrain;
            let was_lit = self.level.was_lit_at(position);
            let mut index = match terrain {
                Terrain::SecretCorridor | Terrain::Stone => {
                    if self.level.arboreal {
                        S_tree
                    } else {
                        S_stone
                    }
                }
                Terrain::Room => S_room,
                Terrain::Corridor => {
                    if was_lit || self.flags.lit_corridor {
                        S_litcorr
                    } else {
                        S_corr
                    }
                }
                Terrain::Ice => S_ice,
                Terrain::Air => S_air,
                Terrain::Cloud => S_cloud,
                Terrain::Pool | Terrain::Moat => S_pool,
                Terrain::Water => S_water,
                Terrain::LavaPool => S_lava,
                Terrain::LavaWall => S_lavawall,
                _ => S_room,
            };
            if !self.vision.can_see_location(x, y) && (!was_lit || self.flags.dark_room) {
                if terrain == Terrain::Corridor && index == S_litcorr {
                    index = S_corr;
                } else if index == S_room {
                    index = if self.flags.dark_room && self.instance_flags.wc_color {
                        self.dark_room_symbol()
                    } else {
                        S_stone
                    };
                }
            }
            if index != S_room {
                temporary_background = self.map_symbol_glyph(index);
            }
        }
        let frame_color = self
            .position_picker
            .map_frame_color
            .filter(|_| self.instance_flags.bgcolors && self.map_position_valid(x, y));
        (temporary_background, frame_color.unwrap_or(NO_COLOR))
    }

    /// Forgets seeing (`x1`, `y1`) from (`x0`, `y0`), as when a vault
    /// guard's corridor goes away.
    /// C: display.c:unset_seenv()
    pub fn unset_seen_angles(&mut self, x0: i16, y0: i16, x1: i16, y1: i16) {
        let (dx, dy) = (x1 - x0, y0 - y1);
        let position = Coord { x: x1, y: y1 };
        let angles = crate::display::vision::SEENV_MATRIX[(dy + 1) as usize][(dx + 1) as usize];
        let seen_angles = self.level.seen_angles_at(position);
        self.level.set_seen_angles(position, seen_angles & !angles);
    }

    /// Tells the window port to update the permanent inventory, once the
    /// game is under way.
    /// C: invent.c:update_inventory()
    pub fn update_inventory(&mut self) {
        if !self.program_state.in_move_loop || self.suppress_map_output() {
            return;
        }
        let save_suppress_price = self.instance_flags.suppress_price;
        self.instance_flags.suppress_price = 0;
        self.window.update_inventory();
        self.instance_flags.suppress_price = save_suppress_price;
    }
}

/// Flags of `redraw_screen_with()`.
/// C: enum docrt_flags_bits
pub const DOCRT_RECALC: u32 = 0;
pub const DOCRT_MAP_ONLY: u32 = 1;
pub const DOCRT_REFRESH: u32 = 2;
pub const DOCRT_NOCLS: u32 = 4;

/// The terrain mimic furniture symbol `symbol` stands for.
/// C: mkroom.c:cmap_to_type()
#[allow(non_upper_case_globals)] // C's S_* names in the patterns
pub fn map_symbol_terrain(symbol: u32) -> Terrain {
    match symbol {
        S_vwall => Terrain::VerticalWall,
        S_hwall => Terrain::HorizontalWall,
        S_tlcorn => Terrain::TopLeftCorner,
        S_trcorn => Terrain::TopRightCorner,
        S_blcorn => Terrain::BottomLeftCorner,
        S_brcorn => Terrain::BottomRightCorner,
        S_crwall => Terrain::CrossWall,
        S_tuwall => Terrain::TUpWall,
        S_tdwall => Terrain::TDownWall,
        S_tlwall => Terrain::TLeftWall,
        S_trwall => Terrain::TRightWall,
        S_ndoor | S_vodoor | S_hodoor | S_vcdoor | S_hcdoor => Terrain::Door,
        S_bars => Terrain::IronBars,
        S_tree => Terrain::Tree,
        S_room | S_darkroom => Terrain::Room,
        S_corr | S_litcorr => Terrain::Corridor,
        S_upstair | S_dnstair => Terrain::Stairs,
        S_upladder | S_dnladder => Terrain::Ladder,
        S_altar => Terrain::Altar,
        S_grave => Terrain::Grave,
        S_throne => Terrain::Throne,
        S_sink => Terrain::Sink,
        S_fountain => Terrain::Fountain,
        S_pool => Terrain::Pool,
        S_ice => Terrain::Ice,
        S_lava => Terrain::LavaPool,
        S_vodbridge | S_hodbridge => Terrain::DrawbridgeDown,
        S_vcdbridge | S_hcdbridge => Terrain::DrawbridgeWall,
        S_air => Terrain::Air,
        S_cloud => Terrain::Cloud,
        S_water => Terrain::Water,
        _ => Terrain::Stone,
    }
}

/// C macro: display.h:glyph_is_swallow()
pub fn glyph_is_swallow(glyph: i32) -> bool {
    (GLYPH_SWALLOW_OFF..GLYPH_EXPLODE_OFF).contains(&glyph)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C complains with `impossible()` and goes on; a damaged save file can
    /// bring either about.
    #[test]
    fn a_bad_glyph_or_place_is_not_fatal() {
        let mut game = Game::new(1, 1);
        game.show_glyph(5, 5, MAX_GLYPH);
        game.show_glyph(COLNO as i16, 5, GLYPH_CMAP_MAIN_OFF + 2);
        assert_eq!(
            glyph_kind(GLYPH_CMAP_MAIN_OFF + 2),
            ("main dungeon walls", 2)
        );
        assert_eq!(glyph_kind(GLYPH_OBJ_OFF + 1), ("generic object", 1));
        assert_eq!(glyph_kind(MAX_GLYPH), ("invalid", -1));
    }
}

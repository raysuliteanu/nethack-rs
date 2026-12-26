// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from display.c, glyphs.c, dungeon.c, mon.c,
// worm.c and mkroom.c. The Git history records each change and its date.
//
// Copyright (c) Dean Luick, with acknowledgements to Kevin Darcy and Dave
//     Cohrs, 1990.
// Copyright (c) Michael Allison, 2021.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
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

pub(crate) mod glyph_customization;
mod glyph_map;
pub mod light;
mod location_updates;
pub(crate) mod redraw;
pub mod symbols;
mod temporary_glyphs;
pub(crate) mod vision;
mod wall_angles;

use crate::dungeon::DungeonTopology;
use crate::dungeon::drawbridge::{DB_ICE, DB_LAVA, DB_MOAT, DB_UNDER};
use crate::dungeon::level::{COLNO, D_BROKEN, D_ISOPEN, Level, ROWNO, Terrain};
use crate::game::{Game, Hero, MonsterId, ObjectId};
use crate::monster::MonsterStore;
use crate::monster::creation::{
    APPEARANCE_FURNITURE, APPEARANCE_MONSTER, APPEARANCE_NOTHING, APPEARANCE_OBJECT,
};
use crate::object::OBJ_FLOOR;
use crate::object::ObjectStore;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;
use wall_angles::wall_angle;

/// C: NO_GLYPH
pub const NO_GLYPH: i32 = MAX_GLYPH;
/// C: GLYPH_UNEXPLORED, GLYPH_INVISIBLE
pub const GLYPH_UNEXPLORED: i32 = GLYPH_UNEXPLORED_OFF;
pub(crate) const GLYPH_INVISIBLE: i32 = GLYPH_INVIS_OFF;

/// The number of trap symbols.
/// C: MAXTCHARS
const MAXTCHARS: u32 = TRAPNUM as u32 - 1;

/// C: PHYSICALLY_SEEN, DETECTED
const PHYSICALLY_SEEN: i32 = 0x1;
const DETECTED: i32 = 0x2;

/// The wall modes.
/// C: WM_MASK
pub(crate) const WM_MASK: u8 = 0x07;
pub(crate) const WM_C_OUTER: u8 = 1;
pub(crate) const WM_C_INNER: u8 = 2;
const WM_T_LONG: u8 = 1;
const WM_T_BL: u8 = 2;
const WM_T_BR: u8 = 3;
const WM_X_TL: u8 = 1;
const WM_X_TR: u8 = 2;
const WM_X_BL: u8 = 3;
const WM_X_BR: u8 = 4;
const WM_X_TLBR: u8 = 5;
const WM_X_BLTR: u8 = 6;

/// Altar alignments.
/// C: AM_MASK, enum altar_types
pub(crate) const AM_MASK: u8 = 0x07;
const AM_CHAOTIC: u8 = 0x01;
const AM_NEUTRAL: u8 = 0x02;
const AM_LAWFUL: u8 = 0x04;
/// In an altar's flags: it is in a temple.
/// C: AM_SHRINE
pub(crate) const AM_SHRINE: u8 = 0x08;
/// In an altar's flags: it is the high altar of the Sanctum or the Astral
/// Plane.
/// C: AM_SANCTUM
pub const AM_SANCTUM: u8 = 0x10;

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
const MG_HERO: u32 = 0x00001;
const MG_CORPSE: u32 = 0x00002;
const MG_INVIS: u32 = 0x00004;
pub const MG_DETECT: u32 = 0x00008;
pub const MG_PET: u32 = 0x00010;
const MG_RIDDEN: u32 = 0x00020;
const MG_STATUE: u32 = 0x00040;
pub const MG_OBJPILE: u32 = 0x00080;
pub const MG_BW_LAVA: u32 = 0x00100;
pub const MG_BW_ICE: u32 = 0x00200;
pub const MG_BW_SINK: u32 = 0x00200;
pub const MG_BW_ENGR: u32 = 0x00200;
const MG_NOTHING: u32 = 0x00400;
const MG_UNEXPL: u32 = 0x00800;
const MG_MALE: u32 = 0x01000;
pub const MG_FEMALE: u32 = 0x02000;

/// Ignore the accessibility symbol overrides.
/// C: MG_FLAG_NOOVERRIDE
const MG_FLAG_NOOVERRIDE: u32 = 0x01;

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
pub(crate) const CLR_BLACK: u8 = 0;
const CLR_RED: u8 = 1;
pub(crate) const CLR_GREEN: u8 = 2;
const CLR_BROWN: u8 = 3;
const CLR_BLUE: u8 = 4;
const CLR_MAGENTA: u8 = 5;
const CLR_GRAY: u8 = 7;
const NO_COLOR: u8 = 8;
const CLR_ORANGE: u8 = 9;
pub(crate) const CLR_BRIGHT_GREEN: u8 = 10;
const CLR_YELLOW: u8 = 11;
const CLR_BRIGHT_BLUE: u8 = 12;
const CLR_BRIGHT_MAGENTA: u8 = 13;
pub(crate) const CLR_WHITE: u8 = 15;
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
    pub(crate) changed: bool,
}

/// C: gg.gbuf, gg.gbuf_start, gg.gbuf_stop
#[derive(Clone, Debug)]
pub struct GlyphBuffer {
    pub rows: [[GlyphBufferEntry; COLNO]; ROWNO],
    pub(crate) start: [i16; ROWNO],
    pub(crate) stop: [i16; ROWNO],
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

/// What the map display keeps: the glyph buffer and the glyph map, the hero's
/// vision, which parts of the screen need updating, the symbols in use, and
/// `display.c`'s statics and flush state.
pub struct Display {
    /// What the map window shows. A window port can share it.
    /// C: gg.gbuf
    pub glyph_buffer: std::rc::Rc<std::cell::RefCell<crate::display::GlyphBuffer>>,
    /// `flush_screen()` is running.
    /// C: flushing
    pub(crate) flushing: bool,
    /// The hero's vision (`vision.c`'s state and C `gv.viz_array`).
    pub vision: Box<crate::display::vision::Vision>,
    /// C: disp
    pub(crate) state: crate::game::DisplayState,
    /// The map symbols in use (`symbols.c`).
    pub symbols: Box<crate::display::symbols::Symbols>,
    /// How each glyph is drawn on this level.
    /// C: glyphmap
    pub glyph_map: Vec<crate::display::GlyphMap>,
    /// C: gg.glyphmap_perlevel_flags
    pub(crate) glyph_map_level_flags: u32,
    /// `display.c`'s function statics.
    pub(crate) statics: crate::display::DisplayStatics,
    /// Each glyph's name in lower case, once one is asked for.
    /// C: glyphname_hash_indices_ptr
    pub(crate) glyph_names: Option<std::collections::HashMap<String, i32>>,
    /// The symbol set whose file was read last.
    /// C: gs.symset_which_set
    pub(crate) last_symbol_set_read: crate::display::symbols::GraphicsSet,
    /// Customizations without a symbol set that the player was told of.
    pub(crate) customization_complaints: u8,
}

impl Default for Display {
    fn default() -> Self {
        Self {
            glyph_buffer: Default::default(),
            flushing: false,
            vision: Box::default(),
            state: crate::game::DisplayState::default(),
            symbols: Box::default(),
            // C's zeroed table until the first reset_glyphmap().
            glyph_map: vec![
                crate::display::GlyphMap::default();
                nethack_data::tables::ids::MAX_GLYPH as usize
            ],
            glyph_map_level_flags: 0,
            statics: Default::default(),
            glyph_names: None,
            last_symbol_set_read: crate::display::symbols::GraphicsSet::Primary,
            customization_complaints: 0,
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
pub(crate) fn glyph_species(glyph: i32) -> Option<Species> {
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
    Some(Species((offset % i32::from(NUMMONS)) as i16))
}

/// An object class's generic glyph, on its own or on top of a pile.
/// C macro: display.h:glyph_is_generic_object()
fn glyph_is_generic_object(glyph: i32) -> bool {
    let first = i32::from(FIRST_OBJECT.0);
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
    let first_object = i32::from(FIRST_OBJECT.0);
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
        .expect("the last kind starts at glyph 0, and a negative glyph returned above");
    (text, glyph - first)
}

/// C macro: display.h:monnum_to_glyph()
/// C macro: display.h:petnum_to_glyph()
fn monster_glyph(species: Species, female: bool) -> i32 {
    i32::from(species.0)
        + if female {
            GLYPH_MON_FEM_OFF
        } else {
            GLYPH_MON_MALE_OFF
        }
}

fn pet_glyph(species: Species, female: bool) -> i32 {
    i32::from(species.0)
        + if female {
            GLYPH_PET_FEM_OFF
        } else {
            GLYPH_PET_MALE_OFF
        }
}

impl Game {
    /// The glyph of the terrain at (`x`, `y`), as the hero sees it.
    /// C: display.c:back_to_glyph()
    pub(crate) fn back_to_glyph(&mut self, x: i16, y: i16) -> i32 {
        let position = Coord { x, y };
        let cell = *self
            .level
            .cell(position)
            .expect("callers pass a position on the map, as C indexes levl[x][y] unchecked");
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
        self.topology.map_symbol_glyph(&self.hero, index)
    }

    /// C macro: display.h:hero_glyph
    pub(crate) fn hero_glyph(&self) -> i32 {
        let species = if self.hero.is_polymorphed() || !self.flags.showrace {
            self.hero.current_species
        } else {
            self.hero_extras.race.species
        };
        monster_glyph(species, self.hero.own_form_is_female(&self.flags))
    }

    /// Records the terrain the hero last saw at `at`.
    /// C: dungeon.c:update_lastseentyp()
    pub(crate) fn update_last_seen_terrain(&mut self, at: Coord) {
        let Coord { x, y } = at;
        let mut terrain = self.level.surface_at(x, y);
        if let Some(m) = self.level.monster_at_position(x, y)
            && self.monsters.get(m).appearance_kind() == APPEARANCE_FURNITURE
            && self.can_see_monster(m)
        {
            terrain = map_symbol_terrain(self.monsters.get(m).appearance);
        }
        self.level.memory[crate::dungeon::level::cell_index(x, y)].last_seen_terrain = terrain;
    }

    /// Puts `glyph` in the glyph buffer at (`x`, `y`), marking it changed
    /// if it differs from what is there.
    /// C: display.c:show_glyph()
    pub(crate) fn show_glyph(&mut self, x: i16, y: i16, glyph: i32) {
        if self.level_generation.making_level {
            return;
        }
        if !crate::dungeon::level::is_on_map(x, y) {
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
        let mut buffer = self.display.glyph_buffer.borrow_mut();
        let entry = &mut buffer.rows[y as usize][x as usize];
        if entry.glyph != glyph
            || entry.tty_char != info.tty_char
            || entry.glyph_map.custom_color != info.glyph_map.custom_color
            || entry.glyph_map.glyph_flags != info.glyph_map.glyph_flags
            || entry.glyph_map.color != info.glyph_map.color
            || self.options.instance_flags.use_background_glyph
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
            let old_locations =
                std::mem::replace(&mut self.interface.message_state.tells_locations, true);
            let (.., what, _) = self.do_screen_description(Coord { x, y }, true, 0);
            self.print_message_at(x, y, &format!("{what}."));
            self.interface.message_state.tells_locations = old_locations;
        }
    }

    /// Whether option `mention_map` tells of `glyph` appearing at (`x`, `y`).
    /// C: display.c:show_glyph()
    fn tells_glyph_change(&self, x: i16, y: i16, glyph: i32) -> bool {
        let state = &self.program.state;
        if !self.options.accessibility.map_changes
            || self.options.accessibility.notices_blocked != 0
            || state.redrawing
            || state.game_over
            || state.output_stopped
            || self.program.suppress_map_output(&self.level_generation)
        {
            return false;
        }
        let old = self.display.glyph_buffer.borrow().rows[y as usize][x as usize];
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
            && !(self.options.accessibility.monster_notices && glyph_is_monster(glyph))
            && !glyph_is_monster(old.glyph)
            && !self.hero.is_at(x, y)
    }

    /// The hero's steed, or the hero as themselves, or what they mimic.
    /// C macro: display.h:display_self()
    /// C macro: display.h:maybe_display_usteed()
    /// C macro: display.h:ridden_mon_to_glyph()
    pub(crate) fn display_self(&mut self) {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        if let Some(steed) = self
            .hero
            .steed
            .filter(|&s| self.monsters.monster_visible(&self.hero, s))
        {
            let m = self.monsters.get(steed);
            let (species, female) = (m.species, m.female);
            let offset = if female {
                GLYPH_RIDDEN_FEM_OFF
            } else {
                GLYPH_RIDDEN_MALE_OFF
            };
            let glyph = i32::from(self.hero.what_monster(&mut self.rng, species).0) + offset;
            self.show_glyph(x, y, glyph);
            return;
        }
        let appearance = self.hero.appearance;
        let glyph = match self.hero.appearance_type {
            APPEARANCE_NOTHING => self.hero_glyph(),
            APPEARANCE_FURNITURE => self.topology.map_symbol_glyph(&self.hero, appearance),
            APPEARANCE_OBJECT => appearance as i32 + GLYPH_OBJ_OFF,
            _ => monster_glyph(
                Species(appearance as i16),
                self.hero.own_form_is_female(&self.flags),
            ),
        };
        self.show_glyph(x, y, glyph);
    }

    /// C: display.c:see_with_infrared()
    pub(crate) fn see_with_infrared(&self, monster: MonsterId) -> bool {
        let p = self.hero.properties[INFRAVISION];
        let m = self.monsters.get(monster);
        !self.hero.blind()
            && (p.intrinsic != 0 || !p.extrinsic.is_empty())
            && self.catalog.monster_types[m.species.index()]
                .flags3
                .intersects(M3_INFRAVISIBLE)
            && self.display.vision.could_see(m.position.x, m.position.y)
    }

    /// Telepathy senses the monster.
    /// C: display.c:tp_sensemon()
    pub(crate) fn telepathy_senses_monster(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        let p = self.hero.properties[TELEPAT];
        let mindless = self.catalog.monster_types[m.species.index()].mindless();
        let d = self.hero.distance_to(m.position.x, m.position.y);
        !mindless
            && ((self.hero.blind() && (p.intrinsic != 0 || !p.extrinsic.is_empty()))
                || (!p.extrinsic.is_empty() && d <= self.hero.unblind_telepathy_range))
    }

    /// C macro: hack.h:MATCH_WARN_OF_MON()
    fn match_warn_of_monster(&self, monster: MonsterId) -> bool {
        let p = self.hero.properties[WARN_OF_MON];
        if p.intrinsic == 0 && p.extrinsic.is_empty() {
            return false;
        }
        let data = self.monsters.get(monster).species;
        let flags2 = self.catalog.monster_types[data.index()].flags2;
        let w = &self.context.action.warning_type;
        w.object.intersects(flags2)
            || w.polymorphed.intersects(flags2)
            || w.species == Some(data.index())
    }

    /// Whether the hero sees monster `monster` (not just senses it).
    /// C: display.c:canseemon()
    pub(crate) fn can_see_monster(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        let seen = if m.worm_number != 0 {
            self.worm_known(monster)
        } else {
            self.display
                .vision
                .can_see_location(m.position.x, m.position.y)
                || self.see_with_infrared(monster)
        };
        seen && self.monsters.monster_visible(&self.hero, monster)
    }

    /// Whether the hero senses monster `monster` other than by sight.
    /// C: display.c:sensemon()
    pub(crate) fn senses_monster(&self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        (!self.hero.swallowed || self.hero.stuck_to == Some(monster))
            && (!self.underwater()
                || (self.hero.distance_to(m.position.x, m.position.y) <= 2
                    && self.is_pool(m.position.x, m.position.y)))
            && (self.hero.detect_monsters()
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
    pub(crate) fn known_invisible(&self, monster: MonsterId) -> bool {
        const BOLT_LIM: i32 = 8;
        // C `INTRINSIC`: FROMOUTSIDE | FROMRACE | FROMEXPER.
        const INTRINSIC: i64 = 0x0700_0000;
        let m = self.monsters.get(monster);
        let p = self.hero.properties[TELEPAT];
        m.invisible
            && ((self
                .display
                .vision
                .can_see_location(m.position.x, m.position.y)
                && (self.hero.see_invisible() || self.hero.detect_monsters()))
                || (!self.hero.blind()
                    && (p.intrinsic & !INTRINSIC) != 0
                    && self.hero.distance_to(m.position.x, m.position.y) <= BOLT_LIM * BOLT_LIM))
    }

    /// Whether moving into peaceful monster `monster` should not attack it.
    /// C: display.c:is_safemon()
    pub(crate) fn is_safe_monster(&self, monster: MonsterId) -> bool {
        let prop = |i: u8| {
            let p = self.hero.properties[i];
            p.intrinsic != 0 || !p.extrinsic.is_empty()
        };
        self.flags.safe_pet
            && self.monsters.get(monster).peaceful
            && self.can_spot_monster(monster)
            && !prop(CONFUSION)
            && !self.hero.hallucination()
            && !prop(STUNNED)
    }

    /// C: display.c:mon_warning()
    fn monster_warning(&self, monster: MonsterId) -> bool {
        let p = self.hero.properties[WARNING];
        let m = self.monsters.get(monster);
        (p.intrinsic != 0 || !p.extrinsic.is_empty())
            && !m.peaceful
            && self.hero.distance_to(m.position.x, m.position.y) < 100
            && i32::from(m.level) / 4 >= self.context.action.warning_level
    }
}

impl MonsterStore {
    /// Not invisible to the hero, hiding or buried.
    /// C: display.c:mon_visible()
    pub(crate) fn monster_visible(&self, hero: &Hero, monster: MonsterId) -> bool {
        let m = self.get(monster);
        (!m.invisible || hero.see_invisible()) && !m.undetected && !m.buried
    }
}

impl DungeonTopology {
    /// The glyph of map symbol `index` (`S_*`) on the hero's level: the walls
    /// differ by dungeon.
    /// C macro: display.h:cmap_to_glyph()
    /// C: display.c:fn_cmap_to_glyph()
    pub(crate) fn map_symbol_glyph(&self, hero: &Hero, index: u32) -> i32 {
        let hero_level = hero.level;
        if index == S_stone {
            GLYPH_CMAP_STONE_OFF
        } else if index <= S_trwall {
            let base = if self.in_mines(hero_level) {
                GLYPH_CMAP_MINES_OFF
            } else if self.in_hell(hero_level) {
                GLYPH_CMAP_GEH_OFF
            } else if self.is_named(hero_level, "knox") {
                GLYPH_CMAP_KNOX_OFF
            } else if self.in_sokoban(hero_level) {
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
}

impl ObjectStore {
    /// Whether floor object `object` is on top of a pile.
    /// C macro: display.h:obj_is_piletop()
    fn object_is_pile_top(&self, level: &Level, object: ObjectId) -> bool {
        let o = self.get(object);
        if o.location != OBJ_FLOOR {
            return false;
        }
        let top = level.objects_at[o.position.x as usize * ROWNO + o.position.y as usize]
            .expect("place_object() put this floor object on its square's pile");
        match self.get(top).next_here {
            Some(next) => o.kind != BOULDER || self.get(next).kind == BOULDER,
            None => false,
        }
    }
}

impl Level {
    /// Always on but for the endgame's Plane of Water and some special
    /// levels.
    /// C: svl.level.flags.hero_memory
    pub(crate) fn remember_glyph(&mut self, x: i16, y: i16, glyph: i32) {
        if self.hero_memory {
            self.memory[crate::dungeon::level::cell_index(x, y)].glyph = glyph;
        }
    }
}

impl Display {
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

/// `temporary_glyph_at()` styles and controls.
/// C: DISP_*
pub const DISP_BEAM: i16 = -1;
const DISP_ALL: i16 = -2;
pub const DISP_TETHER: i16 = -3;
pub const DISP_FLASH: i16 = -4;
pub(crate) const DISP_ALWAYS: i16 = -5;
pub(crate) const DISP_CHANGE: i16 = -6;
pub const DISP_END: i16 = -7;
const DISP_FREEMEM: i16 = -8;
/// A tethered object comes back along its path.
/// C: BACKTRACK
pub const BACKTRACK: i16 = -1;

/// C: TMP_AT_MAX_GLYPHS
const TMP_AT_MAX_GLYPHS: usize = COLNO * 2;

/// One `temporary_glyph_at()` effect in progress (C chains nested ones
/// through `prev`).
/// C: struct tmp_glyph
#[derive(Clone, Debug)]
struct TemporaryGlyph {
    saved: Vec<Coord>,
    /// Whether the glyph was drawn at the matching `saved` position, so
    /// that only drawn positions are redrawn when the effect moves on.
    /// C: shown_on_map
    shown_on_map: Vec<bool>,
    style: i16,
    glyph: i32,
}

/// `display.c`'s function statics: `swallowed()`'s and `under_water()`'s
/// last position, the delayed full updates of `under_water()` and
/// `under_ground()`, `clear_screen()`'s and `flush_screen()`'s guards, and
/// `temporary_glyph_at()`'s effects, innermost last.
#[derive(Clone, Debug, Default)]
pub(crate) struct DisplayStatics {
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
pub(crate) fn glyph_is_invisible(glyph: i32) -> bool {
    glyph == GLYPH_INVISIBLE
}

/// C macro: display.h:glyph_is_trap()
pub(crate) fn glyph_is_trap(glyph: i32) -> bool {
    let off = GLYPH_CMAP_B_OFF + (S_arrow_trap - S_grave) as i32;
    (off..off + MAXTCHARS as i32).contains(&glyph)
}

/// C macro: display.h:glyph_is_cmap()
pub(crate) fn glyph_is_map_symbol(glyph: i32) -> bool {
    glyph >= GLYPH_CMAP_STONE_OFF && glyph < GLYPH_CMAP_C_OFF + (S_goodpos - S_digbeam) as i32 + 1
}

/// The map symbol (`S_*`) glyph `glyph` shows, or `MAXPCHARS` if it is
/// not a map symbol.
/// C: glyphs.c:glyph_to_cmap()
pub(crate) fn glyph_map_symbol(glyph: i32) -> u32 {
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
pub(crate) fn object_glyph(object_type: ObjectTypeId) -> i32 {
    i32::from(object_type.0) + GLYPH_OBJ_OFF
}

/// C macro: display.h:detected_monnum_to_glyph()
fn detected_monster_glyph(species: Species, female: bool) -> i32 {
    i32::from(species.0)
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

impl Game {
    // display.h's glyph macros, with the display RNG for hallucination.

    /// Flashes monster `monster`, sensed but not seen, where it is.
    /// C: mon.c:flash_mon()
    pub(crate) fn flash_monster(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let mut count = if self.display.vision.could_see(x, y) {
            8
        } else {
            4
        };
        if !self.flags.sparkle {
            count /= 2;
        }
        let saved = self.display.vision.could_see_bits_at(x, y);
        self.display.vision.set_could_see_bits_at(
            x,
            y,
            saved | crate::display::vision::IN_SIGHT | crate::display::vision::COULD_SEE,
        );
        let glyph = self.monster_glyph_at(monster, GLYPH_MON_MALE_OFF, GLYPH_MON_FEM_OFF);
        self.flash_glyph_at(x, y, glyph, count);
        self.display.vision.set_could_see_bits_at(x, y, saved);
        self.update_location(x, y);
    }

    /// Offset `male_off`/`female_off`.
    /// C macro: display.h:mon_to_glyph()
    /// C macro: display.h:pet_to_glyph()
    /// C macro: display.h:detected_mon_to_glyph()
    fn monster_glyph_at(&mut self, monster: MonsterId, male_off: i32, female_off: i32) -> i32 {
        let m = self.monsters.get(monster);
        let (species, female) = (
            self.catalog.monster_types[m.species.index()].species_index_of(),
            m.female,
        );
        i32::from(self.hero.what_monster(&mut self.rng, species).0)
            + if female { female_off } else { male_off }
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
        let species = self.hero.what_monster(&mut self.rng, PM_LONG_WORM_TAIL);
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
        let on_pile = self.objects.object_is_pile_top(&self.level, object);
        let o = self.objects.get(object);
        let (object_type, class, corpse_species, special, description_known) = (
            o.kind,
            o.class,
            o.corpse_species,
            o.special,
            o.description_known,
        );
        if object_type == STATUE {
            if self.hero.hallucination() {
                // C leaves the order of these two draws to the compiler,
                // as one expression; the oracle's compilers take them left
                // to right.
                let species = i32::from(random_monster(&mut self.rng).0);
                let male = self.rng.below_on_display_rng(2) == 0;
                return species
                    + if male {
                        GLYPH_MON_MALE_OFF
                    } else {
                        GLYPH_MON_FEM_OFF
                    };
            }
            let female = special & CORPSTAT_GENDER == CORPSTAT_FEMALE;
            let base = match (female, on_pile) {
                (true, true) => GLYPH_STATUE_FEM_PILETOP_OFF,
                (true, false) => GLYPH_STATUE_FEM_OFF,
                (false, true) => GLYPH_STATUE_MALE_PILETOP_OFF,
                (false, false) => GLYPH_STATUE_MALE_OFF,
            };
            return corpse_species + base;
        }
        if self.hero.hallucination() {
            return random_object_glyph(&mut self.rng);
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
            i32::from(object_type.0) + base
        }
    }

    /// Water (unless the hero is in it) and lava hide what is under them.
    /// C macro: display.h:covers_objects()
    /// C macro: display.h:covers_traps()
    pub(crate) fn covers_objects(&self, x: i16, y: i16) -> bool {
        let terrain = self
            .level
            .cell(Coord { x, y })
            .expect("callers pass a position on the map, as C indexes levl[x][y] unchecked")
            .terrain;
        (self.is_pool(x, y) && !self.underwater())
            || terrain == Terrain::LavaPool
            || terrain == Terrain::LavaWall
    }
}

impl DungeonTopology {
    /// Dark floor on the Rogue level is blank.
    /// C macro: sym.h:DARKROOMSYM
    fn dark_room_symbol(&self, hero: &Hero) -> u32 {
        if self.is_named(hero.level, "rogue") {
            S_stone
        } else {
            S_darkroom
        }
    }
}

/// C macro: display.h:random_monster()
fn random_monster(rng: &mut GameRng) -> Species {
    Species(rng.below_on_display_rng(i32::from(NUMMONS)) as i16)
}

/// C macro: display.h:random_object()
fn random_object(rng: &mut GameRng) -> ObjectTypeId {
    ObjectTypeId(
        (rng.below_on_display_rng(NUM_OBJECTS as i32 - i32::from(FIRST_OBJECT.0))
            + i32::from(FIRST_OBJECT.0)) as i16,
    )
}

/// C macro: display.h:random_obj_to_glyph()
fn random_object_glyph(rng: &mut GameRng) -> i32 {
    let random_type = random_object(rng);
    if random_type == CORPSE {
        i32::from(random_monster(rng).0) + GLYPH_BODY_OFF
    } else {
        i32::from(random_type.0) + GLYPH_OBJ_OFF
    }
}

impl Level {
    /// The top object at (`x`, `y`).
    /// C macro: display.h:vobj_at()
    pub(crate) fn visible_object_at(&self, x: i16, y: i16) -> Option<ObjectId> {
        self.objects_at[x as usize * ROWNO + y as usize]
    }

    /// C macro: engrave.h:spot_shows_engravings()
    fn spot_shows_engravings(&self, at: Coord) -> bool {
        matches!(
            self.cell(at)
                .expect("callers pass the position on the map that they display")
                .terrain,
            Terrain::Corridor | Terrain::Ice | Terrain::Room
        )
    }
}

/// The terrain mimic furniture symbol `symbol` stands for.
/// C: mkroom.c:cmap_to_type()
#[allow(non_upper_case_globals)] // C's S_* names in the patterns
fn map_symbol_terrain(symbol: u32) -> Terrain {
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
        S_lavawall => Terrain::LavaWall,
        _ => Terrain::Stone,
    }
}

/// C macro: display.h:glyph_is_swallow()
pub(crate) fn glyph_is_swallow(glyph: i32) -> bool {
    (GLYPH_SWALLOW_OFF..GLYPH_EXPLODE_OFF).contains(&glyph)
}

impl Hero {
    /// C macro: display.h:canspotself()
    pub(crate) fn can_spot_self(&self) -> bool {
        let p = &self.properties;
        let is_invisible = (p[INVIS].intrinsic != 0 || !p[INVIS].extrinsic.is_empty())
            && p[INVIS].blocked.is_empty();
        let invisible = is_invisible && !self.see_invisible();
        let can_see_self = self.blind() || self.swallowed || (!invisible && !self.undetected);
        can_see_self || self.senses_self()
    }

    /// C macro: youprop.h:Detect_monsters
    pub(crate) fn detect_monsters(&self) -> bool {
        let p = self.properties[DETECT_MONSTERS];
        p.intrinsic != 0 || !p.extrinsic.is_empty()
    }

    /// The squared distance from the hero.
    /// C macro: hack.h:distu()
    pub(crate) fn distance_to(&self, x: i16, y: i16) -> i32 {
        let dx = i32::from(self.position.x - x);
        let dy = i32::from(self.position.y - y);
        dx * dx + dy * dy
    }

    /// C macro: display.h:senseself()
    pub(crate) fn senses_self(&self) -> bool {
        !self.properties[TELEPAT].extrinsic.is_empty() || self.detect_monsters()
    }

    /// The glyph of the hero's form; something random while hallucinating.
    /// C macro: display.h:mon_to_glyph(), for the hero
    pub(crate) fn as_monster_glyph(&self, rng: &mut GameRng) -> i32 {
        let species = self.what_monster(rng, self.current_species);
        monster_glyph(species, false) // C does not keep gy.youmonst.female.
    }

    /// A random monster type while hallucinating.
    /// C macro: display.h:what_mon()
    fn what_monster(&self, rng: &mut GameRng, monster: Species) -> Species {
        if self.hallucination() {
            random_monster(rng)
        } else {
            monster
        }
    }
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

    /// C's glyph_is_monster() and glyph_to_mon() in display.h: ordinary,
    /// pet, detected and ridden glyphs, male and female, show a monster;
    /// the invisible marker and the bodies between them do not.
    #[test]
    fn monster_glyphs_name_their_species_in_every_range() {
        let last = NUMMONS - 1;
        let cases = [
            (GLYPH_MON_MALE_OFF, Some(0)),
            (GLYPH_MON_FEM_OFF - 1, Some(last)),
            (GLYPH_MON_FEM_OFF + 5, Some(5)),
            (GLYPH_PET_MALE_OFF + 7, Some(7)),
            (GLYPH_PET_FEM_OFF + i32::from(last), Some(last)),
            (GLYPH_INVIS_OFF, None),
            (GLYPH_DETECT_MALE_OFF, Some(0)),
            (GLYPH_DETECT_FEM_OFF + 9, Some(9)),
            (GLYPH_BODY_OFF, None),
            (GLYPH_RIDDEN_OFF - 1, None),
            (GLYPH_RIDDEN_MALE_OFF + 3, Some(3)),
            (GLYPH_RIDDEN_FEM_OFF + i32::from(last), Some(last)),
            (GLYPH_OBJ_OFF, None),
            (GLYPH_STATUE_MALE_OFF, None),
            (-1, None),
        ];
        for (glyph, species) in cases {
            assert_eq!(glyph_is_monster(glyph), species.is_some(), "glyph {glyph}");
            assert_eq!(glyph_species(glyph), species.map(Species), "glyph {glyph}");
        }
    }

    /// C's glyph_is_generic_object() in display.h: the glyphs after the
    /// strange object and before the first real object, in the plain and the
    /// pile-top ranges, are the generic ones.
    #[test]
    fn generic_object_glyphs_lie_between_strange_object_and_first_object() {
        let first = i32::from(FIRST_OBJECT.0);
        let cases = [
            (GLYPH_OBJ_OFF, false),
            (GLYPH_OBJ_OFF + 1, true),
            (GLYPH_OBJ_OFF + first - 2, true),
            (GLYPH_OBJ_OFF + first - 1, false),
            (GLYPH_OBJ_OFF + first, false),
            (GLYPH_OBJ_PILETOP_OFF, false),
            (GLYPH_OBJ_PILETOP_OFF + 1, true),
            (GLYPH_OBJ_PILETOP_OFF + first - 2, true),
            (GLYPH_OBJ_PILETOP_OFF + first - 1, false),
            (GLYPH_MON_OFF + 1, false),
        ];
        for (glyph, generic) in cases {
            assert_eq!(glyph_is_generic_object(glyph), generic, "glyph {glyph}");
        }
    }

    /// The glyph kinds of C's show_glyph() in display.c, which names the
    /// kind and the place within it of a glyph shown off the map.
    #[test]
    fn show_glyph_names_each_kind_of_glyph() {
        let first = i32::from(FIRST_OBJECT.0);
        let cases = [
            (-1, ("invalid", -1)),
            (GLYPH_MON_MALE_OFF + 4, ("male monster", 4)),
            (GLYPH_MON_FEM_OFF, ("female monster", 0)),
            (GLYPH_PET_MALE_OFF + 2, ("male pet", 2)),
            (GLYPH_INVIS_OFF, ("invisible monster", 0)),
            (GLYPH_BODY_OFF + 3, ("body", 3)),
            (GLYPH_OBJ_OFF, ("object", 0)),
            (GLYPH_OBJ_OFF + first - 1, ("object", first - 1)),
            (GLYPH_CMAP_STONE_OFF, ("stone", 0)),
            (GLYPH_CMAP_SOKO_OFF + 10, ("sokoban dungeon walls", 10)),
            (GLYPH_ALTAR_OFF + 4, ("altar", 4)),
            (GLYPH_SWALLOW_OFF + 9, ("swallow", 9)),
            (GLYPH_WARNING_OFF + 5, ("warning explosion", 5)),
            (
                GLYPH_OBJ_PILETOP_OFF + 1,
                ("generic object at top of a pile", 1),
            ),
            (GLYPH_OBJ_PILETOP_OFF, ("object at top of a pile", 0)),
            (GLYPH_UNEXPLORED_OFF, ("unexplored", 0)),
            (GLYPH_NOTHING_OFF, ("nothing", 0)),
        ];
        for (glyph, kind) in cases {
            assert_eq!(glyph_kind(glyph), kind, "glyph {glyph}");
        }
    }

    /// C's altar_to_glyph() in display.h: a sanctum altar is "other" whatever
    /// its alignment, a shrine flag does not matter, and anything outside the
    /// three alignment bits counts as unaligned.
    #[test]
    fn altar_glyphs_follow_the_alignment_bits() {
        let cases = [
            (0x00, 0),        // AM_NONE: unaligned
            (0x01, 1),        // AM_CHAOTIC
            (0x02, 2),        // AM_NEUTRAL
            (0x04, 3),        // AM_LAWFUL
            (0x04 | 0x08, 3), // lawful shrine
            (0x03, 0),        // two alignments at once: unaligned
            (0x07, 0),
            (0x10, 4),        // AM_SANCTUM
            (0x10 | 0x04, 4), // a lawful sanctum is still "other"
        ];
        for (mask, offset) in cases {
            assert_eq!(
                altar_to_glyph(mask),
                GLYPH_ALTAR_OFF + offset,
                "mask {mask:#x}"
            );
        }
    }

    /// C's glyph_is_trap() and glyph_is_cmap() in display.h: the trap glyphs
    /// are the TRAPNUM - 1 glyphs from the arrow trap's; map glyphs run from
    /// stone to the valid-position marker.
    #[test]
    fn trap_and_map_glyph_ranges_match_c() {
        // cmap B starts at S_grave (34); the arrow trap (49) is 15 further.
        let arrow = GLYPH_CMAP_B_OFF + 15;
        let trap_cases = [
            (arrow - 1, false),
            (arrow, true),
            (arrow + 24, true), // the trapped chest, 25th of TRAPNUM - 1
            (arrow + 25, false),
            (GLYPH_ZAP_OFF, false),
        ];
        for (glyph, trap) in trap_cases {
            assert_eq!(glyph_is_trap(glyph), trap, "glyph {glyph}");
        }
        let map_cases = [
            (GLYPH_CMAP_STONE_OFF - 1, false),
            (GLYPH_CMAP_STONE_OFF, true),
            (GLYPH_ZAP_OFF + 31, true),
            (GLYPH_CMAP_C_OFF + 9, true), // S_goodpos
            (GLYPH_CMAP_C_OFF + 10, false),
            (GLYPH_SWALLOW_OFF, false),
        ];
        for (glyph, map) in map_cases {
            assert_eq!(glyph_is_map_symbol(glyph), map, "glyph {glyph}");
        }
    }

    /// C's glyph_to_cmap() in glyphs.c: every wall set gives the same wall
    /// symbols, any altar glyph is S_altar, a zap glyph gives one of the four
    /// beams, swallow and explosion glyphs repeat their sets, and anything
    /// else is MAXPCHARS.
    #[test]
    fn map_symbol_of_each_kind_of_map_glyph() {
        let cases = [
            (GLYPH_CMAP_STONE_OFF, 0),
            (GLYPH_CMAP_MAIN_OFF, 1),      // S_vwall
            (GLYPH_CMAP_MINES_OFF + 3, 4), // S_trcorn
            (GLYPH_CMAP_GEH_OFF + 10, 11), // S_trwall
            (GLYPH_CMAP_KNOX_OFF + 6, 7),  // S_crwall
            (GLYPH_CMAP_SOKO_OFF + 1, 2),  // S_hwall
            (GLYPH_CMAP_A_OFF, 12),        // S_ndoor
            (GLYPH_CMAP_A_OFF + 18, 30),   // S_brdnstair
            (GLYPH_ALTAR_OFF, 33),         // S_altar
            (GLYPH_ALTAR_OFF + 4, 33),
            (GLYPH_CMAP_B_OFF, 34),                 // S_grave
            (GLYPH_CMAP_B_OFF + 38, 72),            // S_trapped_door
            (GLYPH_ZAP_OFF, 74),                    // S_vbeam
            (GLYPH_ZAP_OFF + 4 * 5 + 2, 76),        // S_lslant of beam type 5
            (GLYPH_ZAP_OFF + 31, 77),               // S_rslant of the last type
            (GLYPH_CMAP_C_OFF, 78),                 // S_digbeam
            (GLYPH_CMAP_C_OFF + 9, 87),             // S_goodpos
            (GLYPH_SWALLOW_OFF, 88),                // S_sw_tl
            (GLYPH_SWALLOW_OFF + (5 << 3) + 6, 94), // S_sw_bc
            (GLYPH_EXPLODE_OFF + 4, 100),           // S_expl_mc
            (GLYPH_EXPLODE_FROSTY_OFF + 8, 104),    // S_expl_br
            (GLYPH_WARNING_OFF, MAXPCHARS),
            (GLYPH_MON_OFF, MAXPCHARS),
            (GLYPH_OBJ_OFF, MAXPCHARS),
        ];
        for (glyph, symbol) in cases {
            assert_eq!(glyph_map_symbol(glyph), symbol, "glyph {glyph}");
        }
    }

    /// C's zapdir_to_glyph() in display.c: a vertical beam is 0, horizontal
    /// 1, the diagonal with dx == dy 2 (which also catches dx = dy = 0) and
    /// the other diagonal 3, in sets of four per beam type.
    #[test]
    fn zap_glyphs_pick_the_beam_by_direction() {
        let cases = [
            (0, 1, 0, 0),
            (0, -1, 0, 0),
            (1, 0, 0, 1),
            (-1, 0, 3, 13),
            (1, 1, 0, 2),
            (-1, -1, 7, 30),
            (0, 0, 0, 2),
            (1, -1, 0, 3),
            (-1, 1, 2, 11),
        ];
        for (dx, dy, beam, offset) in cases {
            assert_eq!(
                zap_direction_glyph(dx, dy, beam),
                GLYPH_ZAP_OFF + offset,
                "({dx}, {dy}) beam {beam}"
            );
        }
    }

    /// C's cmap_to_type() in mkroom.c: the terrain a mimic's furniture symbol
    /// stands for; doors of every kind are DOOR, lit and dark forms share a
    /// terrain, and symbols that are not terrain are stone.
    #[test]
    fn mimicked_furniture_symbols_stand_for_terrain() {
        let cases = [
            (S_stone, Terrain::Stone),
            (S_vwall, Terrain::VerticalWall),
            (S_trwall, Terrain::TRightWall),
            (S_ndoor, Terrain::Door),
            (S_hcdoor, Terrain::Door),
            (S_darkroom, Terrain::Room),
            (S_litcorr, Terrain::Corridor),
            (S_dnstair, Terrain::Stairs),
            (S_upladder, Terrain::Ladder),
            (S_brupstair, Terrain::Stone), // branch stairs are not listed
            (S_engroom, Terrain::Stone),
            (S_hodbridge, Terrain::DrawbridgeDown),
            (S_vcdbridge, Terrain::DrawbridgeWall),
            (S_water, Terrain::Water),
            (S_lavawall, Terrain::LavaWall),
            (S_arrow_trap, Terrain::Stone),
            (MAXPCHARS, Terrain::Stone),
        ];
        for (symbol, terrain) in cases {
            assert_eq!(map_symbol_terrain(symbol), terrain, "symbol {symbol}");
        }
    }
}

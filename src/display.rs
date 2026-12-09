//! What the hero sees drawn on the map (`display.c`), as far as the first
//! screen of a new game needs: the hero's memory of each position, the
//! glyph buffer, `newsym()` for what the hero sees or remembers, and the
//! redraw (`docrt()`) and flush (`flush_screen()`) that send glyphs to the
//! window port. Hallucination, the Rogue level, swallowing, being
//! underwater, warnings, detected monsters and gas clouds panic until
//! Phase 6.2 ports them.

use crate::game::{Game, MonsterId, ObjectId};
use crate::level::{COLNO, Coord, ROWNO, Terrain};
use crate::obj::OBJ_FLOOR;
use crate::tables::GLYPH_TTYCHAR;
use crate::tables::ids::*;
use crate::vision::{SV0, SV1, SV2, SV3, SV4, SV5, SV6, SV7};

/// C `NO_GLYPH`.
pub const NO_GLYPH: i32 = MAX_GLYPH;
/// C `GLYPH_UNEXPLORED`, `GLYPH_INVISIBLE`.
pub const GLYPH_UNEXPLORED: i32 = GLYPH_UNEXPLORED_OFF;
pub const GLYPH_INVISIBLE: i32 = GLYPH_INVIS_OFF;

/// C `MAXTCHARS` (`sym.h`): the number of trap symbols.
const MAXTCHARS: u32 = TRAPNUM as u32 - 1;

/// C `PHYSICALLY_SEEN`, `DETECTED` (`display.c`).
const PHYSICALLY_SEEN: i32 = 0x1;
const DETECTED: i32 = 0x2;

/// C `M_AP_*` (`monst.h`).
const M_AP_NOTHING: u8 = 0;
const M_AP_FURNITURE: u8 = 1;
const M_AP_OBJECT: u8 = 2;
const M_AP_MONSTER: u8 = 3;

/// C `WM_MASK` and the wall modes (`rm.h`).
const WM_MASK: u8 = 0x07;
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

/// C `D_BROKEN`, `D_ISOPEN` (`rm.h`) and `LA_DOWN`.
const D_BROKEN: u8 = 0x01;
const D_ISOPEN: u8 = 0x02;

/// C `AM_*` (`align.h`) and `altar_types`.
const AM_MASK: u8 = 0x07;
const AM_CHAOTIC: u8 = 0x01;
const AM_NEUTRAL: u8 = 0x02;
const AM_LAWFUL: u8 = 0x04;
const AM_SANCTUM: u8 = 0x10;

/// C `wall_matrix[][]` (`display.c`), rows `T_d`, `T_l`, `T_u`, `T_r`.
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

/// C `cross_matrix[][]`, rows `C_bl`, `C_tl`, `C_tr`, `C_br`.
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

/// One entry of the glyph buffer: what the map window shows at a
/// position, and whether it changed since the last flush. The original C
/// type is `gbuf_entry`; C keeps the whole `glyph_info`, of which the
/// character and the hero flag are what can differ for one glyph.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbufEntry {
    pub glyph: i32,
    pub ttychar: u8,
    pub hero: bool,
    pub gnew: bool,
}

/// C `gg.gbuf`, `gg.gbuf_start`, `gg.gbuf_stop`.
#[derive(Clone, Debug)]
pub struct GlyphBuffer {
    pub rows: [[GbufEntry; COLNO]; ROWNO],
    pub start: [i16; ROWNO],
    pub stop: [i16; ROWNO],
}

impl Default for GlyphBuffer {
    fn default() -> Self {
        let nul = GbufEntry {
            glyph: GLYPH_UNEXPLORED,
            ttychar: b' ',
            hero: false,
            gnew: false,
        };
        Self {
            rows: [[nul; COLNO]; ROWNO],
            start: [0; ROWNO],
            stop: [COLNO as i16 - 1; ROWNO],
        }
    }
}

/// Whether `glyph` shows a monster (C `glyph_is_monster()`): ordinary,
/// pet, detected or ridden.
fn glyph_is_monster(glyph: i32) -> bool {
    (GLYPH_MON_OFF..GLYPH_INVIS_OFF).contains(&glyph)
        || (GLYPH_DETECT_OFF..GLYPH_BODY_OFF).contains(&glyph)
        || (GLYPH_RIDDEN_OFF..GLYPH_OBJ_OFF).contains(&glyph)
}

/// C `glyph_is_generic_object()`: an object class's generic glyph, on its
/// own or on top of a pile.
fn glyph_is_generic_object(glyph: i32) -> bool {
    let first = i32::from(FIRST_OBJECT);
    (glyph > GLYPH_OBJ_OFF && glyph < GLYPH_OBJ_OFF + first - 1)
        || (glyph > GLYPH_OBJ_PILETOP_OFF && glyph < GLYPH_OBJ_PILETOP_OFF + first - 1)
}

/// C `monnum_to_glyph()` and `petnum_to_glyph()`.
fn monnum_to_glyph(mnum: i16, female: bool) -> i32 {
    i32::from(mnum)
        + if female {
            GLYPH_MON_FEM_OFF
        } else {
            GLYPH_MON_MALE_OFF
        }
}

fn petnum_to_glyph(mnum: i16, female: bool) -> i32 {
    i32::from(mnum)
        + if female {
            GLYPH_PET_FEM_OFF
        } else {
            GLYPH_PET_MALE_OFF
        }
}

impl Game {
    /// C `Hallucination`.
    pub fn hallucination(&self) -> bool {
        let h = self.hero.uprops[HALLUC];
        let r = self.hero.uprops[HALLUC_RES];
        h.intrinsic != 0 && r.intrinsic == 0 && r.extrinsic == 0
    }

    /// The glyph of map symbol `idx` (`S_*`) on the hero's level: the walls
    /// differ by dungeon.
    /// C: display.h:cmap_to_glyph()
    pub fn cmap_to_glyph(&self, idx: u32) -> i32 {
        let uz = self.hero.level;
        if idx == S_stone {
            GLYPH_CMAP_STONE_OFF
        } else if idx <= S_trwall {
            let base = if self.topology.in_mines(uz) {
                GLYPH_CMAP_MINES_OFF
            } else if self.topology.in_hell(uz) {
                GLYPH_CMAP_GEH_OFF
            } else if self.topology.is_named(uz, "knox") {
                GLYPH_CMAP_KNOX_OFF
            } else if self.topology.in_sokoban(uz) {
                GLYPH_CMAP_SOKO_OFF
            } else {
                GLYPH_CMAP_MAIN_OFF
            };
            (idx - S_vwall) as i32 + base
        } else if idx < S_altar {
            (idx - S_ndoor) as i32 + GLYPH_CMAP_A_OFF
        } else if idx == S_altar {
            altar_to_glyph(AM_NEUTRAL)
        } else if idx < S_arrow_trap + MAXTCHARS {
            (idx - S_grave) as i32 + GLYPH_CMAP_B_OFF
        } else if idx <= S_goodpos {
            (idx - S_digbeam) as i32 + GLYPH_CMAP_C_OFF
        } else {
            NO_GLYPH
        }
    }

    /// The glyph of the terrain at (`x`, `y`), as the hero sees it.
    /// C: display.c:back_to_glyph()
    pub fn back_to_glyph(&self, x: i16, y: i16) -> i32 {
        let pos = Coord { x, y };
        let cell = *self.level.cell(pos).expect("on the map");
        let seenv = self.level.seenv(pos);
        let flags = cell.doormask;
        let idx = match cell.terrain {
            Terrain::SecretCorridor | Terrain::Stone => {
                if self.level.arboreal {
                    S_tree
                } else {
                    S_stone
                }
            }
            Terrain::Room => S_room,
            Terrain::Corridor => {
                if self.level.waslit(pos) || self.flags.lit_corridor {
                    S_litcorr
                } else {
                    S_corr
                }
            }
            Terrain::SecretDoor if cell.candig => S_tree,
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
                if seenv != 0 {
                    wall_angle(&cell, seenv)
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
                let sway = self.level.stairs.iter().find(|s| s.position == pos);
                let known_branch = sway.is_some_and(|s| {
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
            Terrain::DrawbridgeUp => match flags & 0x18 {
                // C DB_UNDER: DB_MOAT, DB_LAVA, DB_ICE, DB_FLOOR
                0x00 => S_pool,
                0x08 => S_lava,
                0x10 => S_ice,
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
        self.cmap_to_glyph(idx)
    }

    /// C `hero_glyph`.
    fn hero_glyph(&self) -> i32 {
        let mnum = if self.upolyd() || !self.flags.showrace {
            self.hero.umonnum
        } else {
            self.urace.mnum
        };
        assert!(
            !self.upolyd(),
            "a polymorphed hero's gender is not ported yet"
        );
        monnum_to_glyph(mnum, self.flags.female)
    }

    /// Whether floor object `obj` is on top of a pile (C
    /// `obj_is_piletop()`).
    fn obj_is_piletop(&self, obj: ObjectId) -> bool {
        let o = self.objs.get(obj);
        if o.where_ != OBJ_FLOOR {
            return false;
        }
        let top = self.level.obj_at[o.ox as usize * ROWNO + o.oy as usize]
            .expect("a floor object is on the floor");
        match self.objs.get(top).nexthere {
            Some(next) => o.otyp != BOULDER || self.objs.get(next).otyp == BOULDER,
            None => false,
        }
    }

    /// The glyph object `obj` shows as.
    /// C: display.h:obj_to_glyph()
    pub(crate) fn obj_to_glyph(&self, obj: ObjectId) -> i32 {
        let o = self.objs.get(obj);
        let piletop = self.obj_is_piletop(obj);
        if o.otyp == STATUE {
            assert!(
                !self.hallucination(),
                "hallucinated statues are not ported yet"
            );
            const CORPSTAT_GENDER: i8 = 0x03;
            const CORPSTAT_FEMALE: i8 = 0x01;
            let female = o.spe & CORPSTAT_GENDER == CORPSTAT_FEMALE;
            let base = match (female, piletop) {
                (true, true) => GLYPH_STATUE_FEM_PILETOP_OFF,
                (true, false) => GLYPH_STATUE_FEM_OFF,
                (false, true) => GLYPH_STATUE_MALE_PILETOP_OFF,
                (false, false) => GLYPH_STATUE_MALE_OFF,
            };
            return o.corpsenm + base;
        }
        assert!(
            !self.hallucination(),
            "hallucinated objects are not ported yet"
        );
        if o.otyp == CORPSE {
            return o.corpsenm
                + if piletop {
                    GLYPH_BODY_PILETOP_OFF
                } else {
                    GLYPH_BODY_OFF
                };
        }
        let generic = !o.dknown
            && (o.oclass == POTION_CLASS
                || (FIRST_REAL_GEM..=LAST_GLASS_GEM).contains(&o.otyp)
                || (FIRST_SPELL..=LAST_SPELL).contains(&o.otyp));
        let base = if piletop {
            GLYPH_OBJ_PILETOP_OFF
        } else {
            GLYPH_OBJ_OFF
        };
        if generic {
            i32::from(o.oclass) + base
        } else {
            i32::from(o.otyp) + base
        }
    }

    /// Remembers and maybe shows the terrain at (`x`, `y`).
    /// C: display.c:map_background()
    fn map_background(&mut self, x: i16, y: i16, show: bool) {
        let glyph = self.back_to_glyph(x, y);
        self.remember_glyph(x, y, glyph);
        if show {
            self.show_glyph(x, y, glyph);
        }
    }

    /// C `svl.level.flags.hero_memory`: always on but for the endgame's
    /// Plane of Water and some special levels.
    fn remember_glyph(&mut self, x: i16, y: i16, glyph: i32) {
        if self.level.hero_memory {
            self.level.memory[crate::level::cell_index(x, y)].glyph = glyph;
        }
    }

    /// C: display.c:map_trap()
    fn map_trap(&mut self, trap: usize, show: bool) {
        let t = &self.level.traps[trap];
        let (x, y) = (t.position.x, t.position.y);
        let glyph = self.cmap_to_glyph(S_arrow_trap + u32::from(t.ttyp) - 1);
        self.remember_glyph(x, y, glyph);
        if show {
            self.show_glyph(x, y, glyph);
        }
    }

    /// Remembers and maybe shows object `obj`, which the hero looks at
    /// closely if it is near and still unidentified by appearance.
    /// C: display.c:map_object()
    fn map_object(&mut self, obj: ObjectId, show: bool) {
        let (x, y) = {
            let o = self.objs.get(obj);
            (o.ox, o.oy)
        };
        let mut glyph = self.obj_to_glyph(obj);
        if glyph_is_generic_object(glyph) && self.vision.cansee(x, y) && !self.hallucination() {
            let r = if self.hero.xray_range > 2 {
                self.hero.xray_range
            } else {
                2
            };
            let neardist = (r * r) * 2 - r;
            if self.distu(x, y) <= neardist {
                self.observe_object(obj);
                glyph = self.obj_to_glyph(obj);
            }
        }
        self.remember_glyph(x, y, glyph);
        if show {
            self.show_glyph(x, y, glyph);
        }
    }

    /// C: display.c:map_engraving()
    fn map_engraving(&mut self, engraving: usize, show: bool) {
        let ep = &self.level.engravings[engraving];
        let (x, y) = (ep.x, ep.y);
        let typ = self.level.cell(Coord { x, y }).expect("on the map").terrain;
        let sym = if typ == Terrain::Corridor {
            S_engrcorr
        } else {
            S_engroom
        };
        let glyph = self.cmap_to_glyph(sym);
        self.remember_glyph(x, y, glyph);
        if show {
            self.show_glyph(x, y, glyph);
        }
    }

    /// C `distu(x, y)`: the squared distance from the hero.
    pub fn distu(&self, x: i16, y: i16) -> i32 {
        let dx = i32::from(self.hero.position.x - x);
        let dy = i32::from(self.hero.position.y - y);
        dx * dx + dy * dy
    }

    /// C `covers_objects()`, `covers_traps()`.
    fn covers_objects(&self, x: i16, y: i16) -> bool {
        let typ = self.level.cell(Coord { x, y }).expect("on the map").terrain;
        self.is_pool(x, y) || typ == Terrain::LavaPool || typ == Terrain::LavaWall
    }

    /// Remembers (and with `show`, shows) the top thing at (`x`, `y`): an
    /// object, a seen trap, a revealed engraving, else the terrain.
    /// C: display.c:map_location()
    pub fn map_location(&mut self, x: i16, y: i16, show: bool) {
        let obj = self.level.obj_at[x as usize * ROWNO + y as usize];
        let trap = self
            .level
            .traps
            .iter()
            .position(|t| t.position == Coord { x, y });
        let typ = self.level.cell(Coord { x, y }).expect("on the map").terrain;
        let shows_engravings = matches!(typ, Terrain::Corridor | Terrain::Ice | Terrain::Room);
        if let Some(obj) = obj
            && !self.covers_objects(x, y)
        {
            self.map_object(obj, show);
        } else if let Some(t) = trap
            && self.level.traps[t].seen
            && !self.covers_objects(x, y)
        {
            self.map_trap(t, show);
        } else if let Some(e) = self.engr_at(x, y).filter(|_| shows_engravings)
            && self.level.engravings[e].erevealed
            && !self.covers_objects(x, y)
        {
            self.map_engraving(e, show);
        } else {
            self.map_background(x, y, show);
        }
        self.update_lastseentyp(x, y);
        if show
            && !self.blind()
            && let Some(r) = self.visible_region_at(x, y)
        {
            // C: region.c:show_region()
            let glyph = self.level.regions[r].glyph;
            self.show_glyph(x, y, glyph);
        }
    }

    /// Records the terrain the hero last saw at (`x`, `y`).
    /// C: dungeon.c:update_lastseentyp()
    fn update_lastseentyp(&mut self, x: i16, y: i16) {
        let cell = *self.level.cell(Coord { x, y }).expect("on the map");
        assert!(
            cell.terrain != Terrain::DrawbridgeUp,
            "db_under_typ() is not ported yet"
        );
        if let Some(m) = self.m_at(x, y) {
            assert!(
                self.monsts.get(m).m_ap_type != M_AP_FURNITURE,
                "cmap_to_type() for mimics is not ported yet"
            );
        }
        self.level.memory[crate::level::cell_index(x, y)].lastseentyp = cell.terrain;
    }

    /// The visible gas cloud at (`x`, `y`), if any.
    /// C: region.c:visible_region_at()
    pub fn visible_region_at(&self, x: i16, y: i16) -> Option<usize> {
        self.level
            .regions
            .iter()
            .position(|r| r.visible && r.ttl != -2 && r.contains(x, y))
    }

    /// Puts `glyph` in the glyph buffer at (`x`, `y`), marking it changed
    /// if it differs from what is there.
    /// C: display.c:show_glyph()
    pub fn show_glyph(&mut self, x: i16, y: i16, glyph: i32) {
        if self.in_mklev {
            return;
        }
        if !crate::teleport::isok(x, y) {
            assert!(x == 0, "show_glyph: bad pos <{x},{y}> with glyph {glyph}");
            return;
        }
        assert!(
            (0..MAX_GLYPH).contains(&glyph),
            "show_glyph: bad glyph {glyph} at <{x},{y}>"
        );
        // C: display.c:map_glyphinfo(), with the default symbols.
        let ttychar = GLYPH_TTYCHAR[glyph as usize];
        let hero = self.u_at(x, y) && glyph_is_monster(glyph);
        let entry = &mut self.gbuf.rows[y as usize][x as usize];
        if entry.glyph != glyph || entry.ttychar != ttychar || entry.hero != hero {
            *entry = GbufEntry {
                glyph,
                ttychar,
                hero,
                gnew: true,
            };
            let g = &mut self.gbuf;
            if g.start[y as usize] > x {
                g.start[y as usize] = x;
            }
            if g.stop[y as usize] < x {
                g.stop[y as usize] = x;
            }
        }
    }

    /// Redraws map position (`x`, `y`) from what the hero sees or
    /// remembers there.
    /// C: display.c:newsym()
    pub fn newsym(&mut self, x: i16, y: i16) {
        if self.in_mklev {
            return;
        }
        assert!(crate::teleport::isok(x, y), "newsym: <{x},{y}>");
        let pos = Coord { x, y };
        if self.vision.cansee(x, y) {
            let reg = self.visible_region_at(x, y);
            let lit = self.level.cell(pos).expect("on the map").lit;
            self.level.set_waslit(pos, lit);
            let mon = self.m_at(x, y);
            let worm_tail = mon.is_some_and(|m| {
                let mm = self.monsts.get(m);
                x != mm.mx || y != mm.my
            });
            if let Some(e) = self.engr_at(x, y) {
                self.level.engravings[e].erevealed = true;
            }
            if let Some(r) = reg {
                let typ = self.level.cell(pos).expect("on the map").terrain;
                let visible = self.level.regions[r].visible;
                if (typ >= Terrain::Door || (visible && (self.is_pool(x, y) || self.is_lava(x, y))))
                    && !self.mon_overrides_region(mon, x, y)
                {
                    // C: region.c:show_region()
                    let glyph = self.level.regions[r].glyph;
                    self.show_glyph(x, y, glyph);
                    return;
                }
            }
            if self.u_at(x, y) {
                let see_self = self.canspotself();
                self.map_location(x, y, !see_self);
                if see_self {
                    self.display_self();
                }
            } else {
                let see_it = mon.is_some_and(|m| {
                    self.mon_visible(m)
                        || (!worm_tail && (self.tp_sensemon(m) || self.match_warn_of_mon(m)))
                });
                if let Some(m) = mon
                    && (see_it || (!worm_tail && self.detect_monsters()))
                {
                    assert!(
                        !self.monsts.get(m).mtrapped,
                        "a trapped monster's trap display is not ported yet"
                    );
                    self.map_location(x, y, false);
                    let sight = if see_it { PHYSICALLY_SEEN } else { DETECTED };
                    self.display_monster(x, y, m, sight, worm_tail);
                } else if mon.is_some_and(|m| !worm_tail && self.mon_warning(m)) {
                    panic!("display_warning() is not ported yet");
                } else if self.level.memory[crate::level::cell_index(x, y)].glyph == GLYPH_INVISIBLE
                {
                    panic!("map_invisible() is not ported yet");
                } else {
                    self.map_location(x, y, true);
                }
            }
        } else if self.u_at(x, y) {
            let (ux, uy) = (self.hero.position.x, self.hero.position.y);
            self.feel_location(ux, uy);
            if self.canspotself() {
                self.display_self();
            }
        } else if let Some(m) = self.m_at(x, y)
            && {
                let tail = {
                    let mm = self.monsts.get(m);
                    x != mm.mx || y != mm.my
                };
                self.tp_sensemon(m)
                    || self.match_warn_of_mon(m)
                    || (self.see_with_infrared(m) && self.mon_visible(m))
                    || (self.detect_monsters() && !tail)
            }
        {
            let tail = {
                let mm = self.monsts.get(m);
                x != mm.mx || y != mm.my
            };
            let see_it = self.tp_sensemon(m)
                || self.match_warn_of_mon(m)
                || (self.see_with_infrared(m) && self.mon_visible(m));
            self.display_monster(x, y, m, if see_it { 0 } else { DETECTED }, tail);
        } else if self
            .m_at(x, y)
            .is_some_and(|m| self.mon_warning(m) && x == self.monsts.get(m).mx)
        {
            panic!("display_warning() is not ported yet");
        } else {
            assert!(
                !self.topology.is_named(self.hero.level, "rogue"),
                "the Rogue level's display is not ported yet"
            );
            let idx = crate::level::cell_index(x, y);
            let glyph = self.level.memory[idx].glyph;
            let typ = self.level.cell(pos).expect("on the map").terrain;
            if !self.level.waslit(pos) || (self.flags.dark_room && self.iflags.wc_color) {
                if glyph == self.cmap_to_glyph(S_litcorr) && typ == Terrain::Corridor {
                    let g = self.cmap_to_glyph(S_corr);
                    self.level.memory[idx].glyph = g;
                    self.show_glyph(x, y, g);
                } else if glyph == self.cmap_to_glyph(S_room) && typ == Terrain::Room {
                    let g = self.cmap_to_glyph(S_darkroom);
                    self.level.memory[idx].glyph = g;
                    self.show_glyph(x, y, g);
                } else {
                    self.show_glyph(x, y, glyph);
                }
            } else {
                self.show_glyph(x, y, glyph);
            }
        }
    }

    /// Updates the hero's memory of (`x`, `y`) by touch, as when the hero
    /// cannot see it. Feeling from above the floor (levitating) is Phase
    /// 6.2; it panics until then.
    /// C: display.c:feel_location()
    /// C: display.c:set_seenv()
    pub fn feel_location(&mut self, x: i16, y: i16) {
        if self.in_mklev || !crate::teleport::isok(x, y) {
            return;
        }
        let idx = crate::level::cell_index(x, y);
        if self.level.memory[idx].glyph == GLYPH_INVISIBLE && self.m_at(x, y).is_some() {
            return;
        }
        let (ux, uy) = (self.hero.position.x, self.hero.position.y);
        let dx = (x - ux).signum();
        let dy = (uy - y).signum();
        let sv = crate::vision::SEENV_MATRIX[(dy + 1) as usize][(dx + 1) as usize];
        let pos = Coord { x, y };
        let seenv = self.level.seenv(pos);
        self.level.set_seenv(pos, seenv | sv);
        let lev = self.hero.uprops[LEVITATION];
        let levitating = (lev.intrinsic != 0 || lev.extrinsic != 0) && lev.blocked == 0;
        assert!(
            !levitating,
            "feeling the floor while levitating is not ported yet"
        );
        if let Some(e) = self.engr_at(x, y) {
            let kind = self.level.engravings[e].kind;
            use crate::engrave::{BURN, ENGRAVE, HEADSTONE};
            if kind == ENGRAVE || kind == HEADSTONE || kind == BURN {
                self.level.engravings[e].erevealed = true;
            }
        }
        self.map_location(x, y, true);
        let cell = *self.level.cell(pos).expect("on the map");
        let glyph = self.level.memory[idx].glyph;
        let waslit = self.level.waslit(pos);
        if cell.terrain == Terrain::Room
            && glyph == self.cmap_to_glyph(S_room)
            && (!waslit || (self.flags.dark_room && self.iflags.wc_color))
        {
            let sym = if self.flags.dark_room {
                S_darkroom
            } else {
                S_stone
            };
            let g = self.cmap_to_glyph(sym);
            self.level.memory[idx].glyph = g;
            self.show_glyph(x, y, g);
        } else if cell.terrain == Terrain::Corridor
            && glyph == self.cmap_to_glyph(S_litcorr)
            && !waslit
        {
            let g = self.cmap_to_glyph(S_corr);
            self.level.memory[idx].glyph = g;
            self.show_glyph(x, y, g);
        }
        if !self.u_at(x, y)
            && let Some(m) = self.m_at(x, y)
            && (self.detect_monsters() || self.tp_sensemon(m) || self.match_warn_of_mon(m))
        {
            let sight = if self.tp_sensemon(m) || self.match_warn_of_mon(m) {
                PHYSICALLY_SEEN
            } else {
                DETECTED
            };
            let tail = {
                let mm = self.monsts.get(m);
                x != mm.mx || y != mm.my
            };
            self.display_monster(x, y, m, sight, tail);
        }
    }

    /// Whether monster `mon` (or a remembered unseen one) shows through a
    /// gas cloud at (`mx`, `my`).
    /// C: display.c:mon_overrides_region()
    fn mon_overrides_region(&self, mon: Option<MonsterId>, mx: i16, my: i16) -> bool {
        if let Some(m) = mon {
            let mm = self.monsts.get(m);
            let sensed = self.tp_sensemon(m) || self.match_warn_of_mon(m) || self.detect_monsters();
            if mx == mm.mx && my == mm.my && (sensed || self.mon_warning(m)) {
                return true;
            }
            let r = self.hero.xray_range.max(1);
            if !self.blind()
                && self.mon_visible(m)
                && mm.m_ap_type != M_AP_FURNITURE
                && mm.m_ap_type != M_AP_OBJECT
                && self.distu(mx, my) <= r * (r + 1)
            {
                return true;
            }
        }
        self.level.memory[crate::level::cell_index(mx, my)].glyph == GLYPH_INVISIBLE
    }

    /// C `display_self()`: the hero as themselves (C also handles a hero
    /// mimicking something and riding, which a new hero cannot).
    fn display_self(&mut self) {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let glyph = self.hero_glyph();
        self.show_glyph(x, y, glyph);
    }

    /// C `canspotself()`.
    pub(crate) fn canspotself(&self) -> bool {
        let p = &self.hero.uprops;
        let invis = (p[INVIS].intrinsic != 0 || p[INVIS].extrinsic != 0) && p[INVIS].blocked == 0;
        let invisible = invis && !self.see_invisible();
        let canseeself = self.blind() || !invisible;
        let senseself = p[TELEPAT].extrinsic != 0 || self.detect_monsters();
        canseeself || senseself
    }

    /// C `Detect_monsters`.
    fn detect_monsters(&self) -> bool {
        let p = self.hero.uprops[DETECT_MONSTERS];
        p.intrinsic != 0 || p.extrinsic != 0
    }

    /// C `mon_visible()`: not invisible to the hero, hiding or buried.
    fn mon_visible(&self, mon: MonsterId) -> bool {
        let m = self.monsts.get(mon);
        (!m.minvis || self.see_invisible()) && !m.mundetected && !m.mburied
    }

    /// C `see_with_infrared()`.
    fn see_with_infrared(&self, mon: MonsterId) -> bool {
        let p = self.hero.uprops[INFRAVISION];
        let m = self.monsts.get(mon);
        !self.blind()
            && (p.intrinsic != 0 || p.extrinsic != 0)
            && self.monsters[m.data as usize].flags3 & M3_INFRAVISIBLE != 0
            && self.vision.couldsee(m.mx, m.my)
    }

    /// C `tp_sensemon()`: telepathy senses the monster.
    fn tp_sensemon(&self, mon: MonsterId) -> bool {
        let m = self.monsts.get(mon);
        let p = self.hero.uprops[TELEPAT];
        let mindless = self.monsters[m.data as usize].mindless();
        let d = self.distu(m.mx, m.my);
        !mindless
            && ((self.blind() && (p.intrinsic != 0 || p.extrinsic != 0))
                || (p.extrinsic != 0 && d <= self.hero.unblind_telepat_range))
    }

    /// C `MATCH_WARN_OF_MON()`.
    fn match_warn_of_mon(&self, mon: MonsterId) -> bool {
        let p = self.hero.uprops[WARN_OF_MON];
        if p.intrinsic == 0 && p.extrinsic == 0 {
            return false;
        }
        let data = self.monsts.get(mon).data;
        let flags2 = self.monsters[data as usize].flags2;
        let w = &self.context.warntype;
        w.obj & flags2 != 0 || w.polyd & flags2 != 0 || w.species == Some(data as usize)
    }

    /// C `mon_warning()`.
    fn mon_warning(&self, mon: MonsterId) -> bool {
        let p = self.hero.uprops[WARNING];
        let m = self.monsts.get(mon);
        (p.intrinsic != 0 || p.extrinsic != 0)
            && !m.mpeaceful
            && self.distu(m.mx, m.my) < 100
            && i32::from(m.m_lev) / 4 >= self.context.warnlevel
    }

    /// Shows monster `mon` at (`x`, `y`), or what a mimic poses as.
    /// C: display.c:display_monster()
    fn display_monster(
        &mut self,
        x: i16,
        y: i16,
        mon: MonsterId,
        sightflags: i32,
        worm_tail: bool,
    ) {
        let m = self.monsts.get(mon).clone();
        let mon_mimic = m.m_ap_type != M_AP_NOTHING;
        let p = self.hero.uprops[PROT_FROM_SHAPE_CHANGERS];
        let sensed = mon_mimic
            && (p.intrinsic != 0
                || p.extrinsic != 0
                || self.tp_sensemon(mon)
                || self.match_warn_of_mon(mon)
                || self.detect_monsters());
        if mon_mimic && sightflags == PHYSICALLY_SEEN {
            match m.m_ap_type {
                M_AP_FURNITURE => {
                    let glyph = self.cmap_to_glyph(m.mappearance);
                    self.level.memory[crate::level::cell_index(x, y)].glyph = glyph;
                    if !sensed {
                        self.show_glyph(x, y, glyph);
                        panic!("cmap_to_type() for mimics is not ported yet");
                    }
                }
                M_AP_OBJECT => panic!("a mimic posing as an object is not ported yet"),
                M_AP_MONSTER => {
                    assert!(!self.hallucination(), "hallucination is not ported yet");
                    self.show_glyph(x, y, monnum_to_glyph(m.mappearance as i16, m.female));
                }
                _ => panic!("display_monster: bad m_ap_type value {}", m.m_ap_type),
            }
        }
        if !mon_mimic || sensed {
            assert!(!self.hallucination(), "hallucination is not ported yet");
            let mndx = self.monsters[m.data as usize].monsndx();
            let num = if m.mtame != 0 {
                if worm_tail {
                    petnum_to_glyph(PM_LONG_WORM_TAIL, m.female)
                } else {
                    petnum_to_glyph(mndx, m.female)
                }
            } else if sightflags == DETECTED {
                panic!("detected monsters' display is not ported yet");
            } else if worm_tail {
                monnum_to_glyph(PM_LONG_WORM_TAIL, m.female)
            } else {
                monnum_to_glyph(mndx, m.female)
            };
            // C: display.c:show_mon_or_warn(), without warnings.
            self.show_glyph(x, y, num);
            self.monsts.get_mut(mon).meverseen = true;
        }
    }

    /// Redraws every monster, then the hero.
    /// C: display.c:see_monsters()
    pub fn see_monsters(&mut self) {
        if self.defer_see_monsters {
            return;
        }
        let mut mon = self.level.monlist;
        while let Some(m) = mon {
            let mm = self.monsts.get(m);
            mon = mm.nmon;
            if mm.mhp < 1 {
                continue;
            }
            assert!(mm.mstate & 0x8 == 0, "arriving monsters are not ported yet");
            let (x, y, worm) = (mm.mx, mm.my, mm.wormno);
            self.newsym(x, y);
            assert!(worm == 0, "see_wsegs() is not ported yet");
        }
        let (ux, uy) = (self.hero.position.x, self.hero.position.y);
        self.newsym(ux, uy);
    }

    /// Resets the glyph buffer to unexplored everywhere.
    /// C: display.c:clear_glyph_buffer()
    pub fn clear_glyph_buffer(&mut self) {
        let nul = GbufEntry {
            glyph: GLYPH_UNEXPLORED,
            ttychar: GLYPH_TTYCHAR[GLYPH_UNEXPLORED as usize],
            hero: false,
            // C marks it changed only if unexplored does not look blank.
            gnew: GLYPH_TTYCHAR[GLYPH_UNEXPLORED as usize] != b' ',
        };
        let g = &mut self.gbuf;
        g.rows = [[nul; COLNO]; ROWNO];
        g.start = [1; ROWNO];
        g.stop = [COLNO as i16 - 1; ROWNO];
    }

    /// Clears the screen and the glyph buffer.
    /// C: display.c:cls()
    fn cls(&mut self) {
        let win_message = self.windows.message;
        self.window.display_window(win_message, false);
        self.disp.botlx = true;
        let win_map = self.windows.map;
        self.window.clear_window(win_map);
        self.clear_glyph_buffer();
    }

    /// Redraws the whole map from memory, then what the hero now sees.
    /// C: display.c:docrt()
    /// C: display.c:docrt_flags()
    pub fn docrt(&mut self) {
        if self.hero.position.x == 0 || self.program_state.in_docrt {
            return;
        }
        self.program_state.in_docrt = true;
        self.vision_recalc(2);
        self.cls();
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let glyph = self.level.memory[crate::level::cell_index(x, y)].glyph;
                self.show_glyph(x, y, glyph);
            }
        }
        self.vision_recalc(0);
        self.see_monsters();
        // C: update_inventory() does nothing without perm_invent.
        self.disp.botlx = true;
        self.program_state.in_docrt = false;
    }

    /// Sends the changed glyphs to the map window, row by row, then puts
    /// the cursor on the hero (with `cursor_on_u`), after redrawing the
    /// status lines if they changed.
    /// C: display.c:flush_screen()
    pub fn flush_screen(&mut self, cursor_on_u: bool) {
        if self.in_mklev || self.flushing {
            return;
        }
        self.flushing = true;
        if self.disp.botl || self.disp.botlx {
            self.bot();
        } else {
            assert!(!self.disp.time_botl, "timebot() is not ported yet");
        }
        let win_map = self.windows.map;
        for y in 0..ROWNO {
            let (start, stop) = (self.gbuf.start[y], self.gbuf.stop[y]);
            let mut x = start;
            while x <= stop {
                let entry = &mut self.gbuf.rows[y][x as usize];
                if entry.gnew {
                    entry.gnew = false;
                    let (glyph, ttychar) = (entry.glyph, entry.ttychar);
                    self.window
                        .print_glyph(win_map, x, y as i16, glyph, ttychar);
                }
                x += 1;
            }
        }
        // C: display.c:reset_glyph_bbox()
        self.gbuf.start = [COLNO as i16 - 1; ROWNO];
        self.gbuf.stop = [0; ROWNO];
        if cursor_on_u {
            let (ux, uy) = (self.hero.position.x, self.hero.position.y);
            self.window.curs(win_map, ux, uy);
        }
        self.window.display_window(win_map, false);
        self.flushing = false;
    }
}

/// C `altar_to_glyph()`.
fn altar_to_glyph(amsk: u8) -> i32 {
    // C enum altar_types: unaligned, chaotic, neutral, lawful, other.
    let offset = if amsk & AM_SANCTUM == AM_SANCTUM {
        4
    } else {
        match amsk & AM_MASK {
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
fn wall_angle(cell: &crate::level::Cell, seenv: u8) -> u32 {
    let only = |sv: u8, bits: u8| sv & bits != 0 && sv & !bits == 0;
    let mode = cell.doormask & WM_MASK;
    let mut seenv = seenv;
    match cell.terrain {
        Terrain::TUpWall | Terrain::TLeftWall | Terrain::TRightWall | Terrain::TDownWall => {
            let row = match cell.terrain {
                Terrain::TUpWall => {
                    seenv = seenv.rotate_right(4);
                    WALL_MATRIX[T_U]
                }
                Terrain::TLeftWall => {
                    seenv = seenv.rotate_right(2);
                    WALL_MATRIX[T_L]
                }
                Terrain::TRightWall => {
                    seenv = seenv.rotate_right(6);
                    WALL_MATRIX[T_R]
                }
                _ => WALL_MATRIX[T_D],
            };
            let col = match mode {
                0 => {
                    if seenv == SV4 {
                        T_TLCORN
                    } else if seenv == SV6 {
                        T_TRCORN
                    } else if seenv & (SV3 | SV5 | SV7) != 0
                        || (seenv & SV4 != 0 && seenv & SV6 != 0)
                    {
                        T_TDWALL
                    } else if seenv & (SV0 | SV1 | SV2) != 0 {
                        if seenv & (SV4 | SV6) != 0 {
                            T_TDWALL
                        } else {
                            T_HWALL
                        }
                    } else {
                        T_STONE
                    }
                }
                WM_T_LONG => {
                    if seenv & (SV3 | SV4) != 0 && seenv & (SV5 | SV6 | SV7) == 0 {
                        T_TLCORN
                    } else if seenv & (SV6 | SV7) != 0 && seenv & (SV3 | SV4 | SV5) == 0 {
                        T_TRCORN
                    } else if seenv & SV5 != 0
                        || (seenv & (SV3 | SV4) != 0 && seenv & (SV6 | SV7) != 0)
                    {
                        T_TDWALL
                    } else {
                        T_STONE
                    }
                }
                WM_T_BL => {
                    if only(seenv, SV4 | SV5) {
                        T_TLCORN
                    } else if seenv & (SV0 | SV1 | SV2 | SV7) != 0 && seenv & (SV3 | SV4 | SV5) == 0
                    {
                        T_HWALL
                    } else if only(seenv, SV6) {
                        T_STONE
                    } else {
                        T_TDWALL
                    }
                }
                WM_T_BR => {
                    if only(seenv, SV5 | SV6) {
                        T_TRCORN
                    } else if seenv & (SV0 | SV1 | SV2 | SV3) != 0 && seenv & (SV5 | SV6 | SV7) == 0
                    {
                        T_HWALL
                    } else if only(seenv, SV4) {
                        T_STONE
                    } else {
                        T_TDWALL
                    }
                }
                _ => panic!("wall_angle: unknown T wall mode {mode}"),
            };
            row[col]
        }
        Terrain::SecretDoor if cell.candig => S_tree,
        Terrain::SecretDoor if cell.horizontal => hwall_angle(mode, seenv),
        Terrain::SecretDoor | Terrain::VerticalWall => match mode {
            0 => {
                if seenv != 0 {
                    S_vwall
                } else {
                    S_stone
                }
            }
            1 if seenv & (SV1 | SV2 | SV3 | SV4 | SV5) != 0 => S_vwall,
            2 if seenv & (SV0 | SV1 | SV5 | SV6 | SV7) != 0 => S_vwall,
            1 | 2 => S_stone,
            _ => panic!("wall_angle: unknown vwall mode {mode}"),
        },
        Terrain::HorizontalWall => hwall_angle(mode, seenv),
        Terrain::TopLeftCorner => corner(mode, seenv, S_tlcorn, SV3 | SV4 | SV5, SV4),
        Terrain::TopRightCorner => corner(mode, seenv, S_trcorn, SV5 | SV6 | SV7, SV6),
        Terrain::BottomLeftCorner => corner(mode, seenv, S_blcorn, SV1 | SV2 | SV3, SV2),
        Terrain::BottomRightCorner => corner(mode, seenv, S_brcorn, SV7 | SV0 | SV1, SV0),
        Terrain::CrossWall => match mode {
            0 => {
                if seenv == SV0 {
                    S_brcorn
                } else if seenv == SV2 {
                    S_blcorn
                } else if seenv == SV4 {
                    S_tlcorn
                } else if seenv == SV6 {
                    S_trcorn
                } else if seenv & !(SV0 | SV1 | SV2) == 0
                    && (seenv & SV1 != 0 || seenv == (SV0 | SV2))
                {
                    S_tuwall
                } else if seenv & !(SV2 | SV3 | SV4) == 0
                    && (seenv & SV3 != 0 || seenv == (SV2 | SV4))
                {
                    S_trwall
                } else if seenv & !(SV4 | SV5 | SV6) == 0
                    && (seenv & SV5 != 0 || seenv == (SV4 | SV6))
                {
                    S_tdwall
                } else if seenv & !(SV0 | SV6 | SV7) == 0
                    && (seenv & SV7 != 0 || seenv == (SV0 | SV6))
                {
                    S_tlwall
                } else {
                    S_crwall
                }
            }
            WM_X_TL | WM_X_TR | WM_X_BL | WM_X_BR => {
                let row = match mode {
                    WM_X_TL => {
                        seenv = seenv.rotate_right(4);
                        CROSS_MATRIX[C_TL]
                    }
                    WM_X_TR => {
                        seenv = seenv.rotate_right(6);
                        CROSS_MATRIX[C_TR]
                    }
                    WM_X_BL => {
                        seenv = seenv.rotate_right(2);
                        CROSS_MATRIX[C_BL]
                    }
                    _ => CROSS_MATRIX[C_BR],
                };
                if seenv == SV4 {
                    S_stone
                } else {
                    seenv &= !SV4;
                    let col = if seenv == SV0 {
                        C_BRCORN
                    } else if seenv & (SV2 | SV3) != 0 {
                        if seenv & (SV5 | SV6 | SV7) != 0 {
                            C_CRWALL
                        } else if seenv & (SV0 | SV1) != 0 {
                            C_TUWALL
                        } else {
                            C_BLCORN
                        }
                    } else if seenv & (SV5 | SV6) != 0 {
                        if seenv & (SV1 | SV2 | SV3) != 0 {
                            C_CRWALL
                        } else if seenv & (SV0 | SV7) != 0 {
                            C_TLWALL
                        } else {
                            C_TRCORN
                        }
                    } else if seenv & SV1 != 0 {
                        if seenv & SV7 != 0 { C_CRWALL } else { C_TUWALL }
                    } else if seenv & SV7 != 0 {
                        if seenv & SV1 != 0 { C_CRWALL } else { C_TLWALL }
                    } else {
                        panic!("wall_angle: bottom of crwall check");
                    };
                    row[col]
                }
            }
            WM_X_TLBR => {
                if only(seenv, SV1 | SV2 | SV3) {
                    S_blcorn
                } else if only(seenv, SV5 | SV6 | SV7) {
                    S_trcorn
                } else if only(seenv, SV0 | SV4) {
                    S_stone
                } else {
                    S_crwall
                }
            }
            WM_X_BLTR => {
                if only(seenv, SV0 | SV1 | SV7) {
                    S_brcorn
                } else if only(seenv, SV3 | SV4 | SV5) {
                    S_tlcorn
                } else if only(seenv, SV2 | SV6) {
                    S_stone
                } else {
                    S_crwall
                }
            }
            _ => panic!("wall_angle: unknown crosswall mode"),
        },
        other => panic!("wall_angle: unexpected wall type {other:?}"),
    }
}

/// The horizontal-wall case of `wall_angle()`.
fn hwall_angle(mode: u8, seenv: u8) -> u32 {
    match mode {
        0 => {
            if seenv != 0 {
                S_hwall
            } else {
                S_stone
            }
        }
        1 if seenv & (SV3 | SV4 | SV5 | SV6 | SV7) != 0 => S_hwall,
        2 if seenv & (SV0 | SV1 | SV2 | SV3 | SV7) != 0 => S_hwall,
        1 | 2 => S_stone,
        _ => panic!("wall_angle: unknown hwall mode {mode}"),
    }
}

/// C `set_corner()` in `wall_angle()`.
fn corner(mode: u8, seenv: u8, which: u32, outer: u8, inner: u8) -> u32 {
    match mode {
        0 => which,
        WM_C_OUTER => {
            if seenv & outer != 0 {
                which
            } else {
                S_stone
            }
        }
        WM_C_INNER => {
            if seenv & !inner != 0 {
                which
            } else {
                S_stone
            }
        }
        _ => panic!("wall_angle: unknown corner mode {mode}"),
    }
}

//! Where a monster may be placed: the terrain tests from `dbridge.c`,
//! `monmove.c` and `hack.c`, and `goodpos()`, `collect_coords()` and
//! `enexto()` from `teleport.c`.

use crate::game::Game;
use crate::level::{COLNO, Coord, ROWNO, Terrain};
use crate::monst::Monst;
use crate::tables::ids::*;

/// C `drawbridgemask` values for what is under a raised drawbridge.
const DB_MOAT: u8 = 0;
const DB_LAVA: u8 = 4;
const DB_ICE: u8 = 8;
const DB_UNDER: u8 = 28;
/// C door states (`D_*`).
const D_CLOSED: u8 = 0x04;
const D_LOCKED: u8 = 0x08;
/// C `W_NONPASSWALL`: a wall that cannot be phased through.
const W_NONPASSWALL: u8 = 0x10;

/// C `isok()`: inside the map (column 0 is not used).
pub fn isok(x: i16, y: i16) -> bool {
    x >= 1 && (x as usize) < COLNO && y >= 0 && (y as usize) < ROWNO
}

impl Game {
    fn terrain(&self, x: i16, y: i16) -> Terrain {
        self.level
            .cell(Coord { x, y })
            .map_or(Terrain::Stone, |c| c.terrain)
    }

    fn cell_flags(&self, x: i16, y: i16) -> u8 {
        self.level.cell(Coord { x, y }).map_or(0, |c| c.doormask)
    }

    /// C `m_at()`: the monster at (`x`, `y`).
    pub fn m_at(&self, x: i16, y: i16) -> Option<crate::game::MonsterId> {
        if x < 0 || y < 0 || x as usize >= COLNO || y as usize >= ROWNO {
            return None;
        }
        self.level.mon_at[x as usize * ROWNO + y as usize]
    }

    /// C `u_at()`.
    pub fn u_at(&self, x: i16, y: i16) -> bool {
        self.hero.position == Coord { x, y }
    }

    /// C: dbridge.c:is_moat()
    pub fn is_moat(&self, x: i16, y: i16) -> bool {
        if !isok(x, y) {
            return false;
        }
        let ltyp = self.terrain(x, y);
        !self.topology.is_named(self.hero.level, "juiblex")
            && (ltyp == Terrain::Moat
                || (ltyp == Terrain::DrawbridgeUp && self.cell_flags(x, y) & DB_UNDER == DB_MOAT))
    }

    /// C: dbridge.c:is_pool()
    pub fn is_pool(&self, x: i16, y: i16) -> bool {
        if !isok(x, y) {
            return false;
        }
        let ltyp = self.terrain(x, y);
        matches!(ltyp, Terrain::Pool | Terrain::Moat | Terrain::Water) || self.is_moat(x, y)
    }

    /// C: dbridge.c:is_lava()
    pub fn is_lava(&self, x: i16, y: i16) -> bool {
        if !isok(x, y) {
            return false;
        }
        let ltyp = self.terrain(x, y);
        matches!(ltyp, Terrain::LavaPool | Terrain::LavaWall)
            || (ltyp == Terrain::DrawbridgeUp && self.cell_flags(x, y) & DB_UNDER == DB_LAVA)
    }

    /// C: dbridge.c:is_waterwall()
    pub fn is_waterwall(&self, x: i16, y: i16) -> bool {
        isok(x, y) && self.terrain(x, y) == Terrain::Water
    }

    /// C: monmove.c:closed_door()
    pub fn closed_door(&self, x: i16, y: i16) -> bool {
        self.terrain(x, y) == Terrain::Door && self.cell_flags(x, y) & (D_LOCKED | D_CLOSED) != 0
    }

    /// C `SURFACE_AT()`: the terrain, or what is under a raised drawbridge.
    fn surface_at(&self, x: i16, y: i16) -> Terrain {
        let ltyp = self.terrain(x, y);
        if ltyp != Terrain::DrawbridgeUp {
            return ltyp;
        }
        match self.cell_flags(x, y) & DB_UNDER {
            DB_ICE => Terrain::Ice,
            DB_LAVA => Terrain::LavaPool,
            DB_MOAT => Terrain::Moat,
            _ => Terrain::Stone,
        }
    }

    /// Whether a creature can stand at (`x`, `y`).
    /// C: monmove.c:accessible()
    pub fn accessible(&self, x: i16, y: i16) -> bool {
        self.surface_at(x, y) >= Terrain::Door && !self.closed_door(x, y)
    }

    /// C: hack.c:may_passwall()
    pub fn may_passwall(&self, x: i16, y: i16) -> bool {
        !(self.terrain(x, y) <= Terrain::DrawbridgeWall
            && self.cell_flags(x, y) & W_NONPASSWALL != 0)
    }

    /// C: dungeon.c:has_ceiling()
    pub fn has_ceiling(&self, lev: crate::dungeon::LevelAddress) -> bool {
        !(self.topology.in_endgame(lev) && !self.topology.is_named(lev, "earth"))
    }

    /// C: mon.c:m_in_air()
    pub fn m_in_air(&self, mon: &Monst) -> bool {
        let ptr = &self.monsters[mon.data as usize];
        ptr.is_flyer()
            || ptr.is_floater()
            || (ptr.is_clinger() && self.has_ceiling(self.hero.level) && mon.mundetected)
    }

    /// C `sobj_at()`: whether an object of type `otyp` lies at (`x`, `y`).
    pub fn sobj_at(&self, otyp: i16, x: i16, y: i16) -> bool {
        let head = self.level.obj_at[x as usize * ROWNO + y as usize];
        self.objs
            .nexthere_chain(head)
            .into_iter()
            .any(|o| self.objs.get(o).otyp == otyp)
    }

    /// Whether a new monster of type `mptr` would be scared away from
    /// (`x`, `y`); a simpler `onscary()` for monsters not made yet.
    ///
    /// C also checks for an engraved Elbereth; engravings are not ported
    /// yet, and none exist.
    /// C: teleport.c:goodpos_onscary()
    fn goodpos_onscary(&self, x: i16, y: i16, mptr: i16) -> bool {
        let m = &self.monsters[mptr as usize];
        if m.symbol == S_HUMAN || m.symbol == S_ANGEL || m.is_rider() || m.unique_corpstat() {
            return false;
        }
        if self.terrain(x, y) == Terrain::Altar && m.symbol == S_VAMPIRE {
            return true;
        }
        if self.sobj_at(SCR_SCARE_MONSTER, x, y) {
            return true;
        }
        false
    }

    /// Whether (`x`, `y`) is a good place for monster `mon` (or, with
    /// `None`, for an object), with `GP_*` and `MM_*` flags.
    ///
    /// C checks a real monster's fears with `onscary()`, and level regions
    /// that forbid monster creation; the callers ported so far pass only
    /// monsters not made yet, and levels have no such regions yet.
    /// C: teleport.c:goodpos()
    pub fn goodpos(&mut self, x: i16, y: i16, mon: Option<&Monst>, gpflags: u32) -> bool {
        let ignorewater = gpflags & MM_IGNOREWATER != 0;
        let ignorelava = gpflags & MM_IGNORELAVA != 0;
        let checkscary = gpflags & GP_CHECKSCARY != 0;
        let allow_u = gpflags & GP_ALLOW_U != 0;
        let avoid_monpos = gpflags & GP_AVOID_MONPOS != 0;
        if !isok(x, y) {
            return false;
        }
        if !allow_u && self.u_at(x, y) {
            return false;
        }
        if self.m_at(x, y).is_some() && avoid_monpos {
            return false;
        }
        let mut mdat = None;
        if let Some(mon) = mon {
            if let Some(other) = self.m_at(x, y)
                && (other.0 != mon.m_id || mon.wormno != 0)
            {
                return false;
            }
            let ptr = self.monsters[mon.data as usize];
            mdat = Some(ptr);
            if self.is_pool(x, y) && !ignorewater {
                return ptr.is_swimmer()
                    || (!self.topology.is_named(self.hero.level, "water")
                        && !self.is_waterwall(x, y)
                        && self.m_in_air(mon));
            } else if ptr.symbol == S_EEL && self.rng.rn2(13) != 0 && !ignorewater {
                return false;
            } else if self.is_lava(x, y) && !ignorelava {
                if ptr.index == i32::from(PM_FLOATING_EYE) {
                    return false;
                }
                return self.m_in_air(mon) || ptr.likes_lava();
            }
            if ptr.passes_walls() && self.may_passwall(x, y) {
                return true;
            }
            if ptr.amorphous() && self.closed_door(x, y) {
                return true;
            }
            if checkscary {
                assert_eq!(mon.m_id, 0, "onscary() is not ported yet");
                if self.goodpos_onscary(x, y, mon.data) {
                    return false;
                }
            }
        }
        if !self.accessible(x, y)
            && !(self.is_pool(x, y) && ignorewater)
            && !(self.is_lava(x, y) && ignorelava)
        {
            return false;
        }
        if self.sobj_at(BOULDER, x, y) && !mdat.is_some_and(|m| m.throws_rocks()) {
            return false;
        }
        true
    }

    /// The map positions in rings of growing distance from (`cx`, `cy`),
    /// out to `maxradius` (0 for the whole map), each ring in random
    /// order unless `CC_UNSHUFFLED`.
    /// C: teleport.c:collect_coords()
    pub fn collect_coords(
        &mut self,
        cx: i16,
        cy: i16,
        maxradius: i32,
        cc_flags: u32,
    ) -> Vec<Coord> {
        let include_cxcy = cc_flags & CC_INCL_CENTER != 0;
        let scramble = cc_flags & CC_UNSHUFFLED == 0;
        let ring_pairs = scramble && cc_flags & CC_RING_PAIRS != 0;
        let skip_mons = cc_flags & CC_SKIP_MONS != 0;
        let skip_inaccessible = cc_flags & CC_SKIP_INACCS != 0;
        let (rows, cols) = (ROWNO as i32, COLNO as i32);
        let (cx32, cy32) = (i32::from(cx), i32::from(cy));
        let rowrange = if cy32 < rows / 2 {
            rows - 1 - cy32
        } else {
            cy32
        };
        let colrange = if cx32 < cols / 2 {
            cols - 1 - cx32
        } else {
            cx32
        };
        let k = rowrange.max(colrange);
        let maxradius = if maxradius == 0 { k } else { maxradius.min(k) };

        let mut out: Vec<Coord> = Vec::new();
        let mut pass_start = 0;
        for radius in (if include_cxcy { 0 } else { 1 })..=maxradius {
            let (newpass, passend) = if !ring_pairs {
                (true, true)
            } else {
                (
                    radius % 2 != 0 || radius == 0,
                    radius % 2 == 0 || radius == maxradius,
                )
            };
            if newpass {
                pass_start = out.len();
            }
            let (lox, hix) = (cx32 - radius, cx32 + radius);
            let (loy, hiy) = (cy32 - radius, cy32 + radius);
            for y in loy.max(0)..=hiy {
                if y > rows - 1 {
                    break;
                }
                for x in lox.max(1)..=hix {
                    if x > cols - 1 {
                        break;
                    }
                    if x != lox && x != hix && y != loy && y != hiy {
                        continue;
                    }
                    let (x16, y16) = (x as i16, y as i16);
                    if (skip_mons && self.m_at(x16, y16).is_some())
                        || (skip_inaccessible && self.terrain(x16, y16) < Terrain::Pool)
                    {
                        continue;
                    }
                    out.push(Coord { x: x16, y: y16 });
                }
            }
            if scramble && passend {
                let mut start = pass_start;
                let mut n = out.len() - pass_start;
                while n > 1 {
                    let k = self.rng.rn2(n as i32) as usize;
                    if k != 0 {
                        out.swap(start, start + k);
                    }
                    start += 1;
                    n -= 1;
                }
            }
        }
        out
    }

    /// The good position for a monster of type `mdat` closest to
    /// (`xx`, `yy`), choosing at random among equally close ones.
    /// C: teleport.c:enexto_core()
    pub fn enexto_core(&mut self, xx: i16, yy: i16, mdat: i16, entflags: u32) -> Option<Coord> {
        let allow_xx_yy = entflags & GP_ALLOW_XY != 0;
        let mut fakemon = Monst {
            data: -1,
            ..Monst::default()
        };
        // No type: the hero's original one.
        let mdat = if mdat < 0 { self.hero.umonster } else { mdat };
        fakemon.set_mon_data(&self.monsters, mdat);
        let near = self.collect_coords(xx, yy, 3, CC_NO_FLAGS);
        for cc in &near {
            if self.goodpos(cc.x, cc.y, Some(&fakemon), entflags) {
                return Some(*cc);
            }
        }
        let all = self.collect_coords(xx, yy, 0, CC_NO_FLAGS);
        for cc in &all[near.len()..] {
            if self.goodpos(cc.x, cc.y, Some(&fakemon), entflags) {
                return Some(*cc);
            }
        }
        if allow_xx_yy && self.goodpos(xx, yy, Some(&fakemon), entflags) {
            return Some(Coord { x: xx, y: yy });
        }
        None
    }

    /// C: teleport.c:enexto()
    pub fn enexto(&mut self, xx: i16, yy: i16, mdat: i16) -> Option<Coord> {
        self.enexto_core(xx, yy, mdat, GP_CHECKSCARY)
            .or_else(|| self.enexto_core(xx, yy, mdat, NO_MM_FLAGS))
    }

    /// C: teleport.c:enexto_gpflags()
    pub fn enexto_gpflags(&mut self, xx: i16, yy: i16, mdat: i16, entflags: u32) -> Option<Coord> {
        self.enexto_core(xx, yy, mdat, GP_CHECKSCARY | entflags)
            .or_else(|| self.enexto_core(xx, yy, mdat, entflags))
    }
}

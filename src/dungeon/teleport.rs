// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from teleport.c, dbridge.c, monmove.c,
// cmd.c, hack.c, dungeon.c, mon.c, invent.c, engrave.c, priest.c and shk.c.
// The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) 1989 by Jean-Christophe Collet
// Copyright (c) Michael Allison, 2006.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Izchak Miller, Steve Linhart, 1989.
// NetHack may be freely redistributed.  See license for details.

//! Where a monster may be placed: the terrain tests from `dbridge.c`,
//! `monmove.c` and `hack.c`, and `good_position()`, `collect_coordinates()` and
//! `nearby_position()` from `teleport.c`.
//! C: teleport.c
//! C: dbridge.c
//! C: monmove.c

use crate::dungeon::level::{COLNO, Coord, ROWNO, Terrain};
use crate::game::{Game, ObjectId};
use crate::monster::Monster;
use crate::tables::ids::*;

/// What is under a raised drawbridge.
/// C: DB_MOAT, DB_LAVA, DB_ICE, DB_UNDER
const DB_MOAT: u8 = 0;
const DB_LAVA: u8 = 4;
const DB_ICE: u8 = 8;
const DB_UNDER: u8 = 28;
/// Door states.
/// C: D_CLOSED, D_LOCKED
const D_CLOSED: u8 = 0x04;
const D_LOCKED: u8 = 0x08;
/// A wall that cannot be phased through.
/// C: W_NONPASSWALL
const W_NONPASSWALL: u8 = 0x10;

/// Inside the map (column 0 is not used).
/// C: cmd.c:isok()
pub fn is_on_map(x: i16, y: i16) -> bool {
    x >= 1 && (x as usize) < COLNO && y >= 0 && (y as usize) < ROWNO
}

/// What [`Game::relocate_monster_with`] says.
/// C: RLOC_NONE and the other `RLOC_*`
pub(crate) const RLOC_NONE: u32 = 0;
pub(crate) const RLOC_ERR: u32 = 1;
pub(crate) const RLOC_MSG: u32 = 2;
pub(crate) const RLOC_NOMSG: u32 = 4;

impl Game {
    /// Moves the hero to (`new_x`, `new_y`), as `how` (`MOVE_*`) says.
    /// C: teleport.c:teleds()
    pub(crate) fn teleport_hero_to(&mut self, new_x: i16, new_y: i16, how: u32) {
        use crate::hero::teleport::{MOVE_ALLOW_DRAG, MOVE_TELEPORT};
        let rooms = self.hero.rooms;
        let vault_guard = if self.vault_occupied(&rooms) != 0 {
            self.find_vault_guard()
        } else {
            None
        };
        if self.hero.trap_type == crate::dungeon::trap::TT_BURIEDBALL {
            self.buried_ball_to_punishment(); // Unearth it.
        }
        // If they have to move the ball, then drag it if distance is 1 and
        // dragging is allowed; otherwise they are teleporting, so it leaves
        // the map and follows.
        let mut ball_active = self
            .worn
            .ball
            .is_some_and(|ball| self.objects.get(ball).location != crate::object::OBJ_FREE);
        let here = self.hero.position;
        let step = crate::support::util::chebyshev_distance(here.x, here.y, new_x, new_y);
        let mut may_drag = how & MOVE_ALLOW_DRAG != 0
            && ball_active
            && self.near_capacity() <= crate::hero::movement::SLT_ENCUMBER
            && step <= 1;
        let mut ball_in_range = false;
        if let Some(ball) = self.worn.ball.filter(|_| ball_active) {
            let o = self.objects.get(ball);
            let (x, y) = (o.x, o.y);
            if !self.carried(ball)
                && crate::support::util::chebyshev_distance(new_x, new_y, x, y) <= 2
            {
                ball_in_range = true; // Don't have to move the ball.
            } else if !may_drag {
                self.lift_ball_and_chain(); // Have to move the ball.
            }
        }
        self.free_hero_from_trap(false);
        let was_swallowed = self.hero.swallowed;
        self.set_hero_stuck_to(None);
        let (x0, y0) = (self.hero.position.x, self.hero.position.y);
        self.hero.previous_x = x0;
        self.hero.previous_y = y0;
        let you = &self.monster_types[self.hero.current_species as usize];
        let is_mimic = you.symbol == crate::tables::ids::S_MIMIC;
        if !self.hero_hide_under() && is_mimic {
            // Mimics stop being unnoticed.
            self.hero.appearance_type = crate::monster::creation::APPEARANCE_NOTHING;
        }
        if was_swallowed {
            if self.worn.ball.is_some() {
                // Ball&chain are off map while swallowed.
                ball_active = true;
                ball_in_range = false;
                may_drag = false;
            }
            self.redraw_screen();
        }
        if ball_active && (ball_in_range || may_drag) {
            if let Some(drag) = self.drag_ball(new_x, new_y, may_drag) {
                self.settle_ball_and_chain(drag);
            } else {
                // Dragging fails if hero is encumbered beyond 'burdened'. The
                // ball might've been cleared via drag_ball -> spoteffects ->
                // dotrap -> magic trap unless dragging is disallowed.
                ball_active = self
                    .worn
                    .ball
                    .is_some_and(|ball| self.objects.get(ball).location != crate::object::OBJ_FREE);
                if ball_active {
                    self.lift_ball_and_chain(); // To match placing it below.
                }
            }
        }
        // Must set the position after drag_ball(), which may need to know the
        // old position if allow_drag is true.
        self.hero_on_new_position(new_x, new_y);
        // While the hero is changing levels, that also changed these.
        let (x0, y0) = (self.hero.previous_x, self.hero.previous_y);
        self.fill_pit(x0, y0);
        if ball_active && self.chain_is_free() {
            self.place_ball_and_chain(); // Put it back if it was taken off map.
        }
        self.update_hero_regions();
        self.update_location(x0, y0);
        self.see_monsters();
        self.vision.full_recalc = true;
        self.set_multi_turn(0);
        self.accessibility.notices_blocked += 1;
        self.recalculate_vision(0);
        if how & MOVE_TELEPORT != 0 && self.flags.verbose {
            let what = if (new_x, new_y) == (x0, y0) {
                "the same"
            } else {
                "a different"
            };
            self.you(&format!("materialize in {what} location!"));
        }
        if self.terrain_at(new_x, new_y) != self.terrain_at(x0, y0) {
            self.switch_terrain();
        }
        // The guard's alarm should come before a room's entry message.
        if let Some(guard) = vault_guard
            && self
                .level
                .in_rooms(new_x, new_y, Some(crate::dungeon::level::RoomKind::Vault))
                .is_empty()
        {
            let rooms = std::mem::take(&mut self.hero.rooms);
            self.hero_left_vault(guard);
            self.hero.rooms = rooms;
        }
        self.spot_effects(true);
        self.invocation_message();
        self.accessibility.notices_blocked -= 1;
        self.notice_all_monsters(true);
    }

    pub(crate) fn terrain(&self, x: i16, y: i16) -> Terrain {
        self.level
            .cell(Coord { x, y })
            .map_or(Terrain::Stone, |c| c.terrain)
    }

    pub(crate) fn cell_flags(&self, x: i16, y: i16) -> u8 {
        self.level.cell(Coord { x, y }).map_or(0, |c| c.door_flags)
    }

    /// The monster at (`x`, `y`).
    /// C macro: rm.h:m_at()
    pub fn monster_at_position(&self, x: i16, y: i16) -> Option<crate::game::MonsterId> {
        if x < 0 || y < 0 || x as usize >= COLNO || y as usize >= ROWNO {
            return None;
        }
        self.level.monster_at[x as usize * ROWNO + y as usize]
    }

    /// C macro: you.h:u_at()
    pub(crate) fn hero_at(&self, x: i16, y: i16) -> bool {
        self.hero.position == Coord { x, y }
    }

    /// C: dbridge.c:is_moat()
    pub(crate) fn is_moat(&self, x: i16, y: i16) -> bool {
        if !is_on_map(x, y) {
            return false;
        }
        let terrain = self.terrain(x, y);
        !self.topology.is_named(self.hero.level, "juiblex")
            && (terrain == Terrain::Moat
                || (terrain == Terrain::DrawbridgeUp
                    && self.cell_flags(x, y) & DB_UNDER == DB_MOAT))
    }

    /// C: dbridge.c:is_pool()
    pub fn is_pool(&self, x: i16, y: i16) -> bool {
        if !is_on_map(x, y) {
            return false;
        }
        let terrain = self.terrain(x, y);
        matches!(terrain, Terrain::Pool | Terrain::Moat | Terrain::Water) || self.is_moat(x, y)
    }

    /// C: dbridge.c:is_lava()
    pub fn is_lava(&self, x: i16, y: i16) -> bool {
        if !is_on_map(x, y) {
            return false;
        }
        let terrain = self.terrain(x, y);
        matches!(terrain, Terrain::LavaPool | Terrain::LavaWall)
            || (terrain == Terrain::DrawbridgeUp && self.cell_flags(x, y) & DB_UNDER == DB_LAVA)
    }

    /// C: dbridge.c:is_waterwall()
    pub(crate) fn is_water_wall(&self, x: i16, y: i16) -> bool {
        is_on_map(x, y) && self.terrain(x, y) == Terrain::Water
    }

    /// C: monmove.c:closed_door()
    pub(crate) fn closed_door(&self, x: i16, y: i16) -> bool {
        self.terrain(x, y) == Terrain::Door && self.cell_flags(x, y) & (D_LOCKED | D_CLOSED) != 0
    }

    /// The terrain, or what is under a raised drawbridge.
    /// C macro: rm.h:SURFACE_AT()
    /// C: dbridge.c:db_under_typ()
    pub(crate) fn surface_at(&self, x: i16, y: i16) -> Terrain {
        let terrain = self.terrain(x, y);
        if terrain != Terrain::DrawbridgeUp {
            return terrain;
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
    pub(crate) fn may_pass_wall(&self, x: i16, y: i16) -> bool {
        !(self.terrain(x, y) <= Terrain::DrawbridgeWall
            && self.cell_flags(x, y) & W_NONPASSWALL != 0)
    }

    /// C: dungeon.c:has_ceiling()
    pub(crate) fn has_ceiling(&self, level: crate::dungeon::LevelAddress) -> bool {
        !(self.topology.in_endgame(level) && !self.topology.is_named(level, "earth"))
    }

    /// C: mon.c:m_in_air()
    pub(crate) fn monster_in_air(&self, monster: &Monster) -> bool {
        let monster_type = &self.monster_types[monster.species as usize];
        monster_type.is_flyer()
            || monster_type.is_floater()
            || (monster_type.is_clinger()
                && self.has_ceiling(self.hero.level)
                && monster.undetected)
    }

    /// Whether an object of type `object_type` lies at (`x`, `y`).
    /// C: invent.c:sobj_at()
    pub(crate) fn object_kind_at(&self, object_type: i16, x: i16, y: i16) -> bool {
        self.first_object_of_kind_at(object_type, x, y).is_some()
    }

    /// The topmost object of type `object_type` at (`x`, `y`).
    /// C: invent.c:sobj_at()
    pub(crate) fn first_object_of_kind_at(
        &self,
        object_type: i16,
        x: i16,
        y: i16,
    ) -> Option<ObjectId> {
        let head = self.level.objects_at[x as usize * ROWNO + y as usize];
        self.objects
            .next_here_chain(head)
            .into_iter()
            .find(|&o| self.objects.get(o).kind == object_type)
    }

    /// `on_scary_square()` for a monster not made yet, from its species alone.
    /// C: teleport.c:goodpos_onscary()
    fn good_position_on_scary(&self, x: i16, y: i16, species: i16) -> bool {
        use crate::tables::ids::PM_MINOTAUR;
        let m = &self.monster_types[species as usize];
        if m.symbol == S_HUMAN || m.symbol == S_ANGEL || m.is_rider() || m.unique_corpse_statue() {
            return false;
        }
        if self.terrain(x, y) == Terrain::Altar && m.symbol == S_VAMPIRE {
            return true;
        }
        if self.object_kind_at(SCR_SCARE_MONSTER, x, y) {
            return true;
        }
        let hero_level = self.hero.level;
        if self.topology.in_hell(hero_level) || self.topology.in_endgame(hero_level) {
            return false;
        }
        if species == PM_MINOTAUR || !m.has_eyes() {
            return false;
        }
        self.engraving_text_at_strict(x, y, "Elbereth")
    }

    /// C: engrave.c:sengr_at(), strictly.
    pub(crate) fn engraving_text_at_strict(&self, x: i16, y: i16, s: &str) -> bool {
        self.engraving_at(x, y).is_some_and(|i| {
            let engraving = &self.level.engravings[i];
            engraving.kind != crate::action::engrave::HEADSTONE
                && engraving.time <= self.moves
                && crate::support::util::compare_ignore_case(
                    engraving.actual.as_bytes(),
                    s.as_bytes(),
                ) == 0
        })
    }

    /// Whether monster `monster` is a minion of a lawful god.
    /// C macro: monst.h:is_lminion()
    pub(crate) fn is_lawful_minion(&self, monster: MonsterId) -> bool {
        self.minion_is_lawful(self.monsters.get(monster))
    }

    /// C macro: monst.h:is_lminion()
    /// C: priest.c:mon_aligntyp()
    fn minion_is_lawful(&self, monster: &Monster) -> bool {
        let alignment = if monster.is_priest {
            monster
                .extensions
                .as_ref()
                .and_then(|x| x.priest.as_ref())
                .map_or(0, |e| e.shrine_alignment)
        } else if monster.is_minion {
            monster
                .extensions
                .as_ref()
                .and_then(|x| x.minion.as_ref())
                .map_or(0, |e| e.alignment)
        } else {
            self.monster_types[monster.species as usize].alignment
        };
        self.monster_types[monster.species as usize].is_minion()
            && alignment != crate::object::artifact::A_NONE
            && alignment > 0
    }

    /// Whether monster `monster` is scared away from (`x`, `y`): by a scroll of
    /// scare monster, an altar (vampires) or an engraved Elbereth.
    /// C: monmove.c:onscary()
    pub(crate) fn on_scary_square(&self, x: i16, y: i16, monster: &Monster) -> bool {
        use crate::tables::ids::{PM_ANGEL, PM_MINOTAUR};
        let monster_type = &self.monster_types[monster.species as usize];
        // Resistant to any scaring: Rodney, lawful minions, Angels, Riders.
        if monster.is_wizard
            || self.minion_is_lawful(monster)
            || monster.species == PM_ANGEL
            || monster_type.is_rider()
        {
            return false;
        }
        // Resistant to magical scaring: humans and uniques; (0, 0) asks about
        // musical scaring.
        let by_sound = (x, y) == (0, 0);
        if !by_sound && (monster_type.symbol == S_HUMAN || monster_type.unique_corpse_statue()) {
            return false;
        }
        // Shopkeepers in their shops, priests in their temples.
        if (monster.is_shopkeeper && self.monster_in_his_shop(monster))
            || (monster.is_priest && self.monster_in_his_temple(monster))
        {
            return false;
        }
        if by_sound {
            return true;
        }
        if self.terrain(x, y) == Terrain::Altar
            && (monster_type.symbol == S_VAMPIRE || monster.is_vampire_shapeshifter())
        {
            return true;
        }
        if self.object_kind_at(SCR_SCARE_MONSTER, x, y) {
            return true;
        }
        // An engraved Elbereth, where the hero is or guarding objects; not
        // in Gehennom or the endgame.
        let Some(engraving) = self.engraving_at(x, y).map(|i| &self.level.engravings[i]) else {
            return false;
        };
        let elbereth = self.engraving_text_at_strict(x, y, "Elbereth");
        let hero_level = self.hero.level;
        // C vobj_at(): any object here.
        let objects_here = self.level.objects_at[x as usize * ROWNO + y as usize].is_some();
        elbereth
            && (self.hero_at(x, y) || (engraving.guards_objects && objects_here))
            && !(monster.is_shopkeeper
                || monster.is_guard
                || !monster.can_see
                || monster.peaceful
                || monster.species == PM_MINOTAUR
                || self.topology.in_hell(hero_level)
                || self.topology.in_endgame(hero_level))
    }

    /// Whether (`x`, `y`) is a good place for monster `monster` (or, with
    /// `None`, for an object), with `GP_*` and `MM_*` flags.
    /// C: teleport.c:goodpos()
    pub(crate) fn good_position(
        &mut self,
        x: i16,
        y: i16,
        monster: Option<&Monster>,
        flags: u32,
    ) -> bool {
        let ignore_water = flags & MM_IGNOREWATER != 0;
        let ignore_lava = flags & MM_IGNORELAVA != 0;
        let check_scary = flags & GP_CHECKSCARY != 0;
        let allow_u = flags & GP_ALLOW_U != 0;
        let avoid_monsters = flags & GP_AVOID_MONPOS != 0;
        if !is_on_map(x, y) {
            return false;
        }
        // What engulfs the hero is where they are.
        let engulfer = self.hero.stuck_to.filter(|_| self.hero.swallowed);
        let is_engulfer = monster.is_some_and(|m| engulfer == Some(m.id()));
        let is_steed = monster.is_some_and(|m| self.hero.steed == Some(m.id()));
        if !allow_u && self.hero_at(x, y) && !is_engulfer && !is_steed {
            return false;
        }
        if self.monster_at_position(x, y).is_some() && avoid_monsters {
            return false;
        }
        let mut monster_kind = None;
        if let Some(monster) = monster {
            if let Some(other) = self.monster_at_position(x, y)
                && (other.0 != monster.id || monster.worm_number != 0)
            {
                return false;
            }
            let monster_type = self.monster_types[monster.species as usize];
            monster_kind = Some(monster_type);
            if self.is_pool(x, y) && !ignore_water {
                return monster_type.is_swimmer()
                    || (!self.topology.is_named(self.hero.level, "water")
                        && !self.is_water_wall(x, y)
                        && self.monster_in_air(monster));
            } else if monster_type.symbol == S_EEL && self.rng.below(13) != 0 && !ignore_water {
                return false;
            } else if self.is_lava(x, y) && !ignore_lava {
                if monster_type.index == i32::from(PM_FLOATING_EYE) {
                    return false;
                }
                return self.monster_in_air(monster) || monster_type.likes_lava();
            }
            if monster_type.passes_walls() && self.may_pass_wall(x, y) {
                return true;
            }
            if monster_type.amorphous() && self.closed_door(x, y) {
                return true;
            }
            if check_scary
                && if monster.id != 0 {
                    self.on_scary_square(x, y, monster)
                } else {
                    self.good_position_on_scary(x, y, monster.species)
                }
            {
                return false;
            }
        }
        if !self.accessible(x, y)
            && !(self.is_pool(x, y) && ignore_water)
            && !(self.is_lava(x, y) && ignore_lava)
        {
            return false;
        }
        if self.object_kind_at(BOULDER, x, y) && !monster_kind.is_some_and(|m| m.throws_rocks()) {
            return false;
        }
        // Avoiding monsters means one is being created.
        if avoid_monsters
            && self.is_exclusion_zone(crate::level_generation::special_level::LR_MONGEN, x, y)
        {
            return false;
        }
        true
    }

    /// The map positions in rings of growing distance from (`center_x`, `center_y`),
    /// out to `max_radius` (0 for the whole map), each ring in random
    /// order unless `CC_UNSHUFFLED`.
    /// C: teleport.c:collect_coords()
    pub(crate) fn collect_coordinates(
        &mut self,
        center_x: i16,
        center_y: i16,
        max_radius: i32,
        collect_flags: u32,
    ) -> Vec<Coord> {
        let include_center = collect_flags & CC_INCL_CENTER != 0;
        let scramble = collect_flags & CC_UNSHUFFLED == 0;
        let ring_pairs = scramble && collect_flags & CC_RING_PAIRS != 0;
        let skip_monsters = collect_flags & CC_SKIP_MONS != 0;
        let skip_inaccessible = collect_flags & CC_SKIP_INACCS != 0;
        let (rows, columns) = (ROWNO as i32, COLNO as i32);
        let (center_x32, center_y32) = (i32::from(center_x), i32::from(center_y));
        let row_range = if center_y32 < rows / 2 {
            rows - 1 - center_y32
        } else {
            center_y32
        };
        let column_range = if center_x32 < columns / 2 {
            columns - 1 - center_x32
        } else {
            center_x32
        };
        let k = row_range.max(column_range);
        let max_radius = if max_radius == 0 {
            k
        } else {
            max_radius.min(k)
        };

        let mut out: Vec<Coord> = Vec::new();
        let mut pass_start = 0;
        for radius in (if include_center { 0 } else { 1 })..=max_radius {
            let (new_pass, pass_end) = if !ring_pairs {
                (true, true)
            } else {
                (
                    radius % 2 != 0 || radius == 0,
                    radius % 2 == 0 || radius == max_radius,
                )
            };
            if new_pass {
                pass_start = out.len();
            }
            let (low_x, high_x) = (center_x32 - radius, center_x32 + radius);
            let (low_y, high_y) = (center_y32 - radius, center_y32 + radius);
            for y in low_y.max(0)..=high_y {
                if y > rows - 1 {
                    break;
                }
                for x in low_x.max(1)..=high_x {
                    if x > columns - 1 {
                        break;
                    }
                    if x != low_x && x != high_x && y != low_y && y != high_y {
                        continue;
                    }
                    let (x16, y16) = (x as i16, y as i16);
                    if (skip_monsters && self.monster_at_position(x16, y16).is_some())
                        || (skip_inaccessible && self.terrain(x16, y16) < Terrain::Pool)
                    {
                        continue;
                    }
                    out.push(Coord { x: x16, y: y16 });
                }
            }
            if scramble && pass_end {
                let mut start = pass_start;
                let mut n = out.len() - pass_start;
                while n > 1 {
                    let k = self.rng.below(n as i32) as usize;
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

    /// The good position for a monster of type `monster_kind` closest to
    /// (`xx`, `yy`), choosing at random among equally close ones.
    /// C: teleport.c:enexto_core()
    pub(crate) fn nearby_position_core(
        &mut self,
        xx: i16,
        yy: i16,
        monster_kind: i16,
        flags: u32,
    ) -> Option<Coord> {
        let allow_center = flags & GP_ALLOW_XY != 0;
        let mut candidate_monster = Monster {
            species: -1,
            ..Monster::default()
        };
        // No type: the hero's original one.
        let monster_kind = if monster_kind < 0 {
            self.hero.original_species
        } else {
            monster_kind
        };
        candidate_monster.set_monster_species(&self.monster_types, monster_kind);
        let near = self.collect_coordinates(xx, yy, 3, CC_NO_FLAGS);
        for spot in &near {
            if self.good_position(spot.x, spot.y, Some(&candidate_monster), flags) {
                return Some(*spot);
            }
        }
        let all = self.collect_coordinates(xx, yy, 0, CC_NO_FLAGS);
        for spot in &all[near.len()..] {
            if self.good_position(spot.x, spot.y, Some(&candidate_monster), flags) {
                return Some(*spot);
            }
        }
        if allow_center && self.good_position(xx, yy, Some(&candidate_monster), flags) {
            return Some(Coord { x: xx, y: yy });
        }
        None
    }

    /// C: teleport.c:enexto()
    pub(crate) fn nearby_position(&mut self, xx: i16, yy: i16, monster_kind: i16) -> Option<Coord> {
        self.nearby_position_core(xx, yy, monster_kind, GP_CHECKSCARY)
            .or_else(|| self.nearby_position_core(xx, yy, monster_kind, NO_MM_FLAGS))
    }

    /// C: teleport.c:enexto_gpflags()
    pub(crate) fn nearby_position_with_flags(
        &mut self,
        xx: i16,
        yy: i16,
        monster_kind: i16,
        flags: u32,
    ) -> Option<Coord> {
        self.nearby_position_core(xx, yy, monster_kind, GP_CHECKSCARY | flags)
            .or_else(|| self.nearby_position_core(xx, yy, monster_kind, flags))
    }
}

use crate::game::MonsterId;

impl Game {
    /// C: shk.c:inhishop()
    pub(crate) fn in_his_shop(&self, shopkeeper: MonsterId) -> bool {
        self.monster_in_his_shop(self.monsters.get(shopkeeper))
    }

    /// C: shk.c:inhishop(), for a monster by value.
    fn monster_in_his_shop(&self, m: &Monster) -> bool {
        let Some(shopkeeper_info) = m.extensions.as_ref().and_then(|x| x.shopkeeper.as_ref())
        else {
            return false;
        };
        shopkeeper_info.shop_level == self.hero.level
            && self
                .level
                .in_rooms(m.x, m.y, Some(crate::dungeon::level::RoomKind::Shop))
                .contains(&(shopkeeper_info.shop_room as u8))
    }

    /// C: priest.c:inhistemple()
    /// C: priest.c:histemple_at()
    /// C: priest.c:has_shrine()
    pub(crate) fn in_his_temple(&self, priest: MonsterId) -> bool {
        self.monster_in_his_temple(self.monsters.get(priest))
    }

    /// C: priest.c:inhistemple(), for a monster by value.
    /// C macro: align.h:Amask2align()
    fn monster_in_his_temple(&self, m: &Monster) -> bool {
        const AM_SHRINE: u8 = 0x08;
        if !m.is_priest {
            return false;
        }
        let Some(priest_info) = m.extensions.as_ref().and_then(|x| x.priest.as_ref()) else {
            return false;
        };
        let temple = self
            .level
            .in_rooms(m.x, m.y, Some(crate::dungeon::level::RoomKind::Temple))
            .first()
            .copied()
            .unwrap_or(0);
        if priest_info.shrine_room as u8 != temple || priest_info.shrine_level != self.hero.level {
            return false;
        }
        let Ok(level) = self.level.cell(priest_info.shrine_position) else {
            return false;
        };
        if level.terrain != crate::dungeon::level::Terrain::Altar
            || level.door_flags & AM_SHRINE == 0
        {
            return false;
        }
        let align = match level.door_flags & !AM_SHRINE & 7 {
            0 => crate::object::artifact::A_NONE,
            4 => 1,
            mask => mask as i8 - 2,
        };
        priest_info.shrine_alignment == align
    }

    /// Whether a monster may teleport between `(x1, y1)` and `(x2, y2)`
    /// given the level's restricted arrival areas.
    /// C: teleport.c:tele_jump_ok()
    pub(crate) fn teleport_jump_allowed(&self, x1: i16, y1: i16, x2: i16, y2: i16) -> bool {
        if !is_on_map(x2, y2) {
            return false;
        }
        let within = |x: i16, y: i16, low_x: i16, low_y: i16, high_x: i16, high_y: i16| {
            x >= low_x && x <= high_x && y >= low_y && y <= high_y
        };
        for d in [self.down_destination, self.up_destination] {
            if d.excluded_low_x > 0 {
                let from = within(
                    x1,
                    y1,
                    d.excluded_low_x,
                    d.excluded_low_y,
                    d.excluded_high_x,
                    d.excluded_high_y,
                );
                let to = within(
                    x2,
                    y2,
                    d.excluded_low_x,
                    d.excluded_low_y,
                    d.excluded_high_x,
                    d.excluded_high_y,
                );
                if from != to {
                    return false;
                }
            }
        }
        true
    }

    /// C: teleport.c:rloc_pos_ok(), for a monster on the map.
    fn relocate_position_ok(&mut self, x: i16, y: i16, monster: MonsterId) -> bool {
        let fake = self.monsters.get(monster).clone();
        if !self.good_position(x, y, Some(&fake), GP_CHECKSCARY) {
            return false;
        }
        let m = self.monsters.get(monster);
        let (xx, yy) = (m.x, m.y);
        if xx == 0 {
            return self.arrival_position_ok(x, y, yy & 1 != 0, yy & 2 != 0);
        }
        // Keep shopkeepers and temple priests in their rooms.
        let room_no = self.level.cell(Coord { x, y }).expect("goodpos").room_no;
        if m.is_shopkeeper && self.in_his_shop(monster) {
            let shop_room = m
                .extensions
                .as_ref()
                .and_then(|x| x.shopkeeper.as_ref())
                .expect("isshk")
                .shop_room;
            if room_no != shop_room as u8 {
                return false;
            }
        } else if m.is_priest && self.in_his_temple(monster) {
            let shrine_room = m
                .extensions
                .as_ref()
                .and_then(|x| x.priest.as_ref())
                .expect("ispriest")
                .shrine_room;
            if room_no != shrine_room as u8 {
                return false;
            }
        }
        self.teleport_jump_allowed(xx, yy, x, y)
    }

    /// Whether a monster coming from another level, going `up` or down, may
    /// arrive at (`x`, `y`); `in_tower` if it was inside the Wizard's Tower.
    /// C: teleport.c:rloc_pos_ok(), for a migrating monster
    fn arrival_position_ok(&self, x: i16, y: i16, up: bool, in_tower: bool) -> bool {
        let within = |low_x, low_y, high_x, high_y| {
            (low_x..=high_x).contains(&x) && (low_y..=high_y).contains(&y)
        };
        let down = &self.down_destination;
        if down.excluded_low_x != 0 && self.is_wizards_tower_level() {
            // Inside xor not within.
            return in_tower
                == within(
                    down.excluded_low_x,
                    down.excluded_low_y,
                    down.excluded_high_x,
                    down.excluded_high_y,
                );
        }
        let area = if up { &self.up_destination } else { down };
        area.low_x == 0
            || (within(area.low_x, area.low_y, area.high_x, area.high_y)
                && (area.excluded_low_x == 0
                    || !within(
                        area.excluded_low_x,
                        area.excluded_low_y,
                        area.excluded_high_x,
                        area.excluded_high_y,
                    )))
    }

    /// The stairs or ladder within this dungeon that the Wizard would go to.
    /// C: teleport.c:stairway_find_forwiz()
    fn stairway_for_wizard(&self, is_ladder: bool, up: bool) -> Option<Coord> {
        self.level
            .stairs
            .iter()
            .find(|s| {
                s.is_ladder == is_ladder
                    && s.up == up
                    && s.destination.dungeon == self.hero.level.dungeon
            })
            .map(|s| s.position)
    }

    /// Moves monster `monster` to a random good spot on the level; false if
    /// there is none.
    /// C: teleport.c:rloc()
    pub(crate) fn relocate_monster(&mut self, monster: MonsterId) -> bool {
        self.relocate_monster_with(monster, RLOC_NONE)
    }

    /// Asks the player where `monster` goes, for wizard mode's option
    /// `montelecontrol`, offering `start`. With `position_flags`, the spot has
    /// to be good in that way, else as for a random one.
    /// C: teleport.c:control_mon_tele()
    pub(crate) fn ask_monster_destination(
        &mut self,
        monster: MonsterId,
        start: Coord,
        position_flags: Option<u32>,
    ) -> Option<Coord> {
        let m = self.monsters.get(monster);
        let (x, y) = (m.x, m.y);
        let mut spot = start;
        if !is_on_map(spot.x, spot.y) {
            spot = Coord { x, y };
            if !is_on_map(x, y) {
                spot = self.hero.position;
            }
        }
        if !self.wizard_mode {
            return None;
        }
        let name = self.monster_name_never_it(monster);
        self.print_message(&format!("Teleport {name} @ <{x},{y}> where?"));
        let goal = format!("where to teleport {name}");
        if self.get_position(&mut spot, false, Some(&goal)) >= 0 && !self.hero_at(spot.x, spot.y) {
            let is_good = match position_flags {
                None => self.relocate_position_ok(spot.x, spot.y, monster),
                Some(flags) => {
                    let it = self.monsters.get(monster).clone();
                    self.good_position(spot.x, spot.y, Some(&it), flags)
                }
            };
            let query = format!("<{x},{y}> is not considered viable; force anyway?");
            if is_good || self.y_n(&query) == b'y' {
                return Some(spot);
            }
        }
        let how = match position_flags {
            None => "Picking random",
            Some(_) => "Using derived",
        };
        self.print_message(&format!("{how} destination."));
        None
    }

    /// Moves monster `monster` to a random good spot, saying so as `flags`
    /// (`RLOC_*`) ask; false if there is none.
    pub(crate) fn relocate_monster_with(&mut self, monster: MonsterId, flags: u32) -> bool {
        if self.hero.steed == Some(monster) {
            self.teleport_hero(None);
            return true;
        }
        use crate::tables::ids::{
            CC_INCL_CENTER, CC_SKIP_INACCS, CC_SKIP_MONS, CC_UNSHUFFLED, NO_MM_FLAGS,
        };
        if self.monsters.get(monster).is_wizard && self.monsters.get(monster).x != 0 {
            // The Wizard, not just arriving. If he teleports away to heal, try
            // the up staircase, to block the hero's escaping before he's healed.
            let here = self.hero.position;
            let stairs = if !self.in_wizards_tower(here.x, here.y) {
                self.stairway_for_wizard(false, true)
            } else if self.stairway_for_wizard(true, false).is_none() {
                // Bottom of the tower.
                self.stairway_for_wizard(true, true)
            } else {
                self.stairway_for_wizard(true, false)
            };
            let at = stairs.unwrap_or(Coord { x: 0, y: 0 });
            let wizard = self.monsters.get(monster).clone();
            if self.good_position(at.x, at.y, Some(&wizard), NO_MM_FLAGS) {
                self.relocate_monster_to_with(monster, at.x, at.y, flags);
                return true;
            }
        }
        let m = self.monsters.get(monster);
        let here = Coord { x: m.x, y: m.y };
        if self.instance_flags.monster_teleport_control
            && here.x != 0
            && let Some(to) = self.ask_monster_destination(monster, here, None)
        {
            self.relocate_monster_to_with(monster, to.x, to.y, flags);
            return true;
        }
        for _ in 0..50 {
            let x = self.rng.roll(COLNO as i32 - 1) as i16;
            let y = self.rng.below(ROWNO as i32) as i16;
            if self.relocate_position_ok(x, y, monster) {
                self.relocate_monster_to_with(monster, x, y, flags);
                return true;
            }
        }
        // Try harder: every candidate spot, shuffled here.
        let mut collect_flags = CC_INCL_CENTER | CC_UNSHUFFLED | CC_SKIP_MONS;
        if !self.monster_type_of(monster).passes_walls() {
            collect_flags |= CC_SKIP_INACCS;
        }
        let mut candy =
            self.collect_coordinates(COLNO as i16 / 2, ROWNO as i16 / 2, 0, collect_flags);
        let mut backup = None;
        let n = candy.len();
        for i in 0..n {
            let j = self.rng.below((n - i) as i32) as usize;
            if j > 0 {
                candy.swap(i, i + j);
            }
            let Coord { x, y } = candy[i];
            if self.relocate_position_ok(x, y, monster) {
                self.relocate_monster_to_with(monster, x, y, flags);
                return true;
            }
            let fake = self.monsters.get(monster).clone();
            if backup.is_none() && self.good_position(x, y, Some(&fake), NO_MM_FLAGS) {
                backup = Some(Coord { x, y });
            }
        }
        let Some(Coord { x, y }) = backup else {
            if flags & RLOC_ERR != 0 {
                self.impossible("rloc(): couldn't relocate monster");
            }
            return false;
        };
        self.relocate_monster_to_with(monster, x, y, flags);
        true
    }

    /// Puts monster `monster` at (`x`, `y`), without a message.
    /// C: teleport.c:rloc_to()
    pub(crate) fn relocate_monster_to(&mut self, monster: MonsterId, x: i16, y: i16) {
        self.relocate_monster_to_with(monster, x, y, RLOC_NOMSG);
    }

    /// Puts monster `monster` at (`x`, `y`), from wherever it was, saying so as
    /// `flags` (`RLOC_*`) ask.
    /// C: teleport.c:rloc_to_core()
    /// C: teleport.c:rloc_to_flag()
    /// C: monmove.c:mon_track_clear()
    pub(crate) fn relocate_monster_to_with(
        &mut self,
        monster: MonsterId,
        x: i16,
        y: i16,
        flags: u32,
    ) {
        use crate::tables::ids::STRAT_APPEARMSG;
        let m = self.monsters.get(monster);
        let (old_x, old_y) = (m.x, m.y);
        if (x, y) == (old_x, old_y) && self.monster_at_position(x, y) == Some(monster) {
            return; // That was easy.
        }
        let in_shop = m.is_shopkeeper && self.in_his_shop(monster);
        let mut appears = m.strategy & STRAT_APPEARMSG != 0;
        let tells =
            !self.making_level && (flags & RLOC_MSG != 0 || appears) && flags & RLOC_NOMSG == 0;
        let mut reappears = false;
        if old_x != 0 {
            // "Pick up" monster.
            if tells && self.can_spot_monster(monster) {
                if self.vision.could_see(x, y) || self.senses_monster(monster) {
                    reappears = true;
                } else {
                    let name = self.monster_name_upper(monster);
                    self.print_message(&format!("{name} vanishes!"));
                }
                // Avoid "It suddenly appears!" for a monster that has just
                // teleported away if we won't see it after this vanishing.
                appears = false;
            }
            if self.monsters.get(monster).worm_number != 0 {
                self.remove_worm(monster);
            } else {
                self.level.monster_at[crate::dungeon::level::cell_index(old_x, old_y)] = None;
                self.update_location(old_x, old_y); // Update old location.
            }
        }
        self.monsters.get_mut(monster).track = Default::default();
        self.place_monster(monster, x, y); // Put monster down.
        self.update_monster_regions(monster);
        if self.monsters.get(monster).worm_number != 0 {
            self.place_worm_tail_randomly(monster, x, y); // Now put down tail.
        }
        if self.hero.stuck_to == Some(monster) {
            if self.hero.swallowed {
                self.hero_on_new_position(x, y);
                self.check_special_room(false);
                self.redraw_screen();
            } else if !self.monster_next_to_hero(monster) {
                self.unstick_monster(monster);
            }
        }
        self.maybe_unhide_at(x, y);
        self.update_location(x, y); // Update new location.
        self.set_believed_hero_position(monster); // Orient monster.
        if tells
            && (self.can_spot_monster(monster) || appears || self.hero.stuck_to == Some(monster))
        {
            self.report_relocation(monster, (old_x, old_y), appears, reappears);
        }
        // Shopkeepers will only teleport if you zap them with a wand of
        // teleportation or if they've been transformed into a jumpy monster.
        if in_shop && !self.in_his_shop(monster) {
            self.anger_shopkeeper(monster);
        }
        // If a monster carrying shop goods teleports out of the shop, blame it
        // on the hero.
        let goods = self.monsters.get(monster).inventory;
        if let Some(first) = goods
            && !self.is_costly_spot(x, y)
        {
            let shopkeeper = self.owner_of(first, old_x, old_y);
            let peaceful = shopkeeper.is_none_or(|s| !self.is_angry(s));
            for object in self.objects.object_chain(goods) {
                if self.objects.get(object).no_charge {
                    self.objects.get_mut(object).no_charge = false;
                } else if shopkeeper.is_some_and(|s| self.bill_index(object, s).is_some()) {
                    self.steal_from_shop(object, old_x, old_y, peaceful, false);
                }
            }
        }
        // If hero is busy, maybe stop occupation.
        if self.loop_state.occupation.is_some() {
            self.monster_acts_watched(monster, false);
        }
        // Trapped monster teleported away.
        let m = self.monsters.get(monster);
        if m.trapped && m.worm_number == 0 {
            self.trigger_monster_trap(monster, crate::monster::movement::NO_TRAP_FLAGS);
        }
    }

    /// Says that `monster` has come from `old`: out of nowhere if `appears`, or
    /// before the hero's eyes if `reappears`.
    /// C: teleport.c:rloc_to_core()
    fn report_relocation(
        &mut self,
        monster: MonsterId,
        old: (i16, i16),
        appears: bool,
        reappears: bool,
    ) {
        /// C: BOLT_LIM * BOLT_LIM
        const CLOSE: i32 = 8 * 8;
        let m = self.monsters.get(monster);
        let (x, y) = (m.x, m.y);
        let hero = self.hero.position;
        let distance = crate::support::util::distance_squared(x, y, hero.x, hero.y);
        let near = if distance <= 2 {
            Some(" next to you")
        } else if distance <= CLOSE {
            Some(" close by")
        } else {
            None
        };
        self.set_message_location(x, y);
        // One chance only.
        self.monsters.get_mut(monster).strategy &= !crate::tables::ids::STRAT_APPEARMSG;
        let line = if self.hero.stuck_to == Some(monster)
            && (hero.x, hero.y) != (self.hero.previous_x, self.hero.previous_y)
        {
            let name = self.monster_name(monster);
            format!("You and {name} teleport together.")
        } else if reappears && (self.vision.could_see(x, y) || self.senses_monster(monster)) {
            let before = crate::support::util::distance_squared(old.0, old.1, hero.x, hero.y);
            let place = near.unwrap_or(match distance.cmp(&before) {
                std::cmp::Ordering::Equal => "",
                std::cmp::Ordering::Less => " closer to you",
                std::cmp::Ordering::Greater => " farther away",
            });
            let name = self.monster_name_upper(monster);
            format!("{name} vanishes and reappears{place}.")
        } else {
            let (name, suddenly) = if appears {
                (self.a_monster_name_upper(monster), "suddenly ")
            } else {
                (self.monster_name_upper(monster), "")
            };
            let verb = if self.blind() { "arrives" } else { "appears" };
            let place = near.unwrap_or("");
            format!("{name} {suddenly}{verb}{place}!")
        };
        self.print_message(&line);
        // Wand discovery only happens if a message is delivered.
        if self
            .loop_state
            .current_wand
            .is_some_and(|w| self.objects.get(w).kind == crate::tables::ids::WAN_TELEPORTATION)
        {
            self.make_known(crate::tables::ids::WAN_TELEPORTATION);
        }
    }
}

impl Game {
    /// Sets where monster `monster` believes the hero is: exactly, unless the
    /// hero is invisible to it, displaced or underwater, when it guesses.
    /// C: monmove.c:set_apparxy()
    pub(crate) fn set_believed_hero_position(&mut self, monster: MonsterId) {
        let hero = self.hero.position;
        let m = self.monsters.get(monster);
        let (old_x, old_y) = (m.believed_hero_x, m.believed_hero_y);
        // Pet knows your smell; grabber still has hold of you; monsters which
        // know where you are don't suddenly forget, if you haven't moved away.
        if m.tameness != 0
            || self.hero.stuck_to == Some(monster)
            || (old_x, old_y) == (hero.x, hero.y)
        {
            let m = self.monsters.get_mut(monster);
            (m.believed_hero_x, m.believed_hero_y) = (hero.x, hero.y);
            return;
        }
        let t = self.monster_type_of(monster);
        let unseen = !m.can_see || (self.hero_invisible() && !t.perceives());
        let displaced =
            self.hero_displaced() && t.index != i32::from(crate::tables::ids::PM_DISPLACER_BEAST);
        let spread: i32 = if self.underwater() {
            1
        } else if unseen {
            // Xorns can smell quantities of valuable metal like that in solid
            // gold coins, treat as seen.
            let smells = t.index == i32::from(PM_XORN) && self.money_count() != 0;
            i32::from(!smells)
        } else if displaced {
            if self.vision.could_see(old_x, old_y) {
                2
            } else {
                1
            }
        } else {
            0
        };
        let mut guess = hero;
        // Without something like the following, invisibility and displacement
        // are too powerful.
        let finds = spread == 0
            || if unseen {
                self.rng.below(3) == 0
            } else {
                displaced && self.rng.below(4) == 0
            };
        if !finds {
            let m = self.monsters.get(monster);
            let (x, y) = (m.x, m.y);
            for _ in 0..200 {
                let target_x = hero.x - spread as i16 + self.rng.below(2 * spread + 1) as i16;
                let target_y = hero.y - spread as i16 + self.rng.below(2 * spread + 1) as i16;
                let fits = is_on_map(target_x, target_y)
                    && (spread == 2 || (target_x, target_y) != (x, y))
                    && ((target_x, target_y) == (hero.x, hero.y)
                        || t.passes_walls()
                        || self.accessible(target_x, target_y)
                        || (self.closed_door(target_x, target_y)
                            && (self
                                .can_ooze(crate::monster::traits::Creature::Monster(monster))
                                || self.can_turn_to_fog(monster))))
                    && self.vision.could_see(target_x, target_y);
                if fits {
                    guess = Coord {
                        x: target_x,
                        y: target_y,
                    };
                    break;
                } // Else, after 200 tries, it knows.
            }
        }
        let m = self.monsters.get_mut(monster);
        (m.believed_hero_x, m.believed_hero_y) = (guess.x, guess.y);
    }

    /// The gold the hero carries.
    /// C: hack.c:money_cnt()
    pub(crate) fn money_count(&self) -> i64 {
        let mut object = self.inventory;
        while let Some(o) = object {
            let item = self.objects.get(o);
            if item.class == crate::tables::ids::COIN_CLASS {
                return item.quantity;
            }
            object = item.next;
        }
        0
    }
}

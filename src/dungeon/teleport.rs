// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from teleport.c, monmove.c, mon.c and
// engrave.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Michael Allison, 2006.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Where a monster may be placed: the terrain tests from `dbridge.c`,
//! `monmove.c` and `hack.c`, and `good_position()`, `collect_coordinates()` and
//! `nearby_position()` from `teleport.c`.
//! C: teleport.c
//! C: monmove.c
//! C: mon.c

use crate::dungeon::level::{COLNO, ROWNO, Terrain};
use crate::game::Clock;
use crate::game::Hero;
use crate::game::{Game, LevelExtras};
use crate::monster::Monster;
use nethack_data::support::coord::Coord;
use nethack_data::tables::MonsterCreationFlags;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// What [`Game::relocate_monster_with`] says.
/// C: RLOC_NONE and the other `RLOC_*`
pub(crate) const RLOC_NONE: u32 = 0;
pub(crate) const RLOC_ERR: u32 = 1;
pub(crate) const RLOC_MSG: u32 = 2;
pub(crate) const RLOC_NOMSG: u32 = 4;

impl Game {
    /// `on_scary_square()` for a monster not made yet, from its species alone.
    /// C: teleport.c:goodpos_onscary()
    fn good_position_on_scary(&self, x: i16, y: i16, species: Species) -> bool {
        use nethack_data::tables::ids::PM_MINOTAUR;
        let m = &self.catalog.monster_types[species.index()];
        if m.symbol == S_HUMAN || m.symbol == S_ANGEL || m.is_rider() || m.unique_corpse_statue() {
            return false;
        }
        if self.level.terrain_at(x, y) == Terrain::Altar && m.symbol == S_VAMPIRE {
            return true;
        }
        if self
            .level
            .object_kind_at(&self.objects, SCR_SCARE_MONSTER, x, y)
        {
            return true;
        }
        let hero_level = self.hero.level;
        if self.topology.in_hell(hero_level) || self.topology.in_endgame(hero_level) {
            return false;
        }
        if species == PM_MINOTAUR || !m.has_eyes() {
            return false;
        }
        self.level
            .engraving_text_at_strict(&self.clock, x, y, "Elbereth")
    }

    /// Whether (`x`, `y`) is a good place for monster `monster` (or, with
    /// `None`, for an object), with `GP_*` and `MM_*` flags.
    /// C: teleport.c:goodpos()
    pub(crate) fn good_position(
        &mut self,
        x: i16,
        y: i16,
        monster: Option<&Monster>,
        flags: MonsterCreationFlags,
    ) -> bool {
        let ignore_water = flags.contains(MM_IGNOREWATER);
        let ignore_lava = flags.contains(MM_IGNORELAVA);
        let check_scary = flags.contains(GP_CHECKSCARY);
        let allow_u = flags.contains(GP_ALLOW_U);
        let avoid_monsters = flags.contains(GP_AVOID_MONPOS);
        if !is_on_map(x, y) {
            return false;
        }
        // What engulfs the hero is where they are.
        let engulfer = self.hero.stuck_to.filter(|_| self.hero.swallowed);
        let is_engulfer = monster.is_some_and(|m| engulfer == Some(m.id()));
        let is_steed = monster.is_some_and(|m| self.hero.steed == Some(m.id()));
        if !allow_u && self.hero.is_at(x, y) && !is_engulfer && !is_steed {
            return false;
        }
        if self.level.monster_at_position(x, y).is_some() && avoid_monsters {
            return false;
        }
        let mut monster_kind = None;
        if let Some(monster) = monster {
            if let Some(other) = self.level.monster_at_position(x, y)
                && (other.0 != monster.id || monster.worm_number != 0)
            {
                return false;
            }
            let monster_type = self.catalog.monster_types[monster.species.index()];
            monster_kind = Some(monster_type);
            if self.is_pool(x, y) && !ignore_water {
                return monster_type.is_swimmer()
                    || (!self.topology.is_named(self.hero.level, "water")
                        && !self.level.is_water_wall(x, y)
                        && self.monster_in_air(monster));
            } else if monster_type.symbol == S_EEL && self.rng.below(13) != 0 && !ignore_water {
                return false;
            } else if self.level.is_lava(x, y) && !ignore_lava {
                if monster_type.index == i32::from(PM_FLOATING_EYE.0) {
                    return false;
                }
                return self.monster_in_air(monster) || monster_type.likes_lava();
            }
            if monster_type.passes_walls() && self.level.may_pass_wall(x, y) {
                return true;
            }
            if monster_type.amorphous() && self.level.closed_door(x, y) {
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
        if !self.level.accessible(x, y)
            && !(self.is_pool(x, y) && ignore_water)
            && !(self.level.is_lava(x, y) && ignore_lava)
        {
            return false;
        }
        if self.level.object_kind_at(&self.objects, BOULDER, x, y)
            && !monster_kind.is_some_and(|m| m.throws_rocks())
        {
            return false;
        }
        // Avoiding monsters means one is being created.
        if avoid_monsters
            && self.level.is_exclusion_zone(
                crate::level_generation::special_level::LEVEL_REGION_NO_MONSTERS,
                x,
                y,
            )
        {
            return false;
        }
        true
    }

    /// The good position for a monster of type `monster_kind` closest to
    /// (`xx`, `yy`), choosing at random among equally close ones.
    /// C: teleport.c:enexto_core()
    pub(crate) fn nearby_position_core(
        &mut self,
        xx: i16,
        yy: i16,
        monster_kind: Species,
        flags: MonsterCreationFlags,
    ) -> Option<Coord> {
        let allow_center = flags.contains(GP_ALLOW_XY);
        let mut candidate_monster = Monster {
            species: Species(-1),
            ..Monster::default()
        };
        // No type: the hero's original one.
        let monster_kind = if monster_kind < Species(0) {
            self.hero.original_species
        } else {
            monster_kind
        };
        candidate_monster.set_monster_species(&self.catalog.monster_types, monster_kind);
        let near = self
            .level
            .collect_coordinates(&mut self.rng, xx, yy, 3, CC_NO_FLAGS);
        for spot in &near {
            if self.good_position(spot.x, spot.y, Some(&candidate_monster), flags) {
                return Some(*spot);
            }
        }
        let all = self
            .level
            .collect_coordinates(&mut self.rng, xx, yy, 0, CC_NO_FLAGS);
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
    pub(crate) fn nearby_position(&mut self, at: Coord, monster_kind: Species) -> Option<Coord> {
        let Coord { x: xx, y: yy } = at;
        self.nearby_position_core(xx, yy, monster_kind, GP_CHECKSCARY)
            .or_else(|| self.nearby_position_core(xx, yy, monster_kind, NO_MM_FLAGS))
    }

    /// C: teleport.c:enexto_gpflags()
    pub(crate) fn nearby_position_with_flags(
        &mut self,
        xx: i16,
        yy: i16,
        monster_kind: Species,
        flags: MonsterCreationFlags,
    ) -> Option<Coord> {
        self.nearby_position_core(xx, yy, monster_kind, GP_CHECKSCARY | flags)
            .or_else(|| self.nearby_position_core(xx, yy, monster_kind, flags))
    }
}

impl Level {
    /// C: engrave.c:sengr_at(), strictly.
    pub(crate) fn engraving_text_at_strict(&self, clock: &Clock, x: i16, y: i16, s: &str) -> bool {
        self.engraving_at(x, y).is_some_and(|i| {
            let engraving = &self.engravings[i];
            engraving.kind != crate::action::engrave::HEADSTONE
                && engraving.time <= clock.moves
                && nethack_data::support::util::compare_ignore_case(
                    engraving.actual.as_bytes(),
                    s.as_bytes(),
                ) == 0
        })
    }

    /// The map positions in rings of growing distance from (`center_x`, `center_y`),
    /// out to `max_radius` (0 for the whole map), each ring in random
    /// order unless `CC_UNSHUFFLED`.
    /// C: teleport.c:collect_coords()
    pub(crate) fn collect_coordinates(
        &self,
        rng: &mut GameRng,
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
                        || (skip_inaccessible && self.terrain_at(x16, y16) < Terrain::Pool)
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
                    let k = rng.below(n as i32) as usize;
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
}

use crate::dungeon::level::Level;
use crate::dungeon::level::is_on_map;
use crate::game::MonsterId;
use nethack_data::rng::GameRng;
use nethack_data::tables::MonsterType;

impl Game {
    /// C: teleport.c:rloc_pos_ok(), for a monster on the map.
    fn relocate_position_ok(&mut self, x: i16, y: i16, monster: MonsterId) -> bool {
        let fake = self.monsters.get(monster).clone();
        if !self.good_position(x, y, Some(&fake), GP_CHECKSCARY) {
            return false;
        }
        let m = self.monsters.get(monster);
        let (xx, yy) = (m.position.x, m.position.y);
        if xx == 0 {
            return self.arrival_position_ok(x, y, yy & 1 != 0, yy & 2 != 0);
        }
        // Keep shopkeepers and temple priests in their rooms.
        let room_no = self
            .level
            .cell(Coord { x, y })
            .expect("good_position() is false off the map")
            .room_no;
        if m.is_shopkeeper && self.in_own_shop(monster) {
            let shop_room = m
                .extensions
                .as_ref()
                .and_then(|x| x.shopkeeper.as_ref())
                .expect("in_own_shop() is false for a shopkeeper without its memory")
                .shop_room;
            if room_no != shop_room as u8 {
                return false;
            }
        } else if m.is_priest && self.in_own_temple(monster) {
            let shrine_room = m
                .extensions
                .as_ref()
                .and_then(|x| x.priest.as_ref())
                .expect("in_own_temple() is false for a priest without its memory")
                .shrine_room;
            if room_no != shrine_room as u8 {
                return false;
            }
        }
        self.level_extras.teleport_jump_allowed(xx, yy, x, y)
    }

    /// Whether a monster coming from another level, going `up` or down, may
    /// arrive at (`x`, `y`); `in_tower` if it was inside the Wizard's Tower.
    /// C: teleport.c:rloc_pos_ok(), for a migrating monster
    fn arrival_position_ok(&self, x: i16, y: i16, up: bool, in_tower: bool) -> bool {
        let within = |low_x, low_y, high_x, high_y| {
            (low_x..=high_x).contains(&x) && (low_y..=high_y).contains(&y)
        };
        let down = &self.level_extras.down_destination;
        if down.excluded_low_x != 0 && self.hero.is_wizards_tower_level(&self.topology) {
            // Inside xor not within.
            return in_tower
                == within(
                    down.excluded_low_x,
                    down.excluded_low_y,
                    down.excluded_high_x,
                    down.excluded_high_y,
                );
        }
        let area = if up {
            &self.level_extras.up_destination
        } else {
            down
        };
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
        let (x, y) = (m.position.x, m.position.y);
        let mut spot = start;
        if !is_on_map(spot.x, spot.y) {
            spot = Coord { x, y };
            if !is_on_map(x, y) {
                spot = self.hero.position;
            }
        }
        if !self.options.wizard_mode {
            return None;
        }
        let name = self.monster_name_never_it(monster);
        self.print_message(&format!("Teleport {name} @ <{x},{y}> where?"));
        let goal = format!("where to teleport {name}");
        if self.get_position(&mut spot, false, Some(&goal)) >= 0 && !self.hero.is_at(spot.x, spot.y)
        {
            let is_good = match position_flags {
                None => self.relocate_position_ok(spot.x, spot.y, monster),
                Some(flags) => {
                    let it = self.monsters.get(monster).clone();
                    // C passes its `RLOC_*` flags to goodpos() as they are.
                    let flags = MonsterCreationFlags::from_bits_retain(flags);
                    self.good_position(spot.x, spot.y, Some(&it), flags)
                }
            };
            let query = format!("<{x},{y}> is not considered viable; force anyway?");
            if is_good || self.ask_yes_or_no(&query) == b'y' {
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
        use nethack_data::tables::ids::{
            CC_INCL_CENTER, CC_SKIP_INACCS, CC_SKIP_MONS, CC_UNSHUFFLED, NO_MM_FLAGS,
        };
        if self.monsters.get(monster).is_wizard && self.monsters.get(monster).position.x != 0 {
            // The Wizard, not just arriving. If he teleports away to heal, try
            // the up staircase, to block the hero's escaping before he's healed.
            let here = self.hero.position;
            let stairs = if !self.in_wizards_tower(here) {
                self.level.stairway_for_wizard(&self.hero, false, true)
            } else if self
                .level
                .stairway_for_wizard(&self.hero, true, false)
                .is_none()
            {
                // Bottom of the tower.
                self.level.stairway_for_wizard(&self.hero, true, true)
            } else {
                self.level.stairway_for_wizard(&self.hero, true, false)
            };
            let at = stairs.unwrap_or(Coord { x: 0, y: 0 });
            let wizard = self.monsters.get(monster).clone();
            if self.good_position(at.x, at.y, Some(&wizard), NO_MM_FLAGS) {
                self.relocate_monster_to_with(monster, at, flags);
                return true;
            }
        }
        let m = self.monsters.get(monster);
        let here = m.position;
        if self.options.instance_flags.monster_teleport_control
            && here.x != 0
            && let Some(to) = self.ask_monster_destination(monster, here, None)
        {
            self.relocate_monster_to_with(monster, to, flags);
            return true;
        }
        for _ in 0..50 {
            let x = self.rng.roll(COLNO as i32 - 1) as i16;
            let y = self.rng.below(ROWNO as i32) as i16;
            if self.relocate_position_ok(x, y, monster) {
                self.relocate_monster_to_with(monster, Coord { x, y }, flags);
                return true;
            }
        }
        // Try harder: every candidate spot, shuffled here.
        let mut collect_flags = CC_INCL_CENTER | CC_UNSHUFFLED | CC_SKIP_MONS;
        if !self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .passes_walls()
        {
            collect_flags |= CC_SKIP_INACCS;
        }
        let mut candy = self.level.collect_coordinates(
            &mut self.rng,
            COLNO as i16 / 2,
            ROWNO as i16 / 2,
            0,
            collect_flags,
        );
        let mut backup = None;
        let n = candy.len();
        for i in 0..n {
            let j = self.rng.below((n - i) as i32) as usize;
            if j > 0 {
                candy.swap(i, i + j);
            }
            let Coord { x, y } = candy[i];
            if self.relocate_position_ok(x, y, monster) {
                self.relocate_monster_to_with(monster, Coord { x, y }, flags);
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
        self.relocate_monster_to_with(monster, Coord { x, y }, flags);
        true
    }

    /// Puts monster `monster` at `at`, without a message.
    /// C: teleport.c:rloc_to()
    pub(crate) fn relocate_monster_to(&mut self, monster: MonsterId, at: Coord) {
        self.relocate_monster_to_with(monster, at, RLOC_NOMSG);
    }

    /// Puts monster `monster` at `at`, from wherever it was, saying so as
    /// `flags` (`RLOC_*`) ask.
    /// C: teleport.c:rloc_to_core()
    /// C: teleport.c:rloc_to_flag()
    /// C: monmove.c:mon_track_clear()
    pub(crate) fn relocate_monster_to_with(&mut self, monster: MonsterId, at: Coord, flags: u32) {
        let Coord { x, y } = at;
        use nethack_data::tables::ids::STRAT_APPEARMSG;
        let m = self.monsters.get(monster);
        let (old_x, old_y) = (m.position.x, m.position.y);
        if (x, y) == (old_x, old_y) && self.level.monster_at_position(x, y) == Some(monster) {
            return; // That was easy.
        }
        let in_shop = m.is_shopkeeper && self.in_own_shop(monster);
        let mut appears = m.strategy.intersects(STRAT_APPEARMSG);
        let tells = !self.level_generation.making_level
            && (flags & RLOC_MSG != 0 || appears)
            && flags & RLOC_NOMSG == 0;
        let mut reappears = false;
        if old_x != 0 {
            // "Pick up" monster.
            if tells && self.can_spot_monster(monster) {
                if self.display.vision.could_see(x, y) || self.senses_monster(monster) {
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
        self.monsters.place_monster(&mut self.level, monster, x, y); // Put monster down.
        self.level.update_monster_regions(&self.monsters, monster);
        if self.monsters.get(monster).worm_number != 0 {
            self.place_worm_tail_randomly(monster, Coord { x, y }); // Now put down tail.
        }
        if self.hero.stuck_to == Some(monster) {
            if self.hero.swallowed {
                self.hero_on_new_position(x, y);
                self.check_special_room(false);
                self.redraw_screen();
            } else if !self.monsters.monster_next_to_hero(&self.hero, monster) {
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
        if in_shop && !self.in_own_shop(monster) {
            self.anger_shopkeeper(monster);
        }
        // If a monster carrying shop goods teleports out of the shop, blame it
        // on the hero.
        let goods = self.monsters.get(monster).inventory;
        if let Some(first) = goods
            && !self.level_generation.making_level
            && !self.is_costly_spot(x, y)
        {
            let shopkeeper = self.owner_of(first, old_x, old_y);
            let peaceful = shopkeeper.is_none_or(|s| !self.monsters.is_angry(s));
            for object in self.objects.object_chain(goods) {
                if self.objects.get(object).no_charge {
                    self.objects.get_mut(object).no_charge = false;
                } else if shopkeeper.is_some_and(|s| self.monsters.bill_index(object, s).is_some())
                {
                    self.steal_from_shop(object, old_x, old_y, peaceful, false);
                }
            }
        }
        // If hero is busy, maybe stop occupation.
        if self.context.loop_state.occupation.is_some() {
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
        let (x, y) = (m.position.x, m.position.y);
        let hero = self.hero.position;
        let distance = nethack_data::support::util::distance_squared(Coord { x, y }, hero);
        let near = if distance <= 2 {
            Some(" next to you")
        } else if distance <= CLOSE {
            Some(" close by")
        } else {
            None
        };
        self.interface.set_message_location(x, y);
        // One chance only.
        self.monsters.get_mut(monster).strategy &= !nethack_data::tables::ids::STRAT_APPEARMSG;
        let line = if self.hero.stuck_to == Some(monster)
            && (hero.x, hero.y) != (self.hero.previous_position.x, self.hero.previous_position.y)
        {
            let name = self.monster_name(monster);
            format!("You and {name} teleport together.")
        } else if reappears && (self.display.vision.could_see(x, y) || self.senses_monster(monster))
        {
            let before =
                nethack_data::support::util::distance_squared(Coord { x: old.0, y: old.1 }, hero);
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
            let verb = if self.hero.blind() {
                "arrives"
            } else {
                "appears"
            };
            let place = near.unwrap_or("");
            format!("{name} {suddenly}{verb}{place}!")
        };
        self.print_message(&line);
        // Wand discovery only happens if a message is delivered.
        if self.context.loop_state.current_wand.is_some_and(|w| {
            self.objects.get(w).kind == nethack_data::tables::ids::WAN_TELEPORTATION
        }) {
            self.make_known(nethack_data::tables::ids::WAN_TELEPORTATION);
        }
    }
}

impl Level {
    /// The stairs or ladder within this dungeon that the Wizard would go to.
    /// C: teleport.c:stairway_find_forwiz()
    fn stairway_for_wizard(&self, hero: &Hero, is_ladder: bool, up: bool) -> Option<Coord> {
        self.stairs
            .iter()
            .find(|s| {
                s.is_ladder == is_ladder
                    && s.up == up
                    && s.destination.dungeon == hero.level.dungeon
            })
            .map(|s| s.position)
    }
}

impl LevelExtras {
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
}

impl Game {
    /// Whether monster `monster` cannot teleport on this level.
    /// C: teleport.c:noteleport_level()
    /// C: teleport.c:m_blocks_teleporting()
    /// C: mon.c:get_iter_mons()
    pub(crate) fn no_teleport_level(&self, monster: crate::game::MonsterId) -> bool {
        self.no_teleport_level_for(&self.monsters.monster_type_of(&self.catalog, monster))
    }

    /// Whether a creature of type `monster_type` cannot teleport on this
    /// level.
    /// C: teleport.c:noteleport_level()
    pub(crate) fn no_teleport_level_for(&self, monster_type: &MonsterType) -> bool {
        // The demon court in Gehennom keeps others from teleporting.
        if self.hero.is_in_gehennom(&self.topology)
            && !(monster_type.is_demon_lord() || monster_type.is_demon_prince())
        {
            let blocked = self
                .monsters
                .monster_chain(self.level.monsters)
                .into_iter()
                .any(|id| {
                    let m = self.monsters.get(id);
                    // C DEADMONSTER() and mon_offmap()
                    let on_floor = m.hit_points >= 1 && m.state == 0;
                    on_floor
                        && (self.catalog.monster_types[m.species.index()].is_demon_lord()
                            || self.catalog.monster_types[m.species.index()].is_demon_prince())
                });
            if blocked {
                return true;
            }
        }
        (self.level.no_teleport && !monster_type.is_covetous())
            || self.level.stasis_until >= self.clock.moves
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level_generation::special_level::DestinationArea;

    /// C's tele_jump_ok() in teleport.c: with an excluded area in the down
    /// or up arrival region (its low x above 0), a jump may not cross the
    /// area's edge either way; the destination must be on the map.
    #[test]
    fn teleports_may_not_cross_an_arrival_region_edge() {
        let area = DestinationArea {
            excluded_low_x: 10,
            excluded_low_y: 5,
            excluded_high_x: 15,
            excluded_high_y: 8,
            ..DestinationArea::default()
        };
        let cases = [
            ((11, 6), (15, 8), true),
            ((11, 6), (16, 8), false),
            ((20, 2), (10, 5), false),
            ((20, 2), (30, 10), true),
            ((20, 2), (0, 10), false),
            ((20, 2), (30, 21), false),
        ];
        for (down, up) in [
            (area, DestinationArea::default()),
            (DestinationArea::default(), area),
        ] {
            let extras = LevelExtras {
                down_destination: down,
                up_destination: up,
                ..LevelExtras::default()
            };
            for ((x1, y1), (x2, y2), allowed) in cases {
                assert_eq!(
                    extras.teleport_jump_allowed(x1, y1, x2, y2),
                    allowed,
                    "({x1}, {y1}) to ({x2}, {y2})"
                );
            }
        }
        // Without an excluded area anywhere on the map goes.
        let extras = LevelExtras::default();
        assert!(extras.teleport_jump_allowed(11, 6, 16, 8));
    }
}

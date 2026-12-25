// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from dog.c, mon.c, restore.c and do.c. The
// Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Michael Allison, 2009.
// NetHack may be freely redistributed.  See license for details.

//! Monsters that change levels: those that come along with the hero, those
//! that arrive on their own, and what happens to the ones left behind
//! (`dog.c`, parts of `mon.c`, `restore.c` and `do.c`).
//!
//! C: dog.c
//! C: mon.c

use crate::dungeon::LevelAddress;
use crate::dungeon::level::Level;
use crate::dungeon::level::is_on_map;
use crate::dungeon::level::{COLNO, ROWNO};
use crate::dungeon::teleport::RLOC_NOMSG;
use crate::game::Hero;
use crate::game::{Game, MonsterId};
use crate::monster::MonsterStore;
use crate::monster::creation::{APPEARANCE_MONSTER, APPEARANCE_NOTHING};
use crate::monster::items::*;
use crate::monster::movement::NO_TRAP_FLAGS;
use crate::monster::{MON_LIMBO, MON_MIGRATING};
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ids::*;

/// C: MON_STILL_ARRIVING
const MON_STILL_ARRIVING: i64 = 0x100;

impl Game {
    /// Monsters next to the hero, who is leaving the level, come along if they
    /// follow; those with ties elsewhere stay within reach. With `pets_only`,
    /// for a final escape, only pets come, whatever kept them.
    /// C: dog.c:keepdogs()
    pub(crate) fn gather_followers(&mut self, pets_only: bool) {
        let hero = self.hero.position;
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(monster);
            if m.is_dead() {
                continue;
            }
            if pets_only {
                if m.tameness == 0 {
                    continue;
                }
                self.monsters.get_mut(monster).trapped = false;
                self.finish_monster_meal(monster);
                let m = self.monsters.get_mut(monster);
                m.sleeping = false;
                m.frozen_timeout = 0;
                m.can_move = true;
            }
            let m = self.monsters.get(monster);
            let steed = self.hero.steed == Some(monster);
            let (leashed, waiting) = (m.leashed, m.strategy.intersects(STRAT_WAITFORU));
            let able = !m.is_helpless();
            let follows = ((self.monsters.is_near_monster(monster, hero)
                && self.is_level_follower(monster))
                // The wiz will level t-port from anywhere to chase the amulet.
                || (self.hero.special_items.amulet && self.monsters.get(monster).is_wizard))
                && (able || steed)
                // Monster won't follow if it hasn't noticed you yet.
                && !waiting;
            if follows {
                if self.monsters.get(monster).trapped {
                    self.trigger_monster_trap(monster, NO_TRAP_FLAGS); // Try to escape.
                }
                if steed {
                    // Make sure steed is eligible to accompany hero.
                    let m = self.monsters.get_mut(monster);
                    m.trapped = false; // Escape trap.
                    m.eating_timeout = 0; // Terminate eating.
                    self.monster_drop_special_objects(monster); // Drop Amulet.
                } else if self.stays_behind(monster) {
                    if leashed {
                        let whose = if !self
                            .monsters
                            .monster_type_of(&self.catalog, monster)
                            .humanoid()
                        {
                            "Its"
                        } else if self.monsters.get(monster).female {
                            "Her"
                        } else {
                            "His"
                        };
                        self.print_message(&format!("{whose} leash suddenly comes loose."));
                        self.unleash_monster(monster, false);
                    }
                    continue;
                }
                // Prepare to take it off the map.
                let segments = self.monster_leave(monster);
                self.release_monster(monster);
                let moves = self.clock.moves;
                let next = self.off_level_lists.following_pets;
                let m = self.monsters.get_mut(monster);
                m.next = next;
                m.position = Coord { x: 0, y: 0 }; // mx == 0 implies migrating.
                m.worm_number = segments;
                m.last_move = moves;
                self.off_level_lists.following_pets = Some(monster);
            } else if self.monsters.stays_accessible(&self.hero, monster) {
                let here = self.hero.level;
                self.migrate_to_level(monster, here, MIGR_EXACT_XY);
            } else if leashed {
                // This can happen if your quest leader ejects you from the
                // "home" level while a leashed pet isn't next to you.
                let whose =
                    crate::object::names::grammar::possessive(&self.monster_name_upper(monster));
                self.print_message(&format!("{whose} leash goes slack."));
                self.unleash_monster(monster, false);
            }
        }
    }

    /// Whether `monster`, who would follow the hero, is kept from it.
    /// C: dog.c:keepdogs()
    fn stays_behind(&mut self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        let (eating, trapped) = (m.eating_timeout != 0, m.trapped);
        let seen = self.can_see_monster(monster);
        if eating || trapped {
            if seen {
                let name = self.monster_name_upper(monster);
                let how = if eating { "eating" } else { "trapped" };
                self.print_monster_message(Some(monster), &format!("{name} is still {how}."));
            }
            true
        } else if self.monsters.monster_has_amulet(&self.objects, monster) {
            if seen {
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} seems very disoriented for a moment."));
            }
            true
        } else {
            false
        }
    }

    /// Places the monsters arriving with the hero or migrating here.
    /// C: dog.c:losedogs()
    pub(crate) fn place_arriving_monsters(&mut self) {
        let mut failed = Vec::new();
        // Monsters kept accessible from other levels go back to their places
        // first, so that those accompanying the hero can't steal them.
        self.place_migrating_monsters(true, &mut failed);
        // Pets and any others who accompany the hero.
        while let Some(monster) = self.off_level_lists.following_pets {
            self.off_level_lists.following_pets = self.monsters.get(monster).next;
            self.monster_arrives(monster, true, &mut failed);
        }
        // Time for migrating monsters to arrive.
        self.place_migrating_monsters(false, &mut failed);
        self.failed_arrivals_wait(failed);
    }

    /// Puts any monsters who couldn't arrive back among the migrating ones;
    /// true if there are none.
    /// C: dog.c:losedogs()
    fn failed_arrivals_wait(&mut self, mut failed: Vec<MonsterId>) -> bool {
        let none = failed.is_empty();
        while let Some(monster) = failed.pop() {
            let next = self.level.monsters;
            self.monsters.get_mut(monster).next = next;
            self.level.monsters = Some(monster);
            self.monster_into_limbo(monster);
        }
        none
    }

    /// Those bound for this level arrive: the ones that keep their exact place
    /// if `exact`, else the others.
    fn place_migrating_monsters(&mut self, exact: bool, failed: &mut Vec<MonsterId>) {
        let here = self.hero.level;
        for monster in self
            .monsters
            .monster_chain(self.off_level_lists.migrating_monsters)
        {
            let m = self.monsters.get(monster);
            if m.believed_hero_position
                != (Coord {
                    x: here.dungeon,
                    y: here.level,
                })
                || (m.track[0].x == MIGR_EXACT_XY) != exact
            {
                continue;
            }
            let next = m.next;
            if self.off_level_lists.migrating_monsters == Some(monster) {
                self.off_level_lists.migrating_monsters = next;
            } else {
                let previous = self
                    .monsters
                    .monster_chain(self.off_level_lists.migrating_monsters)
                    .into_iter()
                    .find(|&p| self.monsters.get(p).next == Some(monster))
                    .expect(
                        "the monster is still in the list: only those placed before it left it",
                    );
                self.monsters.get_mut(previous).next = next;
            }
            self.monster_arrives(monster, false, failed);
        }
    }

    /// `monster` arrives on the hero's level, with the hero or on its own; if
    /// there is no room it goes into `failed`.
    /// C: dog.c:mon_arrive()
    fn monster_arrives(
        &mut self,
        monster: MonsterId,
        with_hero: bool,
        failed: &mut Vec<MonsterId>,
    ) {
        let next = self.level.monsters;
        let m = self.monsters.get_mut(monster);
        m.state &= !crate::monster::TERRAIN_FALLOUT_MASK; // Shouldn't be set anyway.
        m.state |= MON_STILL_ARRIVING;
        m.next = next;
        self.level.monsters = Some(monster);
        // Baby long worms have no tail.
        let segments = i32::from(self.monsters.get(monster).worm_number);
        let number = if self.monsters.get(monster).species == PM_LONG_WORM {
            self.level.free_worm_number()
        } else {
            0
        };
        self.monsters.get_mut(monster).worm_number = number;
        if number != 0 {
            self.level.init_worm(&self.monsters, monster, segments);
        }
        let hero = self.hero.position;
        let m = self.monsters.get_mut(monster);
        // Some monsters might need to do something special upon arrival _after_
        // the current level has been fully set up; see dochug().
        m.strategy |= STRAT_ARRIVE;
        m.state &= !(MON_MIGRATING | MON_LIMBO);
        // Make sure mnexto(rloc_to(set_apparxy())) doesn't use stale data.
        m.believed_hero_position = Coord {
            x: hero.x,
            y: hero.y,
        };
        let [how, place, from] = [m.track[0], m.track[1], m.track[2]];
        m.track = Default::default();
        let from = LevelAddress {
            dungeon: from.x,
            level: from.y,
        };
        // restore_shapeshifter() waits until the monster is on the map,
        // because reverting to its normal shape redisplays it there: in case
        // Protection_from_shape_changers is different now from when it went
        // onto the migrating monsters list.
        if self.hero.steed == Some(monster) {
            // The steed is already at the hero's spot.
            self.restore_shapeshifter(monster);
            self.monsters.get_mut(monster).state &= !MON_STILL_ARRIVING;
            return; // Don't place steed on the map.
        }
        if with_hero {
            // When a monster accompanies you, sometimes it will arrive at your
            // intended destination and you'll end up next to that spot.
            let m = self.monsters.get(monster);
            let odds = if m.tameness != 0 {
                10
            } else if m.peaceful {
                5
            } else {
                2
            };
            if self.level.monster_at_position(hero.x, hero.y).is_none() && self.rng.below(odds) == 0
            {
                self.relocate_monster_to(monster, hero);
            } else {
                self.move_monster_next_to_with(monster, RLOC_NOMSG);
            }
            // Moving it next to the hero might have put it in limbo.
            if self.monsters.get(monster).position.x != 0 {
                self.restore_shapeshifter(monster);
            }
            self.monsters.get_mut(monster).state &= !MON_STILL_ARRIVING;
            return;
        }

        // The monster arrived on this level independently of the player. Heal
        // it for time spent in limbo.
        let mut wander = 0;
        let away = self.clock.moves - 1 - self.monsters.get(monster).last_move;
        if away > 0 {
            self.monster_catches_up(monster, away);
            // Let monster move a bit on new level.
            wander = away.min(8) as i16;
        }
        let stairs = |g: &Self, ladder: Option<bool>| {
            g.level
                .stairs
                .iter()
                .find(|s| s.destination == from && ladder.is_none_or(|l| s.is_ladder == l))
                .map_or(place, |s| s.position)
        };
        let mut at = match how.x {
            MIGR_APPROX_XY => place,
            MIGR_EXACT_XY => {
                wander = 0;
                place
            }
            MIGR_WITH_HERO => hero,
            MIGR_STAIRS_UP | MIGR_STAIRS_DOWN => stairs(self, Some(false)),
            MIGR_LADDER_UP | MIGR_LADDER_DOWN => stairs(self, Some(true)),
            MIGR_SSTAIRS => stairs(self, None),
            MIGR_PORTAL if self.topology.in_endgame(self.hero.level) => {
                // There is no arrival portal for endgame levels.
                let area = self.level_extras.up_destination;
                let pick = |g: &mut Self, low: i16, high: i16| {
                    g.rng
                        .range(i32::from(high) - i32::from(low) + 1, low.into())
                        as i16
                };
                let at = Coord {
                    x: pick(self, area.low_x, area.high_x),
                    y: pick(self, area.low_y, area.high_y),
                };
                // Only a damaged file's area gives a place off the map, where
                // C would put the monster: it goes anywhere instead.
                if is_on_map(at.x, at.y) {
                    at
                } else {
                    Coord { x: 0, y: 0 }
                }
            }
            MIGR_PORTAL => {
                // Find the arrival portal.
                self.level
                    .traps
                    .iter()
                    .find(|t| i32::from(t.kind) == MAGIC_PORTAL)
                    .map_or(Coord { x: 0, y: 0 }, |t| t.position)
            }
            _ => Coord { x: 0, y: 0 },
        };
        if self.monsters.get(monster).migration_flags & i64::from(LEFTOVERS) != 0 {
            // Pick up the rest of what waits for its kind.
            self.deliver_object_to_monster(monster, true);
        }
        if at.x != 0 && wander != 0 {
            at = self.level.wander_from(&mut self.rng, at, wander);
        }
        let m = self.monsters.get_mut(monster);
        m.position = Coord { x: 0, y: how.y };
        let placed = if at.x != 0 {
            self.move_monster_near(monster, at, RLOC_NOMSG)
        } else {
            self.relocate_monster_with(monster, RLOC_NOMSG)
        };
        if !placed {
            self.release_monster(monster);
            failed.push(monster);
        } else {
            self.restore_shapeshifter(monster);
        }
        self.monsters.get_mut(monster).state &= !MON_STILL_ARRIVING;
    }

    /// A `monster` taken from the migrating ones arrives near the hero: false
    /// if there is no room, which sends it into limbo.
    /// C: dog.c:mon_arrive()
    pub(super) fn monster_joins_hero(&mut self, monster: MonsterId) -> bool {
        let mut failed = Vec::new();
        self.monster_arrives(monster, false, &mut failed);
        self.failed_arrivals_wait(failed)
    }

    /// Moves `monster` to `at`, or near it if that is no good place,
    /// after moving any monster there away; false if there is no room.
    /// C: mon.c:mnearto()
    pub(crate) fn move_monster_to(&mut self, monster: MonsterId, at: Coord, flags: u32) -> bool {
        let Coord { x, y } = at;
        let other = self.level.monster_at_position(x, y);
        if other == Some(monster) {
            return true;
        }
        if let Some(other) = other {
            // Take the other off the map; it might end up returning at once.
            self.monster_leaving_level(other);
            let m = self.monsters.get_mut(other);
            m.position = Coord { x: 0, y: 0 };
            m.state &= !crate::monster::TERRAIN_FALLOUT_MASK;
            m.state |= crate::monster::MON_OFFMAP;
        }
        let moved = self.move_monster_near(monster, Coord { x, y }, flags);
        if let Some(other) = other
            && (!moved || !self.move_monster_near(other, Coord { x, y }, flags))
        {
            self.deal_with_overcrowding(other);
        }
        moved
    }

    /// Moves `monster` to `at` or near it; false if there is no room.
    /// C: mon.c:mnearto(), leaving any monster there alone
    pub(super) fn move_monster_near(&mut self, monster: MonsterId, at: Coord, flags: u32) -> bool {
        let Coord { x, y } = at;
        let m = self.monsters.get(monster).clone();
        if m.position == (Coord { x, y }) && self.level.monster_at_position(x, y) == Some(monster) {
            return true;
        }
        let mut to = Coord { x, y };
        if !self.good_position(x, y, Some(&m), NO_MM_FLAGS) {
            match self.nearby_position(Coord { x, y }, m.species) {
                Some(c) if is_on_map(c.x, c.y) => to = c,
                _ => return false,
            }
        }
        self.relocate_monster_to_with(monster, to, flags);
        true
    }

    /// There is no room for `monster`, which will come back to this level.
    /// C: mon.c:m_into_limbo()
    /// C: mon.c:migrate_mon()
    pub(crate) fn monster_into_limbo(&mut self, monster: MonsterId) {
        self.monsters.get_mut(monster).state |= MON_LIMBO;
        if self.monsters.get(monster).position.x != 0 {
            self.unstick_monster(monster);
            self.monster_drop_special_objects(monster);
        }
        let here = self.hero.level;
        self.migrate_to_level(monster, here, MIGR_APPROX_XY);
    }

    /// There is no room for `monster` on the level.
    /// C: mon.c:deal_with_overcrowding()
    pub(super) fn deal_with_overcrowding(&mut self, monster: MonsterId) {
        if self.topology.in_endgame(self.hero.level) {
            self.monster_crowds_out_another(monster);
        } else {
            self.monster_into_limbo(monster);
        }
    }

    /// `monster` has spent `turns` away from the hero.
    /// C: dog.c:mon_catchup_elapsed_time()
    pub(super) fn monster_catches_up(&mut self, monster: MonsterId, turns: i64) {
        let turns = turns.min(i64::from(i16::MAX) - 1) as i32;
        let pass = |left: i32| match left {
            0 => 0,
            left => (left - turns).max(1), // Final decrement in movemon().
        };
        let m = self.monsters.get_mut(monster);
        // Might stop being afraid, blind or frozen.
        m.blinded_timeout = pass(i32::from(m.blinded_timeout)) as _;
        m.frozen_timeout = pass(i32::from(m.frozen_timeout)) as _;
        m.flee_timeout = pass(i32::from(m.flee_timeout)) as _;
        // Might recover from temporary trouble.
        if m.trapped && self.rng.below(turns + 1) > 40 / 2 {
            self.monsters.get_mut(monster).trapped = false;
        }
        if self.monsters.get(monster).confused && self.rng.below(turns + 1) > 50 / 2 {
            self.monsters.get_mut(monster).confused = false;
        }
        if self.monsters.get(monster).stunned && self.rng.below(turns + 1) > 10 / 2 {
            self.monsters.get_mut(monster).stunned = false;
        }
        // Might finish eating or be able to use special ability again.
        let eating = self.monsters.get(monster).eating_timeout;
        if eating != 0 {
            if turns > eating {
                self.finish_monster_meal(monster);
            } else {
                self.monsters.get_mut(monster).eating_timeout = (eating - turns) as _;
            }
        }
        let m = self.monsters.get_mut(monster);
        m.special_attack_timeout = (m.special_attack_timeout - turns).max(0);
        // Reduce tameness for every 150 moves you are separated.
        let tameness = i32::from(m.tameness);
        if tameness != 0 {
            let wilder = (turns + 75) / 150;
            if tameness > wilder {
                m.tameness = (tameness - wilder) as _; // Less tame.
            } else if tameness > self.rng.below(wilder) {
                self.monsters.get_mut(monster).tameness = 0; // Untame.
            } else {
                let m = self.monsters.get_mut(monster);
                m.tameness = 0;
                m.peaceful = false; // Hostile!
            }
        }
        // Check to see if it would have died as a pet; if so, go wild instead of
        // dying the next time we call dog_move().
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if (t.carnivorous() || t.herbivorous())
            && let Some(hungry) = self
                .monsters
                .tame_pet_memory(monster)
                .map(|p| p.hungry_time)
            && ((self.clock.moves > hungry + 500 && self.monsters.get(monster).hit_points < 3)
                || self.clock.moves > hungry + 750)
        {
            let m = self.monsters.get_mut(monster);
            m.tameness = 0;
            m.peaceful = false;
        }
        let m = self.monsters.get(monster);
        if m.tameness == 0 && m.leashed {
            self.impossible("catching up for leashed monster?");
            self.unleash_monster(monster, false);
        }
        // Recover lost hit points.
        let healed = if t.regenerates() { turns } else { turns / 20 };
        self.monsters.heal_monster(monster, healed, 0);
        let moves = self.clock.moves;
        self.monsters.get_mut(monster).last_move = moves;
    }

    /// Protection from shape changers may be different now from when `monster`
    /// was last on the level.
    /// C: mon.c:restore_cham()
    pub(super) fn restore_shapeshifter(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        if !self.hero.protected_from_shape_changers() && !m.cancelled {
            if m.shapeshifter_species == NON_PM {
                // Chameleon doesn't change shape here, just gets allowed to.
                let kind =
                    crate::monster::shapechange::shapeshifter_of(m.species).unwrap_or(NON_PM);
                self.monsters.get_mut(monster).shapeshifter_species = kind;
            }
            return;
        }
        // Force chameleon or mimic to revert to its natural shape.
        self.revert_to_natural_shape(monster);
    }

    /// Shapechangers are stuck in their natural shape, now that the hero is
    /// protected from them.
    /// C: mon.c:rescham()
    pub(crate) fn freeze_shape_changers(&mut self) {
        for monster in self.monsters.monster_chain(self.level.monsters) {
            if !self.monsters.get(monster).is_dead() {
                self.revert_to_natural_shape(monster);
            }
        }
    }

    /// Shapechangers may change again, now that the hero has lost protection.
    /// C: mon.c:restartcham()
    /// C: mon.c:m_restartcham()
    pub(crate) fn release_shape_changers(&mut self) {
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get_mut(monster);
            if m.is_dead() {
                continue;
            }
            if !m.cancelled {
                m.shapeshifter_species =
                    crate::monster::shapechange::shapeshifter_of(m.species).unwrap_or(NON_PM);
            }
            let (x, y, sleeping) = (m.position.x, m.position.y, m.sleeping);
            if sleeping && self.monsters.monster_type_of(&self.catalog, monster).symbol == S_MIMIC {
                self.set_mimic_appearance(monster);
                self.update_location(x, y);
            }
        }
    }

    /// Monster `monster` goes back to its natural shape, or stops posing as
    /// something.
    /// C: mon.c:normal_shape()
    pub(crate) fn revert_to_natural_shape(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        let natural = m.shapeshifter_species;
        if natural != NON_PM {
            let cancelled = m.cancelled;
            self.change_shape(monster, Some(natural), true, false);
            // Reverting might have killed it.
            if self.monsters.get(monster).is_dead() {
                return;
            }
            let m = self.monsters.get_mut(monster);
            m.shapeshifter_species = NON_PM;
            m.cancelled |= cancelled; // Newcham() may uncancel it.
            let (x, y) = (m.position.x, m.position.y);
            self.update_location(x, y);
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if t.is_were() && t.symbol != S_HUMAN {
            self.change_were(monster);
        }
        let m = self.monsters.get_mut(monster);
        let shape = m.appearance_kind();
        if shape != APPEARANCE_NOTHING {
            if m.eating_timeout != 0 {
                // Quickmimic: this terminates the meal early.
                self.finish_monster_meal(monster);
            } else {
                // Make revealed mimic fall asleep in lieu of shape change.
                if shape != APPEARANCE_MONSTER {
                    m.sleeping = true;
                }
                self.reveal_mimic(monster);
            }
        }
    }

    /// The monsters of a level the hero returns to after `turns` take their
    /// places again.
    /// C: restore.c:getlev()
    pub(crate) fn restore_level_monsters(
        &mut self,
        turns: i64,
        source: crate::persistence::restore::LevelSource,
    ) -> Result<(), crate::persistence::save_layout::SaveError> {
        use crate::persistence::restore::LevelSource;

        let bones = source == LevelSource::Bones;
        let passing_through = self.hero.level.level == 0
            || self.program.state.restoring == crate::game::Restoring::Levels;
        self.level.monster_at.iter_mut().for_each(|m| *m = None);
        for monster in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get_mut(monster);
            self.context.loop_state.pending_terrain_effects |=
                m.state & crate::monster::TERRAIN_FALLOUT_MASK;
            if bones {
                m.movement = 0;
            }
            if Some(monster) == self.hero.saved_steed {
                // The steed is on the level's list but off the map.
                self.hero.steed = self.hero.saved_steed.take();
                if !passing_through {
                    self.settle_restored_monster(monster, turns, bones);
                }
                continue;
            }
            if Some(monster) == self.hero.saved_stuck_to {
                let stuck_to = self.hero.saved_stuck_to.take();
                self.hero.set_stuck_to(&mut self.display, stuck_to);
            }
            let m = self.monsters.get(monster);
            let (x, y, undetected) = (m.position.x, m.position.y, m.undetected);
            // A guard who is away waits in the map's unused corner.
            if x < 0
                || x >= crate::dungeon::level::COLNO as i16
                || !(0..crate::dungeon::level::ROWNO as i16).contains(&y)
            {
                return Err(crate::persistence::save_layout::SaveError::Invalid(
                    "place of a monster",
                ));
            }
            self.monsters.place_monster(&mut self.level, monster, x, y);
            if self.monsters.get(monster).worm_number != 0 {
                self.level.place_worm_segments(&self.monsters, monster);
            }
            if undetected
                && self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .hides_under()
            {
                self.hide_under(monster);
            }
            if !passing_through {
                self.settle_restored_monster(monster, turns, bones);
            }
        }
        Ok(())
    }

    /// What happened to `monster` while the hero was away for `turns`, or what
    /// it makes of a new hero if it comes from `bones`.
    /// C: restore.c:getlev()
    fn settle_restored_monster(&mut self, monster: MonsterId, turns: i64, bones: bool) {
        if bones {
            // Its attitude is to the new character; shopkeepers will reset
            // based on name.
            if !self.monsters.get(monster).is_shopkeeper {
                let t = self.monsters.monster_type_of(&self.catalog, monster);
                let same_alignment = self.hero.alignment.kind.signum() == t.alignment.signum();
                let peaceful = (t.is_unicorn() && same_alignment)
                    || self.hero.peace_minded(&self.hero_extras, &mut self.rng, &t);
                self.monsters.get_mut(monster).peaceful = peaceful;
            }
            self.set_malign(monster);
        } else if turns > 0 {
            // Its hunger was read relative to now; it went on while away.
            let extensions = self.monsters.get_mut(monster).extensions.as_mut();
            if let Some(pet) = extensions.and_then(|x| x.pet.as_mut()) {
                pet.hungry_time = pet.hungry_time.wrapping_sub(turns);
            }
            // Regenerate monsters while on another level.
            self.monster_catches_up(monster, turns);
        }
        self.restore_shapeshifter(monster);
        // Give hiders a chance to hide before their next move.
        if bones || (turns > 0 && turns > i64::from(self.rng.roll(10))) {
            self.hide_monster(monster);
        }
    }

    /// The hero arrives where `monster` is; one of them moves.
    /// C: do.c:u_collide_m()
    pub(crate) fn hero_collides_with_monster(&mut self, monster: MonsterId) {
        // Randomly move you to an adjacent spot or else the monster to any
        // nearby location.
        let hero = self.hero.position;
        let species = self.hero.current_species;
        let aside = if self.rng.below(2) == 0 {
            self.nearby_position(hero, species)
                .filter(|c| (c.x - hero.x).abs() <= 1 && (c.y - hero.y).abs() <= 1)
        } else {
            None
        };
        if let Some(c) = aside {
            self.hero_on_new_position(c.x, c.y);
        } else {
            self.move_monster_next_to_with(monster, RLOC_NOMSG);
        }
        let at = self.hero.position;
        if self.options.wizard_mode && self.level.monster_at_position(at.x, at.y).is_some() {
            self.print_message("(monster in hero's way)");
        }
        if let Some(monster) = self.level.monster_at_position(at.x, at.y)
            && (!self.relocate_monster_with(monster, RLOC_NOMSG)
                || self.level.monster_at_position(at.x, at.y).is_some())
            && let Some(monster) = self.level.monster_at_position(at.x, at.y)
        {
            // No room to move it; send it away, to return later.
            self.monster_into_limbo(monster);
        }
    }

    /// Moves `monster` next to the hero.
    /// C: mon.c:mnexto()
    pub(crate) fn move_monster_next_to_with(&mut self, monster: MonsterId, flags: u32) {
        let hero = self.hero.position;
        if self.hero.steed == Some(monster) {
            // Keep your steed in sync with you instead.
            let m = self.monsters.get_mut(monster);
            m.position = Coord {
                x: hero.x,
                y: hero.y,
            };
            return;
        }
        let species = self.monsters.get(monster).species;
        match self.nearby_position(hero, species) {
            Some(c) if is_on_map(c.x, c.y) => {
                let mut to = c;
                if self.options.instance_flags.monster_teleport_control
                    && let Some(chosen) = self.ask_monster_destination(monster, c, Some(flags))
                {
                    to = chosen;
                }
                self.relocate_monster_to_with(monster, to, flags);
            }
            _ => self.deal_with_overcrowding(monster),
        }
    }
}

impl MonsterStore {
    /// Whether `monster` is kept at hand when the hero leaves it behind: the
    /// Wizard, so that his harassment can fetch him, and those with special
    /// attachment to a particular level when on some other level.
    /// C: dog.c:keep_mon_accessible()
    fn stays_accessible(&self, hero: &Hero, monster: MonsterId) -> bool {
        let here = hero.level;
        let m = self.get(monster);
        let extensions = m.extensions.as_ref();
        let shopkeeper_away = m.is_shopkeeper
            && extensions
                .and_then(|x| x.shopkeeper.as_ref())
                .is_some_and(|s| s.shop_level != here);
        let priest_away = m.is_priest
            && extensions
                .and_then(|x| x.priest.as_ref())
                .is_some_and(|p| p.shrine_level != here);
        let guard_away = m.is_guard
            && extensions
                .and_then(|x| x.guard.as_ref())
                .is_some_and(|g| g.level != here);
        m.is_wizard || shopkeeper_away || priest_away || guard_away
    }
}

impl Level {
    /// Where a monster that has moved about for `turns` since it came to `at`
    /// may be; (0, 0) for anywhere.
    /// C: dog.c:mon_arrive()
    fn wander_from(&mut self, rng: &mut GameRng, at: Coord, turns: i16) -> Coord {
        if let Some(&room) = self.in_rooms(at.x, at.y, None).first() {
            // Somexy() handles irregular rooms.
            let room = usize::from(room) - crate::level_generation::caves::ROOMOFFSET;
            return self
                .random_room_spot_by_index(room, rng)
                .unwrap_or(Coord { x: 0, y: 0 });
        }
        // Not in a room.
        let low = (at.x - turns).max(1);
        let high = (at.x + turns).min(COLNO as i16 - 1);
        let x = rng.range(i32::from(high - low), i32::from(low)) as i16;
        let low = (at.y - turns).max(0);
        let high = (at.y + turns).min(ROWNO as i16 - 1);
        let y = rng.range(i32::from(high - low), i32::from(low)) as i16;
        Coord { x, y }
    }
}

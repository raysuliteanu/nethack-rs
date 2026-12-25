// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mon.c, light.c, monmove.c, hack.c,
// mkobj.c and calendar.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Dean Luick, 1994
// Copyright (c) Michael Allison, 2006.
// Copyright (c) Michael Allison, 2007.
// Copyright (c) Robert Patrick Rankin, 1991
// NetHack may be freely redistributed.  See license for details.

//! The monsters' side of the move loop (`mon.c`): movement allotments, the
//! monster turn, and what water, lava and time do to monsters.
//!
//! C: mon.c

use crate::dungeon::level::is_on_map;
use crate::dungeon::level::{ROWNO, Terrain};
use crate::dungeon::teleport::{RLOC_MSG, RLOC_NOMSG};
use crate::game::{Clock, Game, Hero, MonsterId};
use crate::game_loop::NORMAL_SPEED;
use crate::monster::MON_MIGRATING;
use crate::monster::creation::{
    APPEARANCE_FURNITURE, APPEARANCE_MONSTER, APPEARANCE_NOTHING, APPEARANCE_OBJECT,
};
use crate::monster::death::XKILL_NOMSG;
use crate::monster::traits::Creature;
use nethack_data::support::coord::Coord;
use nethack_data::support::util::distance_squared;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

impl Game {
    /// Lets each monster with enough movement act; true if any could.
    /// C: mon.c:movemon()
    /// C: mon.c:iter_mons_safe()
    /// C: light.c:any_light_source()
    pub(crate) fn move_monsters(&mut self) -> bool {
        self.context.loop_state.somebody_can_move = false;
        // A copy of the list: monsters may join or leave it meanwhile.
        for monster in self.monsters.monster_chain(self.level.monsters) {
            if self.move_one_monster(monster) {
                break;
            }
        }
        if !self.level_extras.lights.is_empty() {
            // In case a monster moved with a light source.
            self.display.vision.full_recalc = true;
        }
        // Reset object bypasses after the last monster moved.
        if self.context.action.bypasses {
            self.clear_bypasses();
        }
        self.context.clear_split_objects();
        self.free_dead_monsters();
        // A monster may have sent the hero to another level.
        if self.hero.level_change_flags != 0 {
            self.do_deferred_level_change();
            self.context.loop_state.somebody_can_move = false;
        }
        self.context.loop_state.somebody_can_move
    }

    /// Gives monster `monster` its move, if it has enough movement; true to
    /// stop moving monsters, because the hero is leaving the level.
    /// C: mon.c:movemon_singlemon()
    fn move_one_monster(&mut self, monster: MonsterId) -> bool {
        if self.hero.level_change_flags != 0 {
            self.context.loop_state.somebody_can_move = false;
            return true;
        }
        let m = self.monsters.get(monster);
        // A vault guard that has left the map still extends its corridor.
        if m.is_parked() && m.state & MON_MIGRATING == 0 {
            if self.clock.moves > m.last_move {
                self.move_guard(monster);
                self.monsters.get_mut(monster).last_move = self.clock.moves;
            }
            self.monsters.get_mut(monster).movement = 0;
            return false;
        }
        if m.is_dead() || m.is_off_map() {
            self.monsters.get_mut(monster).movement = 0;
            return false;
        }
        self.monster_every_turn_effect(Creature::Monster(monster));
        let m = self.monsters.get_mut(monster);
        if i32::from(m.movement) < NORMAL_SPEED {
            return false;
        }
        m.movement -= NORMAL_SPEED as i16;
        if i32::from(m.movement) >= NORMAL_SPEED {
            self.context.loop_state.somebody_can_move = true;
        }
        if self.display.vision.full_recalc {
            self.recalculate_vision(0);
        }
        // Reset object bypasses before the monster's action.
        if self.context.action.bypasses {
            self.clear_bypasses();
        }
        self.context.clear_split_objects();
        if self.monster_in_liquid(monster) {
            return false;
        }
        // Put on or take off gear, unless the hero is close.
        let m = self.monsters.get(monster);
        if m.worn_mask.contains(WornSlots::SPECIAL) {
            let far = distance_squared(m.position, m.believed_hero_position) > 3 * 3;
            if m.peaceful || m.tameness != 0 || far {
                let m = self.monsters.get_mut(monster);
                m.worn_mask &= !WornSlots::SPECIAL;
                let worn_before = m.worn_mask;
                self.monster_wear(monster, false);
                let m = self.monsters.get(monster);
                if m.worn_mask != worn_before || !m.can_move {
                    return false;
                }
            }
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if t.is_hider() {
            if self.hide_again(monster) {
                return false;
            }
            let m = self.monsters.get(monster);
            if matches!(
                m.appearance_kind(),
                APPEARANCE_FURNITURE | APPEARANCE_OBJECT
            ) || m.undetected
            {
                return false;
            }
        } else if t.symbol == S_EEL
            && !self.monsters.get(monster).undetected
            && (self.monsters.get(monster).fleeing
                || !self.monsters.monster_next_to_hero(&self.hero, monster))
            && !self.can_see_monster(monster)
            && self.rng.below(4) == 0
            && self.hide_under(monster)
        {
            return false;
        }
        // Conflict makes monsters fight whatever is near.
        if self.hero.conflict()
            && !self.monsters.get(monster).is_wizard
            && self.monster_sees_hero(monster)
        {
            let m = self.monsters.get(monster);
            let (x, y) = (m.position.x, m.position.y);
            if self.display.vision.can_see_location(x, y)
                && self.monsters.monster_distance_to_hero(&self.hero, monster)
                    <= BOLT_LIM * BOLT_LIM
                && self.fight_any_monster(monster)
            {
                return false;
            }
        }
        self.monster_acts_watched(monster, true);
        false
    }

    /// Updates each monster's timed troubles for the new turn.
    /// C: mon.c:mcalcdistress()
    /// C: mon.c:iter_mons()
    pub(crate) fn monster_distress(&mut self) {
        let mut next = self.level.monsters;
        while let Some(monster) = next {
            let m = self.monsters.get(monster);
            next = m.next;
            if !m.is_dead() && !m.is_off_map() {
                self.one_monster_distress(monster);
            }
        }
    }

    /// Updates monster `monster`'s timed troubles for the new turn.
    /// C: mon.c:m_calcdistress()
    fn one_monster_distress(&mut self, monster: MonsterId) {
        // Must check non-moving monsters once a turn in case they managed to
        // end up in water or lava.
        if self.monsters.monster_type_of(&self.catalog, monster).speed == 0 {
            if self.display.vision.full_recalc {
                self.recalculate_vision(0);
            }
            if self.monster_in_liquid(monster) {
                return;
            }
        }
        self.regenerate_monster(monster, false);
        // Possibly polymorph shapechangers and lycanthropes.
        if self.monsters.get(monster).shapeshifter_species >= LOW_PM {
            self.maybe_shift_shape(monster);
        }
        self.maybe_change_were(monster);
        // Gradually time out temporary problems.
        let m = self.monsters.get_mut(monster);
        if m.blinded_timeout != 0 {
            m.blinded_timeout -= 1;
            if m.blinded_timeout == 0 {
                m.can_see = true;
            }
        }
        if m.frozen_timeout != 0 {
            m.frozen_timeout -= 1;
            if m.frozen_timeout == 0 {
                m.can_move = true;
                m.timed_sleep = false;
            }
        }
        if m.flee_timeout != 0 {
            m.flee_timeout -= 1;
            if m.flee_timeout == 0 {
                m.fleeing = false;
            }
        }
    }

    /// Heals monster `monster` as a turn passes, and with `digest_meal` goes
    /// on with its meal.
    /// C: monmove.c:mon_regen()
    fn regenerate_monster(&mut self, monster: MonsterId, digest_meal: bool) {
        if self.clock.moves % 20 == 0
            || self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .regenerates()
        {
            self.monsters.heal_monster(monster, 1, 0);
        }
        let m = self.monsters.get_mut(monster);
        if m.special_attack_timeout != 0 {
            m.special_attack_timeout -= 1;
        }
        if digest_meal && m.eating_timeout != 0 {
            m.eating_timeout -= 1;
            if m.eating_timeout <= 0 {
                self.finish_monster_meal(monster);
            }
        }
    }

    /// Marks monster `monster`, which was of type `old` (`None` if it was
    /// not there before), to face the liquid it is in at the start of the
    /// monsters' next move; true if that is new.
    /// C: mon.c:maybe_set_terrain_effects()
    pub(crate) fn maybe_set_terrain_effects(
        &mut self,
        monster: MonsterId,
        old: Option<nethack_data::tables::MonsterType>,
    ) -> bool {
        use crate::monster::{CANDROWN_VS_LIQUID, NONFLYER_VS_LIQUID};
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let position = self.monsters.get(monster).position;
        let (x, y) = (position.x, position.y);
        let mut changed = false;
        if self.is_pool(x, y)
            || self.topology.is_water_plane(self.hero.level)
            || self.level.is_lava(x, y)
            || self.level.terrain_at(x, y) == Terrain::Fountain
        {
            let steed_aloft =
                self.hero.steed == Some(monster) && (self.flying() || self.hero.levitation());
            let above_water = (t.is_flyer() || t.is_floater()) && !steed_aloft;
            let was_above_water =
                old.is_some_and(|o| (o.is_flyer() || o.is_floater()) && !steed_aloft);
            if !above_water {
                changed = old.is_none() || above_water != was_above_water;
                self.context.loop_state.pending_terrain_effects |= NONFLYER_VS_LIQUID;
                self.monsters.get_mut(monster).state |= NONFLYER_VS_LIQUID;
            }
            if !t.cant_drown() {
                if !changed {
                    changed = old.is_none_or(|o| o.cant_drown() != t.cant_drown());
                }
                self.context.loop_state.pending_terrain_effects |= CANDROWN_VS_LIQUID;
                self.monsters.get_mut(monster).state |= CANDROWN_VS_LIQUID;
            }
        }
        changed
    }

    /// Monsters that changed, marked by `maybe_set_terrain_effects()`, face
    /// the liquid they are in.
    /// C: mon.c:terrain_effects()
    pub(crate) fn terrain_effects(&mut self) {
        use crate::monster::{CANDROWN_VS_LIQUID, NONFLYER_VS_LIQUID, TERRAIN_FALLOUT_MASK};
        for monster in self.monsters.monster_chain(self.level.monsters) {
            if !self.monsters.contains(monster) {
                continue;
            }
            let state = self.monsters.get(monster).state;
            if state & TERRAIN_FALLOUT_MASK != 0 {
                if !self.monsters.get(monster).is_dead()
                    && state & (NONFLYER_VS_LIQUID | CANDROWN_VS_LIQUID) != 0
                {
                    self.monster_in_liquid(monster);
                }
                // Always cleared, even for a dead monster.
                if self.monsters.contains(monster) {
                    self.monsters.get_mut(monster).state &= !TERRAIN_FALLOUT_MASK;
                }
            }
        }
    }

    /// What water or lava where monster `monster` is does to it; true if it
    /// died.
    /// C: mon.c:minliquid()
    pub(crate) fn monster_in_liquid(&mut self, monster: MonsterId) -> bool {
        // The hero's pet may drown out of sight.
        self.options.instance_flags.sad_feeling =
            self.monsters.get(monster).tameness != 0 && !self.can_see_monster(monster);
        let died = self.monster_in_liquid_core(monster);
        self.options.instance_flags.sad_feeling = false;
        died
    }

    /// C: mon.c:minliquid_core()
    fn monster_in_liquid_core(&mut self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster);
        let (x, y, species) = (m.position.x, m.position.y, m.species);
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let creature = Creature::Monster(monster);
        let water_wall = self.level.is_water_wall(x, y);
        let water_level = self.topology.is_named(self.hero.level, "water");
        let aloft = t.is_flyer() || t.is_floater();
        let in_pool = self.is_pool(x, y) && (!aloft || water_level);
        let in_lava = self.level.is_lava(x, y) && !aloft;
        let in_fountain = self.level.terrain_at(x, y) == Terrain::Fountain;
        // A flying hero's steed stays above it.
        if self.hero.steed == Some(monster)
            && (self.flying() || self.hero.levitation())
            && !water_wall
        {
            return false;
        }
        // Gremlin multiplying won't go on forever since the hit points keep
        // going down, and when it gets to 1 hit point the clone fails.
        if species == PM_GREMLIN && (in_pool || in_fountain) && self.rng.below(3) != 0 {
            if self.split_monster(creature, None).is_some() {
                self.dry_up_fountain(x, y, false);
            }
            if in_pool {
                let inventory = self.monsters.get(monster).inventory;
                self.water_damage_chain(inventory, false);
            }
            return false;
        } else if species == PM_IRON_GOLEM && in_pool && self.rng.below(5) == 0 {
            let damage = self.rng.dice(2, 6);
            if self.display.vision.can_see_location(x, y) {
                let name = self.monster_name_upper(monster);
                self.print_monster_message(Some(monster), &format!("{name} rusts."));
            }
            let m = self.monsters.get_mut(monster);
            m.hit_points -= damage;
            if m.max_hit_points > damage {
                m.max_hit_points -= damage;
            }
            if m.is_dead() {
                self.monster_dies(monster);
                if self.monsters.get(monster).is_dead() {
                    return true;
                }
            }
            let inventory = self.monsters.get(monster).inventory;
            self.water_damage_chain(inventory, false);
            return false;
        }

        if in_lava {
            // Lava effects much as water effects.
            if t.is_clinger() || t.likes_lava() {
                return false;
            }
            // Not fair...?  Hero doesn't automatically teleport away from
            // lava, just from water.
            if t.can_teleport()
                && !self.teleport_restricted(monster)
                && self.relocate_monster_with(monster, RLOC_MSG)
            {
                return false;
            }
            let seen = self.display.vision.can_see_location(x, y);
            if !self.resists_fire(creature) {
                if seen {
                    let how = match t.on_fire(&t.attacks[0]) {
                        "boiling" => "boils away",
                        "melting" => "melts away",
                        _ => "burns to a crisp",
                    };
                    let name = self.monster_name_upper(monster);
                    self.print_monster_message(Some(monster), &format!("{name} {how}."));
                }
                // Unlike fire -> melt ice -> pool, there's no way for the hero
                // to create lava beneath a monster, so the !mon_moving case
                // is not expected to happen.
                if self.context.action.monster_moving {
                    self.kill_monster(monster);
                } else {
                    self.hero_kills_monster(monster, XKILL_NOMSG);
                }
            } else {
                let m = self.monsters.get_mut(monster);
                m.hit_points -= 1;
                if m.is_dead() {
                    if seen {
                        let name = self.monster_name_upper(monster);
                        self.print_monster_message(
                            Some(monster),
                            &format!("{name} surrenders to the fire."),
                        );
                    }
                    self.kill_monster(monster);
                } else if seen {
                    let name = self.monster_name_upper(monster);
                    self.print_monster_message(Some(monster), &format!("{name} burns slightly."));
                }
            }
            if self.monsters.get(monster).is_dead() {
                return true;
            }
            // Life-saved, or changed into something that survives.
            let m = self.monsters.get(monster).clone();
            if !self.monster_in_air(&m)
                && !self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .likes_lava()
            {
                self.fire_damage_chain(m.inventory, false, false, m.position);
                if !self.relocate_monster_with(monster, RLOC_MSG) {
                    self.deal_with_overcrowding(monster);
                }
            }
            return false;
        } else if in_pool || water_wall {
            // Most monsters drown in pools. Flooders, swimmers and clingers
            // don't; water walls stop clingers too.
            if !(water_wall || !t.is_clinger()) || t.cant_drown() {
                return false;
            }
            // Like the hero with teleportitis, it teleports away if it can.
            if t.can_teleport()
                && !self.teleport_restricted(monster)
                && self.relocate_monster_with(monster, RLOC_MSG)
            {
                return false;
            }
            if self.display.vision.can_see_location(x, y) {
                if self.context.action.monster_moving {
                    let name = self.monster_name_upper(monster);
                    self.print_monster_message(Some(monster), &format!("{name} drowns."));
                } else {
                    // The hero used fire to melt ice that the monster was on.
                    let name = self.monster_name(monster);
                    self.you(&format!("drown {name}."));
                }
            }
            if self.hero.is_engulfing_hero(monster) {
                // This can happen after a purple worm plucks the hero off a
                // flying steed while over water.
                let (name, water) = self.in_call_order(
                    |g| g.monster_name_upper(monster),
                    |g| g.hero.hallucination_liquid(&g.program, &mut g.rng, "water"),
                );
                self.print_message(&format!(
                    "{name} sinks as {water} rushes in and flushes you out."
                ));
            }
            if self.context.action.monster_moving {
                self.monster_dies(monster);
            } else {
                self.hero_kills_monster(monster, XKILL_NOMSG);
            }
            if self.monsters.get(monster).is_dead() {
                return true;
            }
            let m = self.monsters.get(monster).clone();
            if !self.monster_in_air(&m) {
                self.water_damage_chain(m.inventory, false);
                if !self.relocate_monster_with(monster, RLOC_NOMSG) {
                    self.deal_with_overcrowding(monster);
                }
            }
            return false;
        } else if t.symbol == S_EEL && !water_level && !t.breathless() {
            // Out of water: eels get sluggish and weak, but as mhp gets lower
            // the rate of further loss slows down.
            let hit_points = self.monsters.get(monster).hit_points;
            if hit_points > 1 && self.rng.below(hit_points) > self.rng.below(8) {
                self.monsters.get_mut(monster).hit_points -= 1;
            }
            self.monster_flees(monster, 2, false, false);
        }
        false
    }

    /// A hiding monster out of the hero's sight may hide again; true if it
    /// did.
    /// C: mon.c:restrap()
    fn hide_again(&mut self, monster: MonsterId) -> bool {
        let m = self.monsters.get(monster).clone();
        let t = self.catalog.monster_types[m.species.index()];
        if m.cancelled
            || m.appearance_kind() != APPEARANCE_NOTHING
            || self
                .display
                .vision
                .can_see_location(m.position.x, m.position.y)
            || self.rng.below(3) != 0
            || self.hero.stuck_to == Some(monster)
        {
            return false;
        }
        // Can't hide while trapped, except in pits.
        let held = m.trapped
            && self.level.trap_at(m.position).is_some_and(|t| {
                !crate::dungeon::trap::is_pit(i32::from(self.level.traps[t].kind))
            });
        if held
            || (t.ceiling_hider() && !self.topology.has_ceiling(self.hero.level))
            || (self.senses_monster(monster)
                && self.monsters.monster_next_to_hero(&self.hero, monster))
        {
            return false;
        }
        if t.symbol == S_MIMIC {
            if m.sleeping || m.frozen_timeout != 0 {
                // The mimic needs to be awake to disguise itself.
                return false;
            }
            self.set_mimic_appearance(monster);
            true
        } else if self.level.terrain_at(m.position.x, m.position.y) == Terrain::Room {
            self.monsters.get_mut(monster).undetected = true;
            true
        } else {
            false
        }
    }

    /// Hides newly arrived monster `monster` if it can hide, as if the hero
    /// could not see it.
    /// C: mon.c:hide_monst()
    pub(super) fn hide_monster(&mut self, monster: MonsterId) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let hides_under = t.hides_under() || t.symbol == S_EEL;
        let m = self.monsters.get(monster);
        if !(t.is_hider() || hides_under) || m.undetected || m.appearance_kind() != 0 {
            return;
        }
        let (x, y) = (m.position.x, m.position.y);
        let seen = self.display.vision.could_see_bits_at(x, y);
        // Override vision, forcing hero to be unable to see monster's spot.
        let hidden = seen & !(crate::display::vision::IN_SIGHT | crate::display::vision::COULD_SEE);
        self.display.vision.set_could_see_bits_at(x, y, hidden);
        if t.is_hider() {
            self.hide_again(monster);
        }
        // Try again if a mimic missed its 1/3 chance to hide.
        if t.symbol == S_MIMIC && self.monsters.get(monster).appearance_kind() == 0 {
            self.hide_again(monster);
        }
        self.display.vision.set_could_see_bits_at(x, y, seen);
        if hides_under {
            self.hide_under(monster);
        }
    }

    /// The monster at (`x`, `y`), or the hero, may have lost its hiding
    /// place.
    /// C: mon.c:maybe_unhide_at()
    pub(crate) fn maybe_unhide_at(&mut self, x: i16, y: i16) {
        let monster = self.level.monster_at_position(x, y);
        let (creature, undetected, trapped) = match monster {
            Some(id) => {
                let m = self.monsters.get(id);
                (Creature::Monster(id), m.undetected, m.trapped)
            }
            None if self.hero.hero_at(x, y) => (
                Creature::Hero,
                self.hero.undetected,
                self.hero.trap_turns != 0,
            ),
            None => return,
        };
        if !undetected {
            return;
        }
        let t = self.creature_type(creature);
        let objects = self.level.objects_at[x as usize * ROWNO + y as usize];
        let exposed = t.hides_under()
            && (trapped
                || objects.is_none_or(|o| !self.objects.can_hide_under_object(&self.level, o)));
        if exposed || (t.symbol == S_EEL && !self.is_pool(x, y)) {
            match monster {
                Some(id) => {
                    self.hide_under(id);
                }
                None => {
                    self.hero_hide_under();
                }
            }
        }
    }

    /// Monster `monster`'s movement for a turn: its speed, adjusted for being
    /// slowed or hasted, and with `m_moving` randomly rounded to a
    /// multiple of `NORMAL_SPEED`.
    /// C: mon.c:mcalcmove()
    pub(crate) fn monster_movement(&mut self, monster: MonsterId, m_moving: bool) -> i16 {
        let m = self.monsters.get(monster);
        let mut movement = i32::from(self.catalog.monster_types[m.species.index()].speed);
        if m.speed == crate::object::worn::MSLOW {
            // Slowing works better against faster monsters.
            if movement < NORMAL_SPEED {
                movement = (2 * movement + 1) / 3;
            } else {
                movement = 4 + movement / 3;
            }
        } else if m.speed == crate::object::worn::MFAST {
            movement = (4 * movement + 2) / 3;
        }
        if self.hero.steed == Some(monster)
            && self.hero.gallop_turns != 0
            && self.context.action.multi_turn_move
        {
            // 1.5 times, with more variance.
            movement = (if self.rng.below(2) != 0 { 4 } else { 5 }) * movement / 3;
        }
        if m_moving {
            // Randomly round to a multiple of NORMAL_SPEED, so that free
            // turns cannot be predicted.
            let movement_rest = movement % NORMAL_SPEED;
            movement -= movement_rest;
            if self.rng.below(NORMAL_SPEED) < movement_rest {
                movement += NORMAL_SPEED;
            }
        }
        movement as i16
    }

    /// Notes the monsters the hero sees up close for the first time.
    /// C: mon.c:see_nearby_monsters()
    pub(crate) fn see_nearby_monsters(&mut self) {
        if self.hero.hallucination() || (self.hero.blind() && !self.hero.blind_telepathy()) {
            return;
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        for x in hero_x - 1..=hero_x + 1 {
            for y in hero_y - 1..=hero_y + 1 {
                if !is_on_map(x, y) {
                    continue;
                }
                let Some(monster) = self.level.monster_at_position(x, y) else {
                    continue;
                };
                let m = self.monsters.get(monster);
                let species = if m.appearance_kind() == APPEARANCE_MONSTER {
                    m.appearance as usize
                } else {
                    m.species.index()
                };
                if self.catalog.monster_vitals[species].seen_up_close {
                    continue;
                }
                let on_head = (x, y) == (m.position.x, m.position.y);
                if self.can_see_monster(monster)
                    || (self.monsters.get(monster).undetected && self.senses_monster(monster))
                {
                    self.context.projectile_position = Coord { x, y };
                    self.context.not_on_head = !on_head;
                    self.see_monster_close_up(monster, false);
                }
            }
        }
    }

    /// Whether a hostile monster the hero can see is next to the hero.
    /// C: hack.c:monster_nearby()
    pub(crate) fn monster_nearby(&mut self) -> bool {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        for x in hero_x - 1..=hero_x + 1 {
            for y in hero_y - 1..=hero_y + 1 {
                if !is_on_map(x, y) || self.hero.hero_at(x, y) {
                    continue;
                }
                let Some(monster) = self.level.monster_at_position(x, y) else {
                    continue;
                };
                let m = self.monsters.get(monster);
                let disguised = matches!(
                    m.appearance_kind(),
                    APPEARANCE_FURNITURE | APPEARANCE_OBJECT
                );
                let t = self.monsters.monster_type_of(&self.catalog, monster);
                if !disguised
                    && (self.hero.hallucination() || (!m.peaceful && !t.has_no_attacks()))
                    && (!t.is_hider() || !m.undetected)
                    && !m.is_helpless()
                    && !self.is_scary_square(hero_x, hero_y, monster)
                    && self.can_spot_monster(monster)
                {
                    return true;
                }
            }
        }
        false
    }

    /// Frees objects whose deletion was deferred; the port defers none.
    /// C: mkobj.c:dobjsfree()
    pub(crate) fn free_dead_objects(&mut self) {}
}

impl Clock {
    /// Whether it is night by the clock.
    /// C: calendar.c:night()
    pub(crate) fn night(&self) -> bool {
        nethack_data::support::calendar::night(
            &nethack_data::support::calendar::LocalTime::from_epoch(self.now),
        )
    }
}

impl Hero {
    /// C macro: youprop.h:Blind_telepat
    pub(crate) fn blind_telepathy(&self) -> bool {
        let p = self.properties[nethack_data::tables::ids::TELEPAT];
        p.intrinsic != 0 || !p.extrinsic.is_empty()
    }
}

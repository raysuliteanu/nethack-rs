// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from makemon.c and potion.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Monsters growing up, and dividing in two (`makemon.c`).
//!
//! C: makemon.c

use crate::dungeon::level::is_on_map;
use crate::game::{Game, MonsterId};
use crate::monster::MonsterExtensions;
use crate::monster::monster_type::little_to_big;
use crate::monster::names::species_name;
use crate::object::names::grammar::an;
use nethack_data::support::coord::Coord;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

impl Game {
    /// Gremlin or mold `creature` multiplies, perhaps from the heat of
    /// `attacker`; its hit points are cut in half.
    /// C: potion.c:split_mon()
    pub(crate) fn split_monster(
        &mut self,
        creature: crate::monster::traits::Creature,
        attacker: Option<crate::monster::traits::Creature>,
    ) -> Option<MonsterId> {
        use crate::monster::traits::Creature;
        use crate::object::names::grammar::possessive;
        let reason = match attacker {
            None => String::new(),
            Some(Creature::Hero) => " from your heat".to_owned(),
            Some(Creature::Monster(m)) => {
                format!(" from {} heat", possessive(&self.monster_name(m)))
            }
        };
        let Creature::Monster(monster) = creature else {
            let hero = &mut self.hero;
            hero.polymorph_hit_points =
                hero.polymorph_hit_points.min(hero.polymorph_max_hit_points);
            let clone = self.clone_hero()?;
            let half = self.hero.polymorph_max_hit_points / 2;
            self.monsters.get_mut(clone).max_hit_points = half;
            self.hero.polymorph_max_hit_points -= half;
            self.display.state.update_status = true;
            self.you(&format!("multiply{reason}!"));
            return Some(clone);
        };
        let m = self.monsters.get_mut(monster);
        m.hit_points = m.hit_points.min(m.max_hit_points); // Sanity precaution.
        if m.hit_points <= 1 {
            return None;
        }
        let clone = self.clone_monster(monster, 0, 0)?;
        // Dividing max by 2 can't result in it being less than current.
        let half = self.monsters.get(monster).max_hit_points / 2;
        self.monsters.get_mut(clone).max_hit_points = half;
        self.monsters.get_mut(monster).max_hit_points -= half;
        if self.can_spot_monster(monster) {
            let name = self.monster_name_upper(monster);
            self.print_message(&format!("{name} multiplies{reason}!"));
        }
        Some(clone)
    }

    /// Monster `monster` gains from killing `victim`, or from a potion or
    /// wraith corpse without one, and may grow into a bigger form; false if
    /// it died of it.
    /// C: makemon.c:grow_up()
    pub(crate) fn grow_up_monster(
        &mut self,
        monster: MonsterId,
        victim: Option<MonsterId>,
    ) -> bool {
        // Monster died after killing enemy but before calling this function;
        // currently possible if killing a gas spore.
        if self.monsters.get(monster).is_dead() {
            return false;
        }
        // Note: none of the monsters with special hit point calculations have
        // both little and big forms (killer bee can't grow into queen bee by
        // just killing things).
        let m = self.monsters.get(monster).clone();
        let old = m.species;
        let t = self.catalog.monster_types[old.index()];
        let new = if old == PM_KILLER_BEE && victim.is_none() {
            PM_QUEEN_BEE
        } else {
            Species(little_to_big(i32::from(old.0)) as i16)
        };
        let new_level = i32::from(self.catalog.monster_types[new.index()].level);
        let (hit_point_threshold, mut level_limit, max_increase, increase);
        if let Some(victim) = victim {
            // Killed a monster. The HP threshold is the maximum number of hit
            // points for the current level; once exceeded, a level will be
            // gained. Possible bug: if somehow the hit points are already
            // higher than that, monster will gain a level without any
            // increase in HP.
            hit_point_threshold = if m.level == 0 {
                4
            } else if t.is_golem() {
                (m.max_hit_points / 10 + 1) * 10 - 1
            } else if self.hero.is_home_elemental(&self.topology, &t) {
                i32::from(m.level) * 8 * 3
            } else {
                i32::from(m.level) * 8 // Normal limit.
            };
            level_limit = 3 * i32::from(t.level) / 2; // Same as adj_lev().
            // If they can grow up, be sure the level is high enough for that.
            if old != new && new_level > level_limit {
                level_limit = new_level;
            }
            // Number of hit points to gain; unlike for the player, we put the
            // limit at the bottom of the next level rather than the top.
            let gain = self
                .rng
                .roll(i32::from(self.monsters.get(victim).level) + 1);
            max_increase = if m.max_hit_points + gain > hit_point_threshold + 1 {
                (hit_point_threshold + 1 - m.max_hit_points).max(0)
            } else {
                gain
            };
            increase = if max_increase > 1 {
                self.rng.below(max_increase)
            } else {
                0
            };
        } else {
            // A gain level potion or wraith corpse; always go up a level
            // unless already at maximum (49 is hard upper limit except for
            // demon lords, who start at 50 and can't go any higher).
            max_increase = self.rng.roll(8);
            increase = max_increase;
            hit_point_threshold = 0; // Smaller than mhpmax.
            level_limit = 50; // Recalc below.
        }
        let m = self.monsters.get_mut(monster);
        m.max_hit_points += max_increase;
        m.hit_points += increase;
        if m.max_hit_points <= hit_point_threshold {
            return true; // Doesn't gain a level.
        }
        if t.is_player_monster() {
            level_limit = 30; // Same as player.
        } else if level_limit < 5 {
            level_limit = 5; // Arbitrary.
        } else if level_limit > 49 {
            level_limit = if t.level > 49 { 50 } else { 49 };
        }
        m.level += 1;
        if i32::from(m.level) >= new_level && new != old {
            let grown = self.catalog.monster_types[new.index()];
            let was_female = self.monsters.get(monster).female;
            let female = if grown.is_male() {
                false
            } else if grown.is_female() {
                true
            } else {
                was_female
            };
            if self.catalog.monster_vitals[new.index()]
                .flags
                .intersects(G_GENOD)
            {
                // Allow G_EXTINCT.
                if self.can_spot_monster(monster) {
                    let name = self.monster_name(monster);
                    let what = an(species_name(&grown, was_female));
                    let he = self.monster_he(monster);
                    let dies = if grown.nonliving() { "expires" } else { "dies" };
                    self.print_message(&format!("As {name} grows up into {what}, {he} {dies}!"));
                }
                // Keep it's data consistent with death as the new form.
                self.monsters
                    .get_mut(monster)
                    .set_monster_species(&self.catalog.monster_types, new);
                self.monster_dies(monster);
                return false;
            } else if self.can_spot_monster(monster) {
                // 3.6.1: Temporary (?) hack to fix growing into opposite
                // gender.
                let gender = if was_female && !female {
                    "male "
                } else if female && !was_female {
                    "female "
                } else {
                    ""
                };
                let what = an(&format!("{gender}{}", species_name(&grown, female)));
                let how = if female != was_female {
                    "changes into"
                } else if grown.humanoid() {
                    "becomes"
                } else {
                    "grows up into"
                };
                let name = self.monster_name_your_upper(monster);
                self.print_monster_message(Some(monster), &format!("{name} {how} {what}."));
            }
            let m = self.monsters.get_mut(monster);
            m.set_monster_species(&self.catalog.monster_types, new); // Preserve intrinsics.
            if m.shapeshifter_species == old && grown.is_shapeshifter() {
                // Vampire growing into vampire lord.
                m.shapeshifter_species = new;
            }
            let (x, y) = (m.position.x, m.position.y);
            self.update_location(x, y); // Color may change.
            let m = self.monsters.get_mut(monster);
            level_limit = i32::from(m.level); // Never undo increment.
            m.female = female; // Gender might be changing.
        }
        // Sanity checks.
        let m = self.monsters.get_mut(monster);
        if i32::from(m.level) > level_limit {
            m.level -= 1; // Undo increment.
            // HP might have been allowed to grow when it shouldn't.
            if m.max_hit_points == hit_point_threshold + 1 {
                m.max_hit_points -= 1;
            }
        }
        m.max_hit_points = m.max_hit_points.min(50 * 8); // Absolute limit.
        m.hit_points = m.hit_points.min(m.max_hit_points);
        true
    }

    /// A copy of monster `monster` at (`x`, `y`), or next to it if `x` is 0,
    /// with half its hit points.
    /// C: makemon.c:clone_mon()
    pub(crate) fn clone_monster(
        &mut self,
        monster: MonsterId,
        x: i16,
        y: i16,
    ) -> Option<MonsterId> {
        let original = self.monsters.get(monster).clone();
        // May be too weak or have been extinguished for population control.
        if original.hit_points <= 1
            || self.catalog.monster_vitals[original.species.index()]
                .flags
                .intersects(G_EXTINCT)
        {
            return None;
        }
        let (mut x, mut y) = if x == 0 {
            (original.position.x, original.position.y)
        } else {
            (x, y)
        };
        if !is_on_map(x, y) {
            self.impossible(&format!(
                "clone_mon trying to create a monster at <{x},{y}>?"
            ));
            return None;
        }
        if self.level.monster_at_position(x, y).is_some() {
            let spot = self.nearby_position(Coord { x, y }, original.species)?;
            (x, y) = (spot.x, spot.y);
            if self.level.monster_at_position(x, y).is_some() {
                return None;
            }
        }
        let mut copy = original.clone(); // Copy condition of old monster.
        copy.extensions = None;
        copy.next = self.level.monsters;
        copy.id = self.context.next_id(&mut self.rng);
        copy.position = Coord { x, y };
        copy.undetected = false;
        copy.trapped = false;
        copy.cloned = true;
        copy.inventory = None; // Objects don't clone.
        copy.leashed = false;
        copy.hit_points = original.hit_points / 2;
        self.monsters.get_mut(monster).hit_points -= copy.hit_points;
        // Since shopkeepers, guards, and priests will only be cloned if
        // they've been polymorphed away from their original forms, the clone
        // doesn't have room for the extra information.
        copy.is_shopkeeper = false;
        copy.is_guard = false;
        copy.is_priest = false;
        copy.track = Default::default();
        let clone = self.monsters.insert(copy);
        self.level.monsters = Some(clone);
        self.monsters.place_monster(&mut self.level, clone, x, y);
        let light = self
            .monsters
            .monster_type_of(&self.catalog, clone)
            .emits_light();
        if light != 0 {
            self.level_extras.new_light_source(
                &mut self.display,
                x,
                y,
                light as i16,
                crate::display::light::LS_MONSTER,
                crate::display::light::LightId::Monster(clone),
            );
        }
        // If the original is named, so is the clone.
        if let Some(name) = self.monsters.monster_given_name(monster).map(str::to_owned) {
            self.monsters.name_monster(clone, &name);
        } else if original.is_shopkeeper {
            let name = self.shopkeeper_name(monster);
            self.monsters.name_monster(clone, &name);
        }
        // Not all clones caused by player are tame or peaceful.
        if !self.context.action.monster_moving && original.peaceful {
            let luck = i32::from(self.hero.luck);
            let keeps = self.rng.below((2 + luck).max(2)) != 0;
            let c = self.monsters.get_mut(clone);
            if original.tameness != 0 {
                c.tameness = if keeps { original.tameness } else { 0 };
            } else {
                c.peaceful = keeps;
            }
        }
        let c = self.monsters.get(clone);
        let (is_minion, tameness, peaceful) = (c.is_minion, c.tameness, c.peaceful);
        if is_minion {
            // If guardian angel could be cloned (maybe after polymorph?),
            // replicate emin after it's been allocated.
            let mut minion = original.extensions.as_ref().and_then(|x| x.minion);
            if let Some(info) = minion.as_mut() {
                info.renegade = (info.alignment != self.hero.alignment.kind) ^ !peaceful;
            }
            self.monsters
                .get_mut(clone)
                .extensions
                .get_or_insert_with(|| Box::new(MonsterExtensions::default()))
                .minion = minion;
        } else if tameness != 0 {
            // `mtame` is how tame it is; the clone needs a pet's extension.
            self.monsters.get_mut(clone).tameness = 0; // Allow tamedog() to work.
            if self.tame_monster(clone, None, false) {
                let pet = original.extensions.as_ref().and_then(|x| x.pet);
                self.monsters
                    .get_mut(clone)
                    .extensions
                    .as_mut()
                    .expect("tame_monster() succeeded, which gives the clone its pet memory")
                    .pet = pet;
            }
        }
        self.set_malign(clone);
        self.update_location(x, y); // Display the new monster.
        Some(clone)
    }
}

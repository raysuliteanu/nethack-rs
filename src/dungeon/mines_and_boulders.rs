// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from trap.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Traps that set things flying or burning: land mines, rolling boulders and
//! fire.
//!
//! C: trap.c

use crate::combat::monster_attack::{LEFT_SIDE, RIGHT_SIDE};
use crate::dungeon::level::{Coord, Terrain};
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::movement::TrapResult;
use crate::monster::traits::Creature;
use crate::monster::trap::{FAILEDUNTRAP, FORCEBUNGLE, FORCETRAP};
use crate::object::names::grammar::an;
use crate::tables::ids::*;

/// C: tower_of_flame
const TOWER_OF_FLAME: &str = "tower of flame";
/// C: D_BROKEN
const D_BROKEN: u8 = 1;

/// A boulder that a trap sends rolling, and how the hero takes it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Launch {
    /// C: ROLL
    Plain,
    /// The hero knew of the trap.
    /// C: ROLL | LAUNCH_KNOWN
    Known,
    /// The hero does not see who set it off.
    /// C: ROLL | LAUNCH_UNSEEN
    Unseen,
}

impl Game {
    /// How much a land mine hurts `creature`: iron shoes protect against much
    /// of the damage.
    /// C: trap.c:trapeffect_landmine()
    fn mine_damage(&mut self, creature: Creature) -> i32 {
        let damage = self.rng.roll(16);
        let shod = self
            .creature_armor(creature, W_ARMF)
            .is_some_and(|boots| self.material(boots) == IRON);
        if shod { (damage + 3) / 4 } else { damage }
    }

    /// Land mine `trap` goes off under the hero.
    /// C: trap.c:trapeffect_landmine(), for the hero
    pub(crate) fn mine_explodes_under_hero(&mut self, trap: usize, flags: u32) {
        let damage = self.mine_damage(Creature::Hero);
        let (seen, own) = (
            self.level.traps[trap].seen,
            self.level.traps[trap].made_by_hero,
        );
        let whose = if own { "your" } else { "a" };
        let forced = flags & (FORCETRAP | FAILEDUNTRAP) != 0;
        let hero = self.hero.position;
        let mut lost_steed = None;
        if (self.levitation() || self.flying()) && !forced {
            if !seen && self.rng.below(3) != 0 {
                return;
            }
            self.feel_trap(trap);
            let how = if seen { "There is" } else { "You discover" };
            let what = if own {
                "the trigger of your mine"
            } else {
                "a trigger"
            };
            self.print_message(&format!("{how} {what} in a pile of soil below you."));
            if seen && self.rng.below(3) != 0 {
                return;
            }
            let how = if flags & FORCEBUNGLE != 0 {
                "Your inept attempt sets"
            } else {
                "The air currents set"
            };
            let what = if seen {
                format!("{whose} land mine")
            } else {
                "it".to_owned()
            };
            self.print_message(&format!("KAABLAMM!!!  {how} {what} off!"));
        } else {
            if self.loop_state.mine_exploding {
                return; // It killed the steed, and the hero landed on it.
            }
            self.feel_trap(trap);
            self.print_message(&format!("KAABLAMM!!!  You triggered {whose} land mine!"));
            let steed = self.hero.steed.map(|steed| self.monsters.get(steed).id);
            self.loop_state.mine_exploding = true;
            self.trap_affects_steed(trap, None);
            self.loop_state.mine_exploding = false;
            let saddle = self.object_kind_id_at(SADDLE, hero.x, hero.y);
            lost_steed = steed.zip(saddle);
            for side in [LEFT_SIDE, RIGHT_SIDE] {
                let turns = self.rng.range(35, 41);
                self.set_wounded_legs(side, turns);
            }
            self.exercise(A_DEX, false);
        }
        // Add a pit before the hero is hurt so bones won't keep the land mine.
        let t = &mut self.level.traps[trap];
        t.kind = PIT as u8;
        t.made_by_hero = false;
        let damage = self.maybe_half_physical_damage(damage);
        self.lose_hit_points(damage, "land mine");
        self.blow_up_mine(trap);
        if let Some((steed, saddle)) = lost_steed.filter(|_| self.hero.steed.is_none()) {
            self.keep_saddle_with_steed_corpse(steed, self.level.floor_objects, saddle);
        }
        self.update_location(hero.x, hero.y); // Update trap symbol.
        // Fall recursively into the pit...
        if let Some(pit) = self.trap_at(hero) {
            self.trigger_trap(pit, crate::monster::trap::RECURSIVETRAP);
        }
        self.fill_pit(hero.x, hero.y);
    }

    /// Land mine `trap` goes off under monster `monster`.
    /// C: trap.c:trapeffect_landmine(), for a monster
    pub(crate) fn mine_explodes_under_monster(
        &mut self,
        monster: MonsterId,
        trap: usize,
        flags: u32,
    ) -> TrapResult {
        /// C: MINE_TRIGGER_WT
        const TRIGGER_WEIGHT: i32 = 800 / 2;
        let damage = self.mine_damage(Creature::Monster(monster));
        let t = &self.level.traps[trap];
        let (at, seen, own) = (t.position, t.seen, t.made_by_hero);
        let whose = if own { "your" } else { "a" };
        let in_sight = self.can_see_monster(monster);
        // Heavier monsters are more likely to set off a land mine; on the
        // other hand, any monster lighter than the trigger weight is immune.
        let weight = self.monster_type_of(monster).corpse_weight as i32;
        if self.rng.below(weight + 1) < TRIGGER_WEIGHT {
            return TrapResult::Finished;
        }
        let m = self.monsters.get(monster);
        let (x, y) = (m.x, m.y);
        if self.monster_in_air(self.monsters.get(monster)) {
            if in_sight && !seen {
                let name = self.monster_name(monster);
                self.print_monster_message(
                    Some(monster),
                    &format!("A trigger appears in a pile of soil below {name}."),
                );
                self.see_trap(trap);
            }
            if self.rng.below(3) != 0 {
                return TrapResult::Finished;
            }
            if in_sight {
                self.update_location(x, y);
                let what = if seen { "a land mine" } else { "it" };
                self.print_message_the(&format!("air currents set {what} off!"));
            }
        } else if in_sight {
            self.update_location(x, y);
            let noise = if self.deaf() { "" } else { "KAABLAMM!!!  " };
            let name = self.monster_name_upper(monster);
            self.print_monster_message(
                Some(monster),
                &format!("{noise}{name} triggers {whose} land mine!"),
            );
        }
        if !in_sight && !self.deaf() {
            self.print_message("Kaablamm!  You hear an explosion in the distance!");
        }
        self.blow_up_mine(trap);
        // Explosion might have killed the monster already.
        let mut killed = self.monsters.get(monster).is_dead()
            || self.missile_hits_monster(0, monster, None, damage, false);
        if !killed {
            // Monsters recursively fall into new pit.
            killed = self.trigger_monster_trap(monster, flags | FORCETRAP) == TrapResult::Killed;
        }
        // A boulder may fill the new pit, crushing monster.
        self.fill_pit(at.x, at.y);
        killed |= self.monsters.get(monster).is_dead();
        if self.unconscious() {
            self.multi_turn = -1;
            self.loop_state.can_move_message = Some("The explosion awakens you!".to_owned());
        }
        self.trap_result(monster, killed)
    }

    /// Land mine `trap` blows up, leaving a pit.
    /// C: trap.c:blow_up_landmine()
    pub(crate) fn blow_up_mine(&mut self, trap: usize) {
        let at = self.level.traps[trap].position;
        let Coord { x, y } = at;
        let old = self.terrain_at(x, y);
        self.scatter_objects(x, y, 4);
        self.delete_engraving_at(x, y);
        self.wake_monsters_near(x, y, 400);
        if old == Terrain::Door {
            self.level.cell_mut(at).expect("on the map").door_flags = D_BROKEN;
        }
        if old == Terrain::DrawbridgeDown || self.is_drawbridge_wall(x, y) {
            // If under the portcullis, the bridge is adjacent.
            if let Some(span) = self.drawbridge_span(x, y) {
                self.destroy_drawbridge(span.x, span.y);
            }
        }
        // The trap could be gone if scattering blew up oil which melted ice.
        if let Some(trap) = self.trap_at(at) {
            let here = self.hero.level;
            if self.topology.is_named(here, "water") || self.topology.is_named(here, "air") {
                self.delete_trap(trap); // No pits here.
            } else {
                // Fill pit with water, if applicable.
                let filling = self.hole_filling(x, y, false);
                if filling != Terrain::Room {
                    self.level.cell_mut(at).expect("on the map").terrain = filling;
                    let seen = self.vision.can_see_location(x, y);
                    let message = seen.then_some("The hole fills with %s!");
                    self.liquid_flows(at, filling, Some(trap), message);
                } else {
                    let t = &mut self.level.traps[trap];
                    t.kind = PIT as u8; // Explosion creates a pit.
                    t.made_by_hero = false; // Resulting pit isn't yours.
                    self.see_trap(trap); // And it isn't concealed.
                }
            }
        }
        self.fill_pit(x, y);
        self.boulders_sink_in_liquid(x, y);
        self.recalculate_block_point(x, y);
        self.check_former_ice(at, old);
    }

    /// Rolling boulder trap `trap` goes off under the hero.
    /// C: trap.c:trapeffect_rolling_boulder_trap(), for the hero
    pub(crate) fn boulder_rolls_at_hero(&mut self, trap: usize) {
        let known = self.level.traps[trap].seen;
        self.feel_trap(trap);
        let click = if self.deaf() { "" } else { "Click!  " };
        self.print_message(&format!("{click}You trigger a rolling boulder trap!"));
        let launch = if known { Launch::Known } else { Launch::Plain };
        if !self.launch_boulder(trap, launch) {
            // If this is a known trap, the player may have known there wasn't
            // a lined up boulder, so use a shorter message.
            self.print_message(if known {
                "No boulder was released."
            } else {
                "Fortunately for you, no boulder was released."
            });
        }
    }

    /// Rolling boulder trap `trap` goes off under monster `monster`.
    /// C: trap.c:trapeffect_rolling_boulder_trap(), for a monster
    pub(crate) fn boulder_rolls_at_monster(
        &mut self,
        monster: MonsterId,
        trap: usize,
    ) -> TrapResult {
        if self.monster_in_air(self.monsters.get(monster)) {
            return TrapResult::Finished;
        }
        let m = self.monsters.get(monster);
        let (x, y) = (m.x, m.y);
        let in_sight = self.vision.can_see_location(x, y) && self.can_spot_monster(monster);
        self.update_location(x, y);
        if in_sight {
            let click = if self.deaf() { "" } else { "Click!  " };
            let name = self.monster_name_upper(monster);
            let what = if self.level.traps[trap].seen {
                "a rolling boulder trap"
            } else {
                "something"
            };
            self.print_monster_message(Some(monster), &format!("{click}{name} triggers {what}."));
        }
        let launch = if in_sight {
            Launch::Plain
        } else {
            Launch::Unseen
        };
        let mut killed = false;
        let at = self.level.traps[trap].position;
        if self.launch_boulder(trap, launch) {
            // The boulder may have set off other traps.
            if in_sight && let Some(trap) = self.trap_at(at) {
                self.level.traps[trap].seen = true;
            }
            killed = self.monsters.get(monster).is_dead();
        }
        self.trap_result(monster, killed)
    }

    /// The boulder of rolling boulder trap `trap` rolls: false if it has none.
    fn launch_boulder(&mut self, trap: usize, launch: Launch) -> bool {
        let info = self.level.traps[trap].launch_info;
        let first = self.level.traps[trap].launch;
        let second = Coord {
            x: i16::from_le_bytes([info[0], info[1]]),
            y: i16::from_le_bytes([info[2], info[3]]),
        };
        self.roll_boulder(first, second, launch)
    }

    /// A boulder rolls from `first` to `second`, or the other way if it is
    /// there: false if there is none.
    /// C: trap.c:launch_obj()
    /// C: trap.c:launch_drop_spot()
    pub(crate) fn roll_boulder(&mut self, first: Coord, second: Coord, launch: Launch) -> bool {
        // Try the other side too.
        let (from, mut to, boulder) =
            if let Some(boulder) = self.object_kind_id_at(BOULDER, first.x, first.y) {
                (first, second, boulder)
            } else if let Some(boulder) = self.object_kind_id_at(BOULDER, second.x, second.y) {
                (second, first, boulder)
            } else {
                return false;
            };
        let mut boulder = boulder;
        if self.objects.get(boulder).quantity == 1 {
            self.extract_object(boulder);
            self.maybe_unhide_at(from.x, from.y);
        } else {
            boulder = self.split_object(boulder, 1);
            self.extract_object(boulder);
        }
        self.update_location(from.x, from.y);
        // In case you're using a pick-axe to chop the boulder that's being
        // launched.
        if self.action_context.digging.position == from {
            self.action_context.digging = crate::option_defaults::context().digging;
        }
        let mut distance = crate::support::util::chebyshev_distance(from.x, from.y, to.x, to.y);
        let (dx, dy) = ((to.x - from.x).signum(), (to.y - from.y).signum());
        self.projectile_position = from;
        let mut at = from;
        match launch {
            Launch::Unseen => {
                if self.vision.can_see_location(at.x, at.y) {
                    let what = an(&self.object_name(boulder));
                    self.you_see(&format!("{what} start to roll."));
                } else if self.hallucination() {
                    self.you_hear("someone bowling.");
                } else {
                    let where_ = if self.distance_to_hero(at.x, at.y) <= 4 * 4 {
                        "nearby"
                    } else {
                        "in the distance"
                    };
                    self.you_hear(&format!("rumbling {where_}."));
                }
            }
            // Use this as a flag for who is blamed.
            Launch::Known => self.objects.get_mut(boulder).trapped = true,
            Launch::Plain => {}
        }
        if !self.vision.can_see_location(at.x, at.y) {
            self.cursor_on_hero();
        }
        let glyph = self.object_to_glyph(boulder);
        self.temporary_glyph_at(crate::display::DISP_FLASH, glyph as i16);
        self.temporary_glyph_at(at.x, at.y);

        // Where it goes if it kills the hero: its start, so that it will still
        // launch there.
        self.loop_state.rolling_boulder = Some((boulder, from));
        // Set the object in motion.
        let mut rolling = Some(boulder);
        while distance > 0 {
            distance -= 1;
            let Some(boulder) = rolling else { break };
            self.temporary_glyph_at(at.x, at.y);
            // Delay only if hero sees it.
            if self.vision.can_see_location(at.x, at.y) {
                self.window.delay_output();
                self.window.delay_output();
            }
            let next = Coord {
                x: at.x + dx,
                y: at.y + dy,
            };
            if !crate::dungeon::teleport::is_on_map(next.x, next.y) {
                to = at;
                break;
            }
            at = next;
            self.projectile_position = at;
            let seen = self.vision.can_see_location(at.x, at.y);
            if let Some(monster) = self.monster_at_position(at.x, at.y) {
                if self.monster_type_of(monster).throws_rocks() && self.rng.below(3) != 0 {
                    if seen {
                        let name = self.monster_name_upper(monster);
                        self.print_monster_message(
                            Some(monster),
                            &format!("{name} snatches the boulder."),
                        );
                    }
                    self.objects.get_mut(boulder).trapped = false;
                    self.monster_pick_up(monster, boulder);
                    rolling = None;
                    break;
                }
                if self.missile_reaches_monster(monster, boulder, -1, false) {
                    rolling = None;
                    break;
                }
            } else if self.hero_at(at.x, at.y) {
                let damage = self.weapon_damage(boulder, Creature::Hero);
                if self.multi_turn != 0 {
                    self.set_multi_turn(0);
                }
                let chance = 9 + i32::from(self.objects.get(boulder).special);
                let damage = self.maybe_half_physical_damage(damage);
                if self.missile_hits_hero(chance, damage, Some(boulder), None) {
                    self.stop_occupation();
                }
            }
            match self.boulder_rolls_over(boulder, at, distance, (dx, dy)) {
                Rolled::On(boulder) => rolling = Some(boulder),
                Rolled::Gone => {
                    rolling = None;
                    break;
                }
                Rolled::Stopped => {
                    to = at;
                    break;
                }
            }
            if self.closed_door(at.x, at.y) {
                if self.vision.can_see_location(at.x, at.y) {
                    self.set_message_location(at.x, at.y);
                    self.print_message_the("boulder crashes through a door.");
                }
                self.level.cell_mut(at).expect("on the map").door_flags = D_BROKEN;
                if distance != 0 {
                    self.recalculate_block_point(at.x, at.y);
                }
            }
            // If about to hit something, do so now.
            let ahead = Coord {
                x: at.x + dx,
                y: at.y + dy,
            };
            if distance > 0 && crate::dungeon::teleport::is_on_map(ahead.x, ahead.y) {
                let terrain = self.terrain_at(ahead.x, ahead.y);
                if terrain == Terrain::IronBars {
                    to = at; // Object stops here.
                    let always = self.rng.below(20) == 0;
                    let boulder = rolling.expect("still rolling");
                    if self.missile_hits_bars(boulder, at.x, at.y, always) {
                        break;
                    }
                } else if terrain == Terrain::Stone || terrain.is_wall() || terrain == Terrain::Tree
                {
                    to = at; // Object stops here.
                    if !self.deaf() {
                        self.print_message("Thump!");
                    }
                    self.wake_monsters_near(at.x, at.y, 16);
                    break;
                }
            }
        }
        self.temporary_glyph_at(crate::display::DISP_END, 0);
        self.loop_state.rolling_boulder = None;
        if let Some(boulder) = rolling {
            self.objects.get_mut(boulder).trapped = false;
            self.place_object(boulder, to.x, to.y);
            self.update_location(to.x, to.y);
        }
        true
    }

    /// Rolling `boulder` comes to `at`, with `distance` squares to go in
    /// direction `step`: what the floor there does to it.
    /// C: trap.c:launch_obj()
    fn boulder_rolls_over(
        &mut self,
        boulder: ObjectId,
        at: Coord,
        distance: i32,
        step: (i16, i16),
    ) -> Rolled {
        let Coord { x, y } = at;
        if self.down_gate(x, y).is_some() && self.ship_object(boulder, x, y, false) {
            return Rolled::Gone;
        }
        let seen = self.vision.can_see_location(x, y);
        if let Some(trap) = self.trap_at(at) {
            let kind = i32::from(self.level.traps[trap].kind);
            match kind {
                LANDMINE => {
                    if self.rng.below(10) > 2 {
                        if seen {
                            self.set_message_location(x, y);
                        }
                        let what = if seen {
                            "  The rolling boulder triggers a land mine."
                        } else {
                            ""
                        };
                        self.print_message(&format!("KAABLAMM!!!{what}"));
                        self.delete_trap(trap);
                        self.delete_engraving_at(x, y);
                        self.place_object(boulder, x, y);
                        self.objects.get_mut(boulder).trapped = false;
                        self.fracture_rock(boulder);
                        self.scatter_objects(x, y, 4);
                        if self.vision.can_see_location(x, y) {
                            self.update_location(x, y);
                        }
                        return Rolled::Gone;
                    }
                }
                LEVEL_TELEP | TELEP_TRAP => {
                    // 20% chance of picking current level; 100% chance for
                    // that if in single-level branch (Knox) or in endgame.
                    let here = self.hero.level;
                    let level = (kind == LEVEL_TELEP).then(|| self.random_teleport_level());
                    // If trap doesn't work, skip "disappears" message.
                    if level != Some(self.topology.depth(here)) {
                        if seen {
                            self.set_message_location(x, y);
                            self.print_message("Suddenly the rolling boulder disappears!");
                        } else if !self.deaf() {
                            self.you_hear("a rumbling stop abruptly.");
                        }
                        self.objects.get_mut(boulder).trapped = false;
                        if let Some(level) = level {
                            self.add_to_migration(boulder);
                            let to = self.topology.get_level(here, level);
                            let o = self.objects.get_mut(boulder);
                            (o.x, o.y) = (to.dungeon, to.level);
                            o.worn_mask = i64::from(crate::monster::items::MIGR_RANDOM);
                        } else {
                            self.relocate_object(boulder);
                        }
                        self.see_trap(trap);
                        return Rolled::Gone;
                    }
                }
                PIT | SPIKED_PIT | HOLE | TRAPDOOR => {
                    // The boulder won't be used up if there is a monster in
                    // the trap; stop rolling anyway.
                    return if self.floor_effects_with(boulder, x, y, "fall") {
                        Rolled::Gone
                    } else {
                        Rolled::Stopped
                    };
                }
                _ => {}
            }
        }
        if self.floor_effects_with(boulder, x, y, "fall") {
            return Rolled::Gone;
        }
        let Some(other) = self.object_kind_id_at(BOULDER, x, y) else {
            return Rolled::On(boulder);
        };
        let ahead = Coord {
            x: x + step.0,
            y: y + step.1,
        };
        let blocked = !crate::dungeon::teleport::is_on_map(ahead.x, ahead.y)
            || distance == 0
            || self.terrain_at(ahead.x, ahead.y).is_obstructed();
        let how = match (self.vision.can_see_location(x, y), blocked) {
            (false, _) => "",
            (true, true) => " as one boulder hits another",
            (true, false) => " as one boulder sets another in motion",
        };
        self.you_hear(&format!("a loud crash{how}!"));
        self.extract_object(other);
        // Pass off the flag for blame to the next boulder.
        self.objects.get_mut(other).trapped = self.objects.get(boulder).trapped;
        self.objects.get_mut(boulder).trapped = false;
        self.place_object(boulder, x, y);
        self.wake_monsters_near(x, y, 10 * 10);
        Rolled::On(other)
    }

    /// Fire burns the hero, from a trap in the floor or in `box_`.
    /// C: trap.c:dofiretrap()
    pub(crate) fn fire_trap_burns_hero(&mut self, box_: Option<ObjectId>) {
        let hero = self.hero.position;
        let sees = !self.blind();
        let first = self.rng.dice(2, 4);
        let source = match box_ {
            Some(box_) => self.object_name(box_),
            None => self.surface(hero.x, hero.y).to_owned(),
        };
        let source = self.the(&source);
        let under_water = match box_.filter(|&box_| !self.carried(box_)) {
            Some(box_) => {
                let o = self.objects.get(box_);
                self.is_pool(o.x, o.y)
            }
            None => self.underwater(),
        };
        if under_water {
            self.print_message(&format!(
                "A cascade of steamy bubbles erupts from {source}!"
            ));
            if self.resists_fire(Creature::Hero) {
                self.you("are uninjured.");
            } else {
                let damage = self.rng.roll(3);
                self.lose_hit_points(damage, crate::end_of_game::Killer::By("boiling water"));
            }
            return;
        }
        let how = if box_.is_some() { "bursts" } else { "erupts" };
        self.print_message(&format!("A {TOWER_OF_FLAME} {how} from {source}!"));
        let damage;
        if self.resists_fire(Creature::Hero) {
            self.shield_effect(hero.x, hero.y);
            self.monsters_notice_resistance(M_SEEN_FIRE);
            damage = self.rng.below(2);
        } else if self.hero_polymorphed() {
            let most = self.hero.polymorph_max_hit_points;
            let golem = match self.hero.current_species {
                PM_PAPER_GOLEM => most,
                PM_STRAW_GOLEM => most / 2,
                PM_WOOD_GOLEM => most / 4,
                PM_LEATHER_GOLEM => most / 8,
                _ => 0,
            };
            damage = first.max(golem);
            let level = self.creature_type(Creature::Hero).level;
            if most > i32::from(level) {
                let loss = self.rng.below(most.min(damage + 1));
                self.hero.polymorph_max_hit_points -= loss;
                self.display_state.update_status = true;
            }
            let hero = &mut self.hero;
            hero.polymorph_hit_points =
                hero.polymorph_hit_points.min(hero.polymorph_max_hit_points);
            self.monsters_forget_resistance(M_SEEN_FIRE);
        } else {
            let least = self.least_max_hit_points(1);
            let old_most = self.hero.max_hit_points;
            damage = self.rng.dice(2, 4);
            if old_most > least {
                self.hero.max_hit_points -= self.rng.below(old_most.min(damage + 1));
                self.display_state.update_status = true;
            }
            if self.hero.max_hit_points < least {
                self.set_max_hit_points(old_most.min(least));
                if !self.has_property(DRAIN_RES) {
                    self.lose_experience_level(None); // Never fatal.
                }
            }
            if self.hero.hit_points > self.hero.max_hit_points {
                self.hero.hit_points = self.hero.max_hit_points;
                self.display_state.update_status = true;
            }
            self.monsters_forget_resistance(M_SEEN_FIRE);
        }
        if damage == 0 {
            self.you("are uninjured.");
        } else {
            self.lose_hit_points(damage, TOWER_OF_FLAME); // Fire damage.
        }
        self.burn_away_slime();
        if self.burn_armor(Creature::Hero) || self.rng.below(3) != 0 {
            self.destroy_items(AD_FIRE, first);
            let head = self.inventory;
            self.ignite_items(head);
        }
        if box_.is_none() && self.burn_floor_objects(hero.x, hero.y, sees, true) && !sees {
            self.you("smell paper burning.");
        }
        if self.is_ice(hero.x, hero.y) {
            self.melt_ice(hero.x, hero.y, None);
        }
    }

    /// Fire trap `trap` goes off under monster `monster`.
    /// C: trap.c:trapeffect_fire_trap(), for a monster
    pub(crate) fn fire_trap_burns_monster(
        &mut self,
        monster: MonsterId,
        trap: usize,
    ) -> TrapResult {
        let at = self.level.traps[trap].position;
        let in_sight = self.can_see_monster(monster);
        let sees = self.vision.can_see_location(at.x, at.y);
        let first = self.rng.dice(2, 4);
        let m = self.monsters.get(monster);
        let (x, y, species, most) = (m.x, m.y, m.species, m.max_hit_points);
        let mut killed = false;
        let surface = self.surface(x, y);
        if in_sight {
            let name = self.monster_name(monster);
            self.print_monster_message(
                Some(monster),
                &format!("A {TOWER_OF_FLAME} erupts from the {surface} under {name}!"),
            );
        } else if sees {
            // Evidently the monster is invisible.
            self.set_message_location(x, y);
            self.you_see(&format!("a {TOWER_OF_FLAME} erupt from the {surface}!"));
        }
        if self.resists_fire(Creature::Monster(monster)) {
            if in_sight {
                self.shield_effect(x, y);
                let name = self.monster_name_upper(monster);
                self.print_message(&format!("{name} is uninjured."));
            }
        } else {
            // Paper burns very fast, assume straw is tightly packed and burns
            // a bit slower.
            let (burns, immolates) = match species {
                PM_PAPER_GOLEM => (most, true),
                PM_STRAW_GOLEM => (most / 2, false),
                PM_WOOD_GOLEM => (most / 4, false),
                PM_LEATHER_GOLEM => (most / 8, false),
                _ => (0, false),
            };
            let damage = first.max(burns);
            if self.missile_hits_monster(0, monster, None, damage, immolates) {
                killed = true;
            } else {
                let loss = self.rng.below(damage + 1);
                let m = self.monsters.get_mut(monster);
                m.max_hit_points -= loss;
                m.hit_points = m.hit_points.min(m.max_hit_points);
            }
        }
        if self.burn_armor(Creature::Monster(monster)) || self.rng.below(3) != 0 {
            let more = self.destroy_monster_items(monster, AD_FIRE, first);
            let goods = self.monsters.get(monster).inventory;
            self.ignite_items(goods);
            if !self.monsters.get(monster).is_dead() {
                self.monsters.get_mut(monster).hit_points -= more;
                if self.monsters.get(monster).is_dead() {
                    self.monster_killed(monster, Some(""), AD_FIRE);
                    killed = true;
                }
            }
        }
        if self.burn_floor_objects(at.x, at.y, sees, false)
            && !sees
            && self.distance_to_hero(at.x, at.y) <= 3 * 3
        {
            self.you("smell smoke.");
        }
        if self.is_ice(at.x, at.y) {
            self.melt_ice(at.x, at.y, None);
        }
        killed |= self.monsters.get(monster).is_dead();
        if sees && let Some(trap) = self.trap_at(at) {
            self.see_trap(trap);
        }
        self.trap_result(monster, killed)
    }
}

/// What became of a rolling boulder.
enum Rolled {
    /// It, or the one it hit, rolls on.
    On(ObjectId),
    Stopped,
    Gone,
}

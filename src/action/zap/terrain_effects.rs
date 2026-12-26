// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from zap.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! What a ray does to the floor it crosses (`zap_over_floor()`): fire boils
//! water and burns doors, cold freezes liquids, and the like.
//! C: zap.c

use super::{
    D_BROKEN, D_NODOOR, ZT_ACID, ZT_COLD, ZT_DEATH, ZT_FIRE, ZT_LIGHTNING, ZT_POISON_GAS,
    zap_position,
};
use crate::dungeon::level::Terrain;
use crate::game::Game;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::*;

/// What rays are called: wands', spells', breath.
/// C: flash_types[]
pub(crate) const FLASH_TYPES: [&str; 30] = [
    "magic missile",
    "bolt of fire",
    "bolt of cold",
    "sleep ray",
    "death ray",
    "bolt of lightning",
    "",
    "",
    "",
    "",
    "magic missile",
    "fireball",
    "cone of cold",
    "sleep ray",
    "finger of death",
    "bolt of lightning",
    "",
    "",
    "",
    "",
    "blast of missiles",
    "blast of fire",
    "blast of frost",
    "blast of sleep gas",
    "blast of disintegration",
    "blast of lightning",
    "blast of poison gas",
    "blast of acid",
    "",
    "",
];

impl Game {
    /// A ray or explosion of `kind` (C's beam type, negative if not the
    /// hero's) passes over (`x`, `y`): the change to its range, and whether
    /// it damaged a shop that the hero is to pay for. `exploding` is what
    /// exploded, if anything.
    /// C: zap.c:zap_over_floor()
    /// C: zap.c:zaptype()
    pub(crate) fn zap_over_floor(
        &mut self,
        x: i16,
        y: i16,
        kind: i32,
        ignore_monster: bool,
        exploding: Option<ObjectTypeId>,
    ) -> (i32, bool) {
        if kind == crate::combat::explosions::FORCE_BLAST {
            // This won't have any effect on the floor.
            return (-1000, false);
        }
        let at = Coord { x, y };
        let beam_type = if (-39..=-30).contains(&kind) {
            kind + 30
        } else {
            kind
        }
        .abs();
        let damage_type = beam_type % 10;
        let hero_s = kind >= 0;
        let see_it = self.display.vision.can_see_location(x, y);
        let terrain = self.level.terrain_at(x, y);
        let mut range_change = 0;
        let mut shop_damage = false;
        match damage_type {
            ZT_FIRE => {
                if let Some(web) = self
                    .level
                    .trap_at(at)
                    .filter(|&t| i32::from(self.level.traps[t].kind) == WEB)
                {
                    // A burning web is too flimsy to notice if you can't see it.
                    if see_it {
                        self.message_no_repeat("A web bursts into flames!");
                    }
                    self.remove_floor_trap(web);
                    if see_it {
                        self.update_location(x, y);
                    }
                }
                if self.level.is_ice(x, y) {
                    self.melt_ice(Coord { x, y }, None);
                } else if self.is_pool(x, y) {
                    range_change -= self.fire_boils_water(at, hero_s);
                } else if terrain == Terrain::Fountain {
                    let size = self.rng.roll(3);
                    self.create_gas_cloud(x, y, size, 0); // No damage.
                    if see_it {
                        self.print_message("Steam billows from the fountain.");
                    }
                    range_change -= 1;
                    self.dry_up_fountain(x, y, kind > 0);
                }
            }
            ZT_COLD => {
                if self.is_pool(x, y) || self.level.is_lava(x, y) || terrain == Terrain::LavaWall {
                    range_change -= self.cold_freezes_liquid(at);
                } else if self.level.is_ice(x, y) {
                    // Already ice here, so just firm it up; only ice that is
                    // already timed is affected.
                    let left = self.level_extras.spot_time_left(
                        &self.clock,
                        Coord { x, y },
                        crate::timer::MELT_ICE_AWAY,
                    );
                    if left != 0 {
                        self.level_extras
                            .spot_stop_timers(x, y, crate::timer::MELT_ICE_AWAY);
                        self.start_melting_ice(Coord { x, y }, left);
                    }
                }
            }
            ZT_POISON_GAS => {
                // Poison gas breath leaves a series of 1x1 clouds along its
                // path; wall locations might be included.
                if zap_position(terrain) {
                    self.create_gas_cloud(x, y, 1, 8);
                }
            }
            ZT_LIGHTNING | ZT_ACID
                if terrain == Terrain::IronBars
                    && (damage_type == ZT_ACID || self.rng.below(10) == 0) =>
            {
                use crate::dungeon::level::W_NONDIGGABLE;
                const SHOP_BARS_COST: i64 = 300;
                let acid = damage_type == ZT_ACID;
                let cell = self
                    .level
                    .cell(at)
                    .expect("a ray passes only over spots on the map");
                if cell.door_flags & W_NONDIGGABLE != 0 {
                    if see_it {
                        let how = if acid { "corrode" } else { "melt" };
                        self.message_no_repeat(&format!(
                            "The iron bars {how} somewhat but remain intact."
                        ));
                    }
                } else {
                    range_change -= 3;
                    if see_it {
                        let how = if acid { "corrode away" } else { "melt" };
                        self.message_no_repeat(&format!("The iron bars {how}."));
                    }
                    self.dissolve_iron_bars(x, y);
                    if self.level.shop_room_at(x, y) != 0 {
                        self.add_damage(x, y, if hero_s { SHOP_BARS_COST } else { 0 });
                        shop_damage |= hero_s;
                    }
                }
            }
            _ => {}
        }
        // For exploding wand, "the blast" rather than "your blast" even if
        // hero caused it.
        let blast = exploding.is_some();
        let zap_verb = match beam_type {
            _ if blast => "blast",
            ..10 => "bolt",
            10..20 => "spell",
            _ => "blast",
        };
        let hero_zap = hero_s && !blast;
        // Not actually an exploding wand.
        let wand = exploding.filter(|&w| !matches!(w, POT_OIL | SCR_FIRE));
        // Secret door gets revealed, converted into regular door.
        if terrain == Terrain::SecretDoor {
            self.secret_door_to_door(at);
            self.recalculate_block_point(x, y);
            self.update_location(x, y);
            if see_it {
                let whose = if hero_zap { "Your" } else { "The" };
                self.print_message(&format!("{whose} {zap_verb} reveals a secret door."));
            } else if self.topology.is_named(self.hero.level, "rogue") {
                self.feel_draft(false);
            }
        }
        // Regular door absorbs remaining zap range, possibly gets destroyed.
        if self.level.closed_door(x, y) {
            range_change = -1000;
            // The new state, what the hero sees, and else senses or hears.
            let broken = match damage_type {
                ZT_FIRE => Some((
                    D_NODOOR,
                    "The door is consumed in flames!",
                    "smell smoke.",
                    "",
                )),
                ZT_COLD => Some((
                    D_NODOOR,
                    "The door freezes and shatters!",
                    "",
                    "a deep cracking sound.",
                )),
                // Death spells/wands don't disintegrate.
                ZT_DEATH if kind.abs() == 20 + ZT_DEATH => {
                    Some((D_NODOOR, "The door disintegrates!", "", "crashing wood."))
                }
                ZT_LIGHTNING => Some((D_BROKEN, "The door splinters!", "", "crackling.")),
                _ if wand == Some(WAN_STRIKING) => Some((
                    D_BROKEN,
                    "The door crashes open!",
                    "feel a burst of cool air.",
                    "",
                )),
                _ => None,
            };
            match broken {
                Some((mask, seen, sensed, heard)) => {
                    if self.level.shop_room_at(x, y) != 0 {
                        if hero_s {
                            self.add_damage(x, y, crate::action::digging::SHOP_DOOR_COST);
                            shop_damage = true;
                        } else {
                            self.add_damage(x, y, 0); // Caused by monster.
                        }
                    }
                    self.level
                        .cell_mut(at)
                        .expect("a ray passes only over spots on the map")
                        .door_flags = mask;
                    self.recalculate_block_point(x, y);
                    if see_it {
                        self.print_message(seen);
                        self.update_location(x, y);
                    } else if !sensed.is_empty() {
                        self.you(sensed);
                    } else {
                        self.you_hear(heard);
                    }
                    if self.context.is_picking_lock_at(Coord { x, y }) {
                        self.stop_occupation();
                        self.context.reset_lock_work();
                    }
                }
                None if !see_it => self.you_feel("vibrations."),
                None if wand.is_some() => self.print_message_the("door remains intact."),
                None => {
                    let whose = if hero_zap { "your" } else { "the" };
                    self.print_message_the(&format!("door absorbs {whose} {zap_verb}!"));
                }
            }
        }
        let objects = self.level.objects_at[crate::dungeon::level::cell_index(x, y)].is_some();
        if objects
            && damage_type == ZT_FIRE
            && self.burn_floor_objects(Coord { x, y }, false, kind > 0)
            && self.display.vision.could_see(x, y)
        {
            self.update_location(x, y);
            let how = if self.hero.blind() {
                "smell a whiff"
            } else {
                "see a puff"
            };
            self.you(&format!("{how} of smoke."));
        }
        if !ignore_monster && let Some(monster) = self.level.monster_at_position(x, y) {
            self.wake_up(monster, hero_s);
        }
        (range_change, shop_damage)
    }

    /// Fire at `at` boils the water there: how much that takes off a ray's
    /// range.
    /// C: zap.c:zap_over_floor()
    fn fire_boils_water(&mut self, at: Coord, by_hero: bool) -> i32 {
        let Coord { x, y } = at;
        let see_it = self.display.vision.can_see_location(x, y);
        let water_level = self.topology.is_named(self.hero.level, "water");
        let mut message = if !self.hero.deaf() {
            Some("You hear hissing gas.")
        } else if by_hero {
            Some("That seemed remarkably uneventful.")
        } else {
            None
        };
        let mut enveloped = false;
        // Don't create steam clouds on Plane of Water; air bubble movement and
        // gas regions don't understand each other.
        if !water_level {
            let size = self.rng.roll(5);
            self.create_gas_cloud(x, y, size, 0); // No damage.
            enveloped = self.options.instance_flags.last_msg
                == crate::interface::message::PLNMSG_ENVELOPED_IN_GAS;
        }
        let pool = self.level.terrain_at(x, y) == Terrain::Pool;
        let mut trap = None;
        if pool {
            let cell = self
                .level
                .cell_mut(at)
                .expect("a ray passes only over spots on the map");
            cell.terrain = Terrain::Room;
            cell.door_flags = 0;
            trap = self.make_trap(at, PIT);
            if see_it {
                message = Some("The water evaporates.");
            }
        } else if water_level {
            message = (see_it || !self.hero.deaf()).then_some("Some water boils.");
        } else if see_it {
            message = Some("Some water evaporates.");
        }
        if let Some(message) = message.filter(|_| !enveloped) {
            self.message_no_repeat(message);
        }
        if !pool {
            return 0;
        }
        let monster = self.level.monster_at_position(x, y);
        // Eels are forced out of hiding.
        if let Some(monster) = monster
            && self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .is_swimmer()
        {
            self.monsters.get_mut(monster).undetected = false;
        }
        self.update_location(x, y);
        if let Some(trap) = trap {
            // If water walking/swimming/magical breathing, maybe fall into the
            // new pit; if flying or levitating, nothing will happen.
            if self.hero.is_at(x, y) {
                self.trigger_trap(trap, crate::monster::movement::NO_TRAP_FLAGS);
            } else if let Some(monster) = monster {
                self.trigger_monster_trap(monster, crate::monster::movement::NO_TRAP_FLAGS);
            }
        }
        3
    }

    /// Cold at `at` freezes the water or lava there: how much that takes off a
    /// ray's range.
    /// C: zap.c:zap_over_floor()
    fn cold_freezes_liquid(&mut self, at: Coord) -> i32 {
        use crate::dungeon::drawbridge::{DB_FLOOR, DB_ICE, DB_UNDER};
        use crate::level_generation::caves::{ICED_MOAT, ICED_POOL};
        let Coord { x, y } = at;
        let see_it = self.display.vision.can_see_location(x, y);
        let terrain = self.level.terrain_at(x, y);
        let lava_wall = terrain == Terrain::LavaWall;
        let lava = self.level.is_lava(x, y) || lava_wall;
        let moat = self.is_moat(x, y);
        let chance = (5 + i32::from(self.level.temperature) * 10).max(2);
        if terrain == Terrain::Water || (lava_wall && self.rng.below(chance) != 0) {
            // Don't let water walls freeze.
            if see_it {
                let what = self.hero.hallucination_liquid(
                    &self.program,
                    &mut self.rng,
                    if lava_wall { "lava" } else { "water" },
                );
                self.print_message_the(&format!("{what} freezes for a moment."));
            } else {
                self.you_hear("a soft crackling.");
            }
            return 1000; // Stop.
        }
        let body = self.water_body_name(x, y);
        let wall = |g: &Self, y: i16| {
            crate::dungeon::level::is_on_map(x, y) && g.level.terrain_at(x, y).is_wall()
        };
        let vertical = wall(self, y - 1) || wall(self, y + 1);
        let cell = self
            .level
            .cell_mut(at)
            .expect("a ray passes only over spots on the map");
        if terrain == Terrain::DrawbridgeUp {
            cell.door_flags &= !DB_UNDER;
            cell.door_flags |= if lava { DB_FLOOR } else { DB_ICE };
        } else {
            cell.door_flags = if lava {
                0
            } else if terrain == Terrain::Pool {
                ICED_POOL
            } else {
                ICED_MOAT
            };
            cell.terrain = match (lava_wall, vertical, lava) {
                (true, true, _) => Terrain::VerticalWall,
                (true, false, _) => Terrain::HorizontalWall,
                (false, _, true) => Terrain::Room,
                _ => Terrain::Ice,
            };
            if lava_wall {
                self.level.fix_wall_spines(
                    (x - 1).max(0),
                    (y - 1).max(0),
                    (x + 1).min(crate::dungeon::level::COLNO as i16 - 1),
                    (y + 1).min(crate::dungeon::level::ROWNO as i16 - 1),
                );
            }
        }
        self.bury_objects(x, y);
        if see_it {
            if lava {
                let lava = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "lava");
                self.message_no_repeat(&format!("The {lava} cools and solidifies."));
            } else if moat {
                self.message_no_repeat(&format!("The {body} is bridged with ice!"));
            } else {
                let water = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "water");
                self.message_no_repeat(&format!("The {water} freezes."));
            }
            self.update_location(x, y);
        } else if !lava {
            self.you_hear("a crackling sound.");
        }
        if self.hero.is_at(x, y) {
            if self.hero.underwater {
                // Leave the no longer existent water.
                self.hero.underwater = false;
                self.hero.undetected = false;
                self.redraw_screen();
                self.display.vision.full_recalc = true;
            } else if self.hero.trap_turns != 0
                && self.hero.trap_type == crate::dungeon::trap::HOLD_LAVA
            {
                if self.hero.has_property(PASSES_WALLS) {
                    self.you("pass through the now-solid rock.");
                    self.free_hero_from_trap(true);
                } else {
                    let turns = self.rng.range(50, 20);
                    self.set_hero_trapped(turns as u32, crate::dungeon::trap::HOLD_IN_FLOOR);
                    self.you("are firmly stuck in the cooling rock.");
                }
            }
        } else if let Some(monster) = self.level.monster_at_position(x, y)
            && self
                .monsters
                .monster_type_of(&self.catalog, monster)
                .is_swimmer()
            && self.monsters.get(monster).undetected
        {
            // Eels are forced out of hiding.
            self.monsters.get_mut(monster).undetected = false;
            self.update_location(x, y);
        }
        if !lava {
            self.start_melting_ice(Coord { x, y }, 0);
            self.object_ice_effects(x, y, true);
        }
        3
    }

    /// New ice at `at` will melt, in `least` turns or later, or is there
    /// to stay.
    /// C: zap.c:start_melt_ice_timeout()
    pub(crate) fn start_melting_ice(&mut self, at: Coord, least: i64) {
        const LEAST: i32 = 50;
        const MOST: i32 = 2000;
        let mut when = (least as i32).max(LEAST - 1);
        loop {
            when += 1;
            if when > MOST {
                return; // It is permanent.
            }
            if self.rng.below(MOST - when + LEAST) == 0 {
                break;
            }
        }
        self.start_timer(
            i64::from(when),
            crate::timer::TIMER_LEVEL,
            crate::timer::MELT_ICE_AWAY,
            crate::timer::TimerArg::Location(at),
        );
    }
}

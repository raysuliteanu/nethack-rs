// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from dig.c, cmd.c, hack.c, mkobj.c, apply.c
// and trap.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2012.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Digging by hand: through walls, rock, doors and trees, and down into the
//! floor.
//!
//! C: dig.c

use crate::combat::monster_attacks_hero::RIGHT_SIDE;
use crate::command::{CommandResult, MV_WALK, direction_from_delta};
use crate::display::DISP_BEAM;
use crate::display::DISP_END;
use crate::dungeon::level::{D_BROKEN, D_NODOOR, D_TRAPPED, Level};
use crate::dungeon::level::{RoomKind, Terrain, W_NONDIGGABLE, cell_index};
use crate::dungeon::trap::HOLD_WEB;
use crate::dungeon::trap::{HOLD_BURIED_BALL, HOLD_IN_FLOOR, HOLD_PIT, is_hole, is_pit};
use crate::end_of_game::Killer;
use crate::game::Clock;
use crate::game::{Context, Game, Hero, MonsterId, ObjectId};
use crate::game_loop::OccupationAction;
use crate::monster::body_parts::FOOT;
use crate::monster::body_parts::HEAD;
use crate::monster::items::MIGR_RANDOM;
use crate::monster::traits::Creature;
use crate::monster::trap_effects::{FORCEBUNGLE, FORCETRAP};
use crate::object::names::grammar::an;
use nethack_data::support::coord::Coord;
use nethack_data::tables::GenerationFlags;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::*;

/// C: SHOP_PIT_COST
const SHOP_PIT_COST: i64 = 100;
/// C: SHOP_DOOR_COST
pub(super) const SHOP_DOOR_COST: i64 = 400;
/// C: SHOP_WALL_COST
pub(super) const SHOP_WALL_COST: i64 = 200;

/// What a digging tool can work on.
/// C: enum dig_types
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DigTarget {
    /// C: DIGTYP_ROCK
    Rock,
    /// C: DIGTYP_STATUE
    Statue,
    /// C: DIGTYP_BOULDER
    Boulder,
    /// C: DIGTYP_DOOR
    Door,
    /// C: DIGTYP_TREE
    Tree,
}

impl DigTarget {
    /// C: use_pick_axe2(), `d_action[]`
    fn action(self) -> &'static str {
        match self {
            DigTarget::Rock => "digging",
            DigTarget::Statue => "chipping the statue",
            DigTarget::Boulder => "hitting the boulder",
            DigTarget::Door => "chopping at the door",
            DigTarget::Tree => "cutting the tree",
        }
    }

    /// C: dig(), `d_target[]`
    fn name(self) -> &'static str {
        match self {
            DigTarget::Rock => "rock",
            DigTarget::Statue => "statue",
            DigTarget::Boulder => "boulder",
            DigTarget::Door => "door",
            DigTarget::Tree => "tree",
        }
    }
}

/// Whether one can dig down somewhere.
/// C: enum digcheck_result
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DigCheck {
    Passed,
    /// Only once the trap there is destroyed.
    DestroysTrap,
    PitOnly,
    OnStairs,
    OnLadder,
    Throne,
    Altar,
    AirLevel,
    WaterLevel,
    TooHard,
    UndestroyableTrap,
    CannotDig,
    Boulder,
    /// A broken wand does not dig here.
    /// C: DIGCHECK_FAIL_OBJ_POOL_OR_TRAP
    PoolOrTrap,
}

/// Who digs a hole.
/// C: BY_YOU, BY_OBJECT
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Digger {
    Hero,
    /// A wand of digging that the hero broke.
    BrokenWand,
}

impl DigCheck {
    /// C: DIGCHECK_FAILED
    fn failed(self) -> bool {
        !matches!(
            self,
            DigCheck::Passed | DigCheck::DestroysTrap | DigCheck::PitOnly
        )
    }
}

impl Game {
    /// C: dig.c:pick_can_reach()
    fn pick_can_reach(&self, pick: ObjectId, at: Coord) -> bool {
        let trap = self.level.trap_at(at);
        // A pit only affects item positioning when it is known.
        let target_in_pit = trap.is_some_and(|t| {
            let t = &self.level.traps[t];
            is_pit(i32::from(t.kind)) && t.seen
        });
        if self.hero.is_in_pit() {
            if target_in_pit {
                return self
                    .level
                    .pits_are_joined(trap, self.level.trap_at(self.hero.position));
            }
            return self.objects.bimanual(&self.catalog, pick);
        }
        self.objects.bimanual(&self.catalog, pick) || self.flying() || !target_in_pit
    }

    /// What `tool` can dig at (`x`, `y`), if anything.
    /// C: dig.c:dig_typ()
    fn dig_target(&self, tool: ObjectId, x: i16, y: i16) -> Option<DigTarget> {
        let axe = self.objects.is_axe(&self.catalog, tool);
        if !crate::dungeon::level::is_on_map(x, y)
            || (!self.objects.is_pick(&self.catalog, tool) && !axe)
        {
            return None;
        }
        let terrain = self.level.terrain_at(x, y);
        if axe {
            return if self.level.closed_door(x, y) {
                Some(DigTarget::Door)
            } else if self.level.is_tree(terrain) {
                Some(DigTarget::Tree)
            } else {
                None
            };
        }
        if self.level.object_kind_at(&self.objects, STATUE, x, y)
            && self.pick_can_reach(tool, Coord { x, y })
        {
            Some(DigTarget::Statue)
        } else if self.level.object_kind_at(&self.objects, BOULDER, x, y)
            && self.pick_can_reach(tool, Coord { x, y })
        {
            Some(DigTarget::Boulder)
        } else if self.level.closed_door(x, y) {
            Some(DigTarget::Door)
        } else if self.level.is_tree(terrain) {
            None // Pick vs tree.
        } else if terrain.is_obstructed() && (!self.level.arboreal || terrain.is_wall()) {
            Some(DigTarget::Rock)
        } else {
            None
        }
    }

    /// Whether `tool` can dig anything at (`x`, `y`).
    pub(crate) fn can_dig_at(&self, tool: ObjectId, x: i16, y: i16) -> bool {
        self.dig_target(tool, x, y).is_some()
    }

    /// The hero applies pick or axe `tool`.
    /// C: dig.c:use_pick_axe()
    /// C: cmd.c:cmd_from_dir()
    pub(super) fn apply_digging_tool(&mut self, tool: ObjectId) -> CommandResult {
        if self.hero_extras.worn.weapon != Some(tool) {
            return self.wield_to_apply(tool, "swing");
        }
        let verb = if self.objects.is_pick(&self.catalog, tool) {
            "dig"
        } else {
            "chop"
        };
        if self.hero.trap_turns != 0 && self.hero.trap_type == HOLD_WEB {
            self.print_message(&format!(
                "Unfortunately, you can't {verb} while entangled in a web."
            ));
            return CommandResult::OK;
        }
        // The directions to show the player as likely choices.
        let down_ok = self.can_reach_floor(false);
        let mut directions = String::new();
        for &key in self.options.key_bindings.direction_keys.to_vec().iter() {
            if self.hero.swallowed {
                // All directions are viable when swallowed.
            } else if self.hero.movement_command(&self.options, key, MV_WALK) {
                if !self.hero.direction_allows_move() {
                    continue;
                }
                let x = self.hero.position.x + self.hero.dx as i16;
                let y = self.hero.position.y + self.hero.dy as i16;
                if self.dig_target(tool, x, y).is_none() {
                    continue;
                }
            } else {
                // Up is a silly candidate, for one who can't reach the floor.
                if (self.hero.dz > 0) != down_ok {
                    continue;
                }
            }
            directions.push(char::from(key));
        }
        let query = format!("In what direction do you want to {verb}? [{directions}]");
        if !self.get_direction(Some(&query)) {
            return CommandResult::CANCEL;
        }
        self.use_digging_tool(tool)
    }

    /// The hero uses pick or axe `tool` in the direction already chosen.
    /// C: dig.c:use_pick_axe2()
    pub(crate) fn use_digging_tool(&mut self, tool: ObjectId) -> CommandResult {
        let hero = self.hero.position;
        let pick = self.objects.is_pick(&self.catalog, tool);
        let digging_verb = if pick { "digging" } else { "chopping" };
        if self.hero.swallowed
            && let Some(holder) = self.hero.stuck_to
            && self.hero_attacks(holder)
        {
            // Attacked the engulfer.
        } else if self.underwater() {
            self.print_message(&format!(
                "Turbulence torpedoes your {digging_verb} attempts."
            ));
        } else if self.hero.dz < 0 {
            if self.hero.levitation() {
                self.you("don't have enough leverage.");
            } else {
                let ceiling = self.ceiling(hero);
                self.you_cant(&format!("reach the {ceiling}."));
            }
        } else if (self.hero.dx, self.hero.dy, self.hero.dz) == (0, 0, 0) {
            let damage = self.rng.roll(2)
                + self.strength_damage_bonus()
                + i32::from(self.objects.get(tool).special);
            let what = self.your_object_name(tool);
            self.you(&format!("hit yourself with {what}."));
            let his = if self.flags.female { "her" } else { "his" };
            let kind = self.objects.get(tool).kind;
            let name = self.catalog.object_types.types[kind.index()]
                .name
                .unwrap_or("");
            let damage = self.hero.maybe_half_physical_damage(damage.max(1));
            self.lose_hit_points(damage, Killer::By(&format!("{his} own {name}")));
            self.display.state.update_status = true;
        } else if self.hero.dz == 0 {
            self.dig_sideways(tool, digging_verb);
        } else {
            self.dig_downward(tool, digging_verb);
        }
        CommandResult::TIME
    }

    /// C: dig.c:use_pick_axe2(), within the plane of the level
    fn dig_sideways(&mut self, tool: ObjectId, digging_verb: &str) {
        self.hero.confused_direction(&mut self.rng, false);
        let x = self.hero.position.x + self.hero.dx as i16;
        let y = self.hero.position.y + self.hero.dy as i16;
        if !crate::dungeon::level::is_on_map(x, y) {
            self.print_message("Clash!");
            return;
        }
        if let Some(monster) = self.level.monster_at_position(x, y)
            && self.hero_attacks(monster)
        {
            return;
        }
        let Some(target) = self.dig_target(tool, x, y) else {
            self.dig_in_vain(tool, x, y);
            return;
        };
        let here = self.hero.level;
        self.context.loop_state.did_dig_message = false;
        let dig = &self.context.action.digging;
        let resumed = dig.position == Coord { x, y } && dig.level == here && !dig.down;
        self.context.action.digging.quiet = false;
        if resumed {
            let how = if self.context.action.digging.chew {
                "begin"
            } else {
                "continue"
            };
            self.you(&format!("{how} {}.", target.action()));
            self.context.action.digging.chew = false;
        } else {
            let dig = &self.context.action.digging;
            if self.flags.autodig
                && target == DigTarget::Rock
                && !dig.down
                && dig.position == self.hero.position
                && (dig.last_dig_time..=dig.last_dig_time + 2).contains(&self.clock.moves)
            {
                // Avoid messages if repeated autodigging.
                self.context.loop_state.did_dig_message = true;
                self.context.action.digging.quiet = true;
            }
            let dig = &mut self.context.action.digging;
            dig.down = false;
            dig.chew = false;
            dig.warned = false;
            dig.position = Coord { x, y };
            dig.level = here;
            dig.effort = 0;
            if !dig.quiet {
                self.you(&format!("start {}.", target.action()));
            }
        }
        self.context
            .set_occupation(OccupationAction::Dig, digging_verb, 0);
    }

    /// There is nothing at (`x`, `y`) that `tool` can dig.
    /// C: dig.c:use_pick_axe2(), for DIGTYP_UNDIGGABLE
    fn dig_in_vain(&mut self, tool: ObjectId, x: i16, y: i16) {
        let trap = self.level.trap_at(Coord { x, y });
        let terrain = self.level.terrain_at(x, y);
        let boulder = self.level.object_kind_at(&self.objects, BOULDER, x, y);
        let under_hero = self.level.trap_at(self.hero.position);
        if let Some(web) = trap.filter(|&t| i32::from(self.level.traps[t].kind) == WEB) {
            if !self.level.traps[web].seen {
                self.see_trap(web);
                self.print_message("There is a spider web there!");
            }
            let what = self.your_object_with_verb_capitalized(tool, Some("become"));
            self.print_message(&format!("{what} entangled in the web."));
            // You ought to be able to let go; tough luck.
            let turns = self.rng.dice(2, 2);
            self.set_multi_turn(-turns);
            self.context.loop_state.multi_reason = Some("stuck in a spider web".to_owned());
            self.context.loop_state.can_move_message = Some("You pull free.".to_owned());
        } else if terrain == Terrain::IronBars {
            self.print_message("Clang!");
            self.wake_nearby_monsters(false);
        } else if self.level.is_water_wall(x, y) {
            self.print_message("Splash!");
        } else if terrain == Terrain::LavaWall {
            self.print_message("Splash!");
            self.fire_damage(tool, false, x, y);
        } else if self.level.is_tree(terrain) {
            self.you("need an axe to cut down a tree.");
        } else if terrain.is_obstructed() {
            self.you("need a pick to dig rock.");
        } else if boulder || self.level.object_kind_at(&self.objects, STATUE, x, y) {
            let what = if boulder { "boulder" } else { "statue" };
            if self.objects.is_pick(&self.catalog, tool) {
                self.you_cant(&format!("reach the {what}."));
                return;
            }
            let vibrates = self.rng.below(3) == 0;
            let more = if vibrates {
                "  The axe-handle vibrates violently!"
            } else {
                ""
            };
            self.print_message(&format!("Sparks fly as you whack the {what}.{more}"));
            if vibrates {
                let damage = self.hero.maybe_half_physical_damage(2);
                self.lose_hit_points(damage, Killer::By("axing a hard object"));
            }
            self.wake_nearby_monsters(false);
        } else if self.hero.is_in_pit()
            && let (Some(trap), Some(with_hero)) = (trap, under_hero)
            && is_pit(i32::from(self.level.traps[trap].kind))
            && !self.level.pits_are_joined(Some(trap), Some(with_hero))
        {
            if let Some(d) = direction_from_delta(self.hero.dx, self.hero.dy) {
                self.level.traps[with_hero].launch_info[0] |= 1 << d;
                self.level.traps[trap].launch_info[0] |= 1 << ((d + 4) % 8);
                self.you("clear some debris from between the pits.");
            }
        } else {
            let what = self.your_object_with_verb(tool, None);
            self.you(&if self.hero.is_in_pit() && under_hero.is_some() {
                format!("swing {what}, but the rubble has no place to go.")
            } else {
                format!("swing {what} through thin air.")
            });
        }
    }

    /// C: dig.c:use_pick_axe2(), down
    fn dig_downward(&mut self, tool: ObjectId, digging_verb: &str) {
        let hero = self.hero.position;
        let here = self.hero.level;
        let trap = self.level.trap_at(hero);
        let kind = trap.map(|t| i32::from(self.level.traps[t].kind));
        if self.topology.is_named(here, "air") || self.topology.is_named(here, "water") {
            let what = self.your_object_with_verb(tool, None);
            self.you(&format!("swing {what} through thin air."));
        } else if !self.can_reach_floor(false) {
            self.cant_reach_floor(hero.x, hero.y, false, false);
        } else if self.is_pool(hero.x, hero.y) || self.level.is_lava(hero.x, hero.y) {
            // Monsters which swim also happen not to be able to dig.
            let what = if self.is_pool(hero.x, hero.y) {
                "water"
            } else {
                " the lava"
            };
            self.you(&format!("cannot stay under{what} long enough."));
        } else if let Some(trap) = trap.filter(|&t| {
            self.hero.teeters_at_pit(&self.level, t) || self.hero.escaped_shaft(&self.level, t)
        }) {
            self.trigger_trap(trap, FORCEBUNGLE);
            // Might escape trap and still be teetering at brink.
            if self.hero.trap_turns == 0 {
                self.cant_reach_floor(hero.x, hero.y, true, false);
            }
        } else if !self.objects.is_pick(&self.catalog, tool)
            && !matches!(kind, Some(LANDMINE | BEAR_TRAP))
        {
            // An axe can only dig down when that triggers or disarms a trap.
            let what = self.your_object_with_verb_capitalized(tool, None);
            let surface = self.surface(hero.x, hero.y);
            self.print_message(&format!("{what} merely scratches the {surface}."));
            self.hero_wipe_engraving(3);
        } else {
            let dig = &self.context.action.digging;
            if dig.position == hero && dig.level == here && dig.down {
                self.you(&format!("continue {digging_verb} downward."));
            } else {
                let dig = &mut self.context.action.digging;
                dig.chew = false;
                dig.down = true;
                dig.warned = false;
                dig.position = hero;
                dig.level = here;
                dig.effort = 0;
                self.you(&format!("start {digging_verb} downward."));
                if self.hero.shops[0] != 0 {
                    self.shopkeeper_sees_digging(false);
                    self.add_damage(hero.x, hero.y, SHOP_PIT_COST);
                }
            }
            self.context.loop_state.did_dig_message = false;
            self.context
                .set_occupation(OccupationAction::Dig, digging_verb, 0);
        }
    }

    /// Whether someone (never a breaking object) may dig down at (`x`, `y`).
    /// C: dig.c:dig_check()
    fn dig_check(&self, digger: Digger, x: i16, y: i16) -> DigCheck {
        let here = self.hero.level;
        let cell = *self
            .level
            .cell(Coord { x, y })
            .expect("dig_check() is given the hero's place or a spot is_on_map() passed");
        let trap = self
            .level
            .trap_at(Coord { x, y })
            .map(|t| i32::from(self.level.traps[t].kind));
        if let Some(stairs) = self.level.stairway_at(x, y) {
            if self.level.stairs[stairs].is_ladder {
                DigCheck::OnLadder
            } else {
                DigCheck::OnStairs
            }
        } else if cell.terrain == Terrain::Throne && digger == Digger::Hero {
            DigCheck::Throne
        } else if cell.terrain == Terrain::Altar
            && (digger == Digger::Hero
                || self.level.altar_mask_at(&self.monsters, x, y) & crate::display::AM_SANCTUM != 0)
        {
            DigCheck::Altar
        } else if self.topology.is_named(here, "air") {
            DigCheck::AirLevel
        } else if self.topology.is_named(here, "water") {
            DigCheck::WaterLevel
        } else if cell.terrain.is_obstructed()
            && cell.terrain != Terrain::SecretDoor
            && cell.door_flags & W_NONDIGGABLE != 0
        {
            DigCheck::TooHard
        } else if matches!(trap, Some(MAGIC_PORTAL | VIBRATING_SQUARE)) {
            DigCheck::UndestroyableTrap
        } else if !self.level.can_dig_down(&self.topology, here) && !cell.can_dig {
            match trap {
                Some(kind) if !is_hole(kind) && !is_pit(kind) => DigCheck::DestroysTrap,
                Some(_) => DigCheck::CannotDig,
                None => DigCheck::PitOnly,
            }
        } else if self.level.object_kind_at(&self.objects, BOULDER, x, y) {
            DigCheck::Boulder
        } else if digger == Digger::BrokenWand
            && (trap.is_some() || self.is_pool(x, y) || self.level.is_lava(x, y))
        {
            // Digging by player handles pools separately.
            DigCheck::PoolOrTrap
        } else {
            DigCheck::Passed
        }
    }

    /// Tells why the hero can't dig at `at`.
    /// C: dig.c:digcheck_fail_message()
    fn report_dig_check(&mut self, result: DigCheck, at: Coord) {
        let Coord { x, y } = at;
        let axe = self
            .hero_extras
            .worn
            .weapon
            .is_some_and(|w| self.objects.is_axe(&self.catalog, w));
        let verb = if axe { "chop" } else { "dig in" };
        match result {
            DigCheck::AirLevel => self.you(&format!("cannot {verb} thin air.")),
            DigCheck::Altar => self.print_message_the("altar is too hard to break apart."),
            DigCheck::Boulder => {
                self.print_message(&format!("There isn't enough room to {verb} here."));
            }
            DigCheck::OnLadder => self.print_message_the("ladder resists your effort."),
            DigCheck::OnStairs => {
                self.print_message_the(&format!("stairs are too hard to {verb}."));
            }
            DigCheck::Throne => self.print_message_the("throne is too hard to break apart."),
            DigCheck::CannotDig | DigCheck::TooHard | DigCheck::UndestroyableTrap => {
                let surface = self.surface(x, y);
                self.print_message_the(&format!("{surface} here is too hard to {verb}."));
            }
            DigCheck::WaterLevel => {
                let water = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "water");
                self.print_message_the(&format!("{water} splashes and subsides."));
            }
            DigCheck::Passed
            | DigCheck::DestroysTrap
            | DigCheck::PitOnly
            | DigCheck::PoolOrTrap => {}
        }
    }

    /// The hero digs on: whether they go on doing so.
    /// C: dig.c:dig()
    pub(crate) fn dig(&mut self) -> bool {
        let Coord { x, y } = self.context.action.digging.position;
        let down = self.context.action.digging.down;
        let hero = self.hero.position;
        // Perhaps a nymph stole your pick-axe while you were busy digging, or
        // perhaps you teleported away.
        let Some(tool) = self.hero_extras.worn.weapon.filter(|&w| {
            self.objects.is_pick(&self.catalog, w) || self.objects.is_axe(&self.catalog, w)
        }) else {
            return false;
        };
        let near = if down {
            hero == Coord { x, y }
        } else {
            (x - hero.x).abs() <= 1 && (y - hero.y).abs() <= 1
        };
        if self.hero.swallowed || self.context.action.digging.level != self.hero.level || !near {
            return false;
        }
        let pick = self.objects.is_pick(&self.catalog, tool);
        let verb = if pick { "dig into" } else { "chop through" };
        let mut check = DigCheck::Passed;
        if down {
            check = self.dig_check(Digger::Hero, hero.x, hero.y);
            if check.failed() {
                self.report_dig_check(check, hero);
                return false;
            }
        } else if !self.level.may_dig(x, y) {
            let terrain = self.level.terrain_at(x, y);
            let target = self.dig_target(tool, x, y);
            if self.level.is_tree(terrain) && target == Some(DigTarget::Tree) {
                self.print_message("This tree seems to be petrified.");
                return false;
            }
            if terrain.is_obstructed() && target == Some(DigTarget::Rock) {
                let what = if self.level.is_portcullis(x, y) {
                    "drawbridge"
                } else {
                    "wall"
                };
                self.print_message(&format!("This {what} is too hard to {verb}."));
                return false;
            }
        }
        if self.hero.fumbling() && self.rng.below(3) == 0 {
            self.fumble_digging_tool(tool);
            return false;
        }
        let mut effort = 10
            + self.rng.below(5)
            + self.attribute_to_hit_bonus()
            + i32::from(self.objects.get(tool).special)
            - self.objects.greatest_erosion(tool)
            + i32::from(self.hero.damage_bonus);
        // C doubles all the effort so far, not only this turn's.
        effort += self.context.action.digging.effort;
        if self.hero_extras.race.species == PM_DWARF {
            effort *= 2;
        }
        self.context.action.digging.effort = effort;
        if down {
            return self.dig_into_floor(tool, check);
        }
        if effort > 100 {
            self.dig_through(tool, x, y);
            return false;
        }
        // Not enough effort has been spent yet.
        let target = self.dig_target(tool, x, y);
        let terrain = self.level.terrain_at(x, y);
        if terrain.is_wall() || target == Some(DigTarget::Door) {
            if !self.level.in_rooms(x, y, Some(RoomKind::Shop)).is_empty() {
                let what = if terrain == Terrain::Door {
                    "door"
                } else {
                    "wall"
                };
                self.print_message(&format!("This {what} seems too hard to {verb}."));
                return false;
            }
        } else if target.is_none() || (target == Some(DigTarget::Rock) && !terrain.is_obstructed())
        {
            return false; // Statue or boulder got taken.
        }
        if !self.context.loop_state.did_dig_message {
            let what = target.map_or("", DigTarget::name);
            self.you(&format!("hit the {what} with all your might."));
            self.wake_nearby_monsters(false);
            self.context.loop_state.did_dig_message = true;
        }
        true
    }

    /// C: dig.c:dig(), for Fumbling
    fn fumble_digging_tool(&mut self, tool: ObjectId) {
        match self.rng.below(3) {
            0 => {
                if self.welded(tool) {
                    let bounces = self.your_object_with_verb_capitalized(tool, Some("bounce"));
                    let hits = self.objects.object_tense(&self.catalog, tool, "hit");
                    if let Some(steed) = self.hero.steed {
                        let name = self.monster_name(steed);
                        self.print_message(&format!("{bounces} and {hits} {name}!"));
                    } else {
                        self.print_message(&format!("Ouch!  {bounces} and {hits} you!"));
                    }
                    let turns = 5 + self.rng.roll(5);
                    self.set_wounded_legs(RIGHT_SIDE, turns);
                } else {
                    let what = self.your_object_name(tool);
                    self.you(&format!("fumble and drop {what}."));
                    self.drop_carried(tool);
                }
            }
            1 => {
                let what = self.object_name(tool);
                let what = self.catalog.the(&mut self.program, &what);
                self.print_message(&format!("Bang!  You hit with the broad side of {what}!"));
                self.wake_nearby_monsters(false);
            }
            _ => self.your("swing misses its mark."),
        }
    }

    /// C: dig.c:dig(), down
    fn dig_into_floor(&mut self, tool: ObjectId, check: DigCheck) -> bool {
        let hero = self.hero.position;
        let trap = self.level.trap_at(hero);
        let kind = trap.map(|t| i32::from(self.level.traps[t].kind));
        let effort = self.context.action.digging.effort;
        if effort > 250 || kind == Some(HOLE) {
            self.dig_hole(false, false, hero);
            self.context.reset_digging();
            return false; // Done with digging.
        }
        if effort <= 50 || kind.is_some_and(|k| k == TRAPDOOR || is_pit(k)) {
            return true;
        }
        if let Some(trap) = trap {
            if kind == Some(LANDMINE) || (kind == Some(BEAR_TRAP) && self.hero.trap_turns == 0) {
                // Digging onto a set object trap triggers it.
                self.trigger_trap(trap, FORCETRAP);
                // Restart completely from scratch if we resume digging.
                self.context.reset_digging();
                return false;
            } else if kind == Some(BEAR_TRAP) {
                let luck = self.luck();
                let hard = if self.hero.fumbling() { 1 } else { 4 };
                if self.rng.luck_adjusted(7, luck) > hard {
                    let mut damage =
                        self.weapon_damage(tool, Creature::Hero) + self.strength_damage_bonus();
                    if damage < 1 {
                        damage = 1;
                    } else if self.hero_extras.worn.boots.is_some() {
                        damage = (damage + 1) / 2;
                    }
                    let foot = self.hero.body_part(&self.catalog, FOOT);
                    self.you(&format!("hit yourself in the {foot}."));
                    let his = if self.flags.female { "her" } else { "his" };
                    let story = format!("chopping off {his} own {foot}");
                    let damage = self.hero.maybe_half_physical_damage(damage);
                    self.lose_hit_points(damage, Killer::By(&story));
                } else {
                    let what = self.your_object_with_verb(tool, None);
                    self.you(&format!("destroy the bear trap with {what}."));
                    self.delete_trap(trap);
                    self.free_hero_from_trap(true); // Maybe Lev or Fly.
                }
                // We haven't made any progress toward a pit yet.
                self.context.action.digging.effort = 0;
                return false;
            } else if check == DigCheck::DestroysTrap {
                let t = &self.level.traps[trap];
                let (kind, seen) = (t.kind, t.seen);
                let name = self.trap_name(kind, false);
                if self.objects.is_pick(&self.catalog, tool) {
                    let name = if seen {
                        self.catalog.the(&mut self.program, &name)
                    } else {
                        an(&name)
                    };
                    let what = self.your_object_with_verb(tool, None);
                    self.you(&format!("destroy {name} with {what}."));
                }
                self.delete_trap(trap);
                self.context.action.digging.effort = 0;
                return false;
            }
        }
        // C also angers an altar's god here, but dig_check() stops that.
        if self.dig_hole(true, false, hero) {
            self.context.finish_digging();
        }
        false
    }

    /// The hero is through what was at (`x`, `y`).
    /// C: dig.c:dig()
    fn dig_through(&mut self, tool: ObjectId, x: i16, y: i16) {
        let at = Coord { x, y };
        let terrain = self.level.terrain_at(x, y);
        let target = self.dig_target(tool, x, y);
        let shop = self.level.shop_room_at(x, y) != 0;
        let mut damage = None;
        let on_earth = self.topology.is_named(self.hero.level, "earth");
        let dug = |g: &mut Game, terrain: Terrain, flags: u8| {
            let cell = g
                .level
                .cell_mut(at)
                .expect("the place being dug is next to the hero, on the map");
            cell.terrain = terrain;
            cell.door_flags = flags;
        };
        let flags = self
            .level
            .cell(at)
            .expect("the place being dug is next to the hero, on the map")
            .door_flags;
        // A trapped door keeps its flags until it explodes.
        let broken = |flags: u8| {
            if flags & D_TRAPPED != 0 {
                flags
            } else {
                D_BROKEN
            }
        };
        let text = if target == Some(DigTarget::Statue)
            && let Some(statue) = self.level.object_kind_id_at(&self.objects, STATUE, x, y)
        {
            if self.break_statue(statue) {
                "The statue shatters.".to_owned()
            } else {
                // It was a statue trap; break_statue() printed a message and
                // updated the screen.
                String::new()
            }
        } else if target == Some(DigTarget::Boulder)
            && let Some(boulder) = self.level.object_kind_id_at(&self.objects, BOULDER, x, y)
        {
            self.fracture_rock(boulder);
            if let Some(other) = self.level.object_kind_id_at(&self.objects, BOULDER, x, y) {
                // Another boulder here, restack it to the top.
                self.extract_object(other);
                self.place_object(other, x, y);
            }
            "The boulder falls apart.".to_owned()
        } else if matches!(
            terrain,
            Terrain::Stone | Terrain::SecretCorridor | Terrain::Tree
        ) {
            if on_earth {
                let o = self.objects.get(tool);
                let (blessed, cursed) = (o.blessed, o.cursed);
                let extends = blessed && self.rng.below(3) == 0;
                if extends
                    || (cursed && self.rng.below(4) == 0)
                    || (!blessed && self.rng.below(6) == 0)
                {
                    self.change_cave_around_hero(!extends);
                    self.context.stop_digging(&self.clock);
                    return;
                }
            }
            if target == Some(DigTarget::Tree) {
                dug(self, Terrain::Room, 0);
                if self.rng.below(5) == 0 {
                    self.make_tree_fruit(x, y);
                }
                if self.hero_extras.race.species == PM_ELF
                    || self.hero_extras.role.species == PM_RANGER
                {
                    self.adjust_alignment(-1);
                }
                "You cut down the tree.".to_owned()
            } else {
                dug(self, Terrain::Corridor, 0);
                "You succeed in cutting away some rock.".to_owned()
            }
        } else if terrain.is_wall() {
            if shop {
                // What a shop asks for a damaged wall.
                let cost = 10 * i64::from(self.condensed_strength());
                self.add_damage(x, y, cost);
                damage = Some("damage");
            }
            if self.level.is_maze {
                dug(self, Terrain::Room, 0);
            } else if self.level.is_cavernous && !self.level.in_town(at) {
                dug(self, Terrain::Corridor, 0);
            } else {
                dug(self, Terrain::Door, D_NODOOR);
            }
            "You make an opening in the wall.".to_owned()
        } else if terrain == Terrain::SecretDoor {
            self.secret_door_to_door(at);
            let cell = self
                .level
                .cell_mut(at)
                .expect("the place being dug is next to the hero, on the map");
            cell.door_flags = broken(cell.door_flags);
            "You break through a secret door!".to_owned()
        } else if self.level.closed_door(x, y) {
            let what = self.simple_object_names(tool);
            if shop {
                self.add_damage(x, y, SHOP_DOOR_COST);
                damage = Some("break");
            }
            dug(self, Terrain::Door, broken(flags));
            format!("You break through the door with your {what}.")
        } else {
            return; // Statue or boulder got taken.
        };
        if self.does_block(x, y) == 0 {
            self.display.unblock_point(x, y); // Vision: can see through.
        }
        self.feel_or_update_location(x, y);
        if !self.context.action.digging.quiet && !text.is_empty() {
            self.print_message(&text); // After newsym.
        }
        if let Some(damage) = damage {
            self.pay_for_damage(damage, false);
        }
        if on_earth && self.rng.below(3) == 0 {
            let species = if self.rng.below(2) != 0 {
                PM_EARTH_ELEMENTAL
            } else {
                PM_XORN
            };
            if self
                .make_monster(Some(species), Coord { x, y }, MM_NOMSG)
                .is_some()
            {
                self.print_message_the("debris from your digging comes to life!");
            }
        }
        let cell = self
            .level
            .cell_mut(at)
            .expect("the place being dug is next to the hero, on the map");
        if cell.terrain == Terrain::Door && cell.door_flags & D_TRAPPED != 0 {
            cell.door_flags = D_NODOOR;
            self.body_part_trapped("door", false);
            self.recalculate_block_point(x, y);
            self.update_location(x, y);
        }
        self.context.stop_digging(&self.clock);
    }

    /// On the Plane of Earth, a cave opens around the hero, or if it `collapses`
    /// is filled with rock.
    /// C: dig.c:mkcavearea()
    fn change_cave_around_hero(&mut self, collapses: bool) {
        let hero = self.hero.position;
        let was_lit = self.hero.was_lit_around(&self.level);
        let in_corridor = self.level.terrain_at(hero.x, hero.y) == Terrain::Corridor;
        self.print_message(if collapses {
            "Crash!  The ceiling collapses around you!"
        } else if in_corridor {
            "A mysterious force creates a cave around you!"
        } else {
            "A mysterious force extends the cave around you!"
        });
        let messages = self.interface.windows.message;
        self.window.display_window(messages, true);
        for distance in 1..=2 {
            let (left, right) = (hero.x - distance, hero.x + distance);
            // The area is wider than it is high.
            let (top, bottom) = (hero.y - 1, hero.y + 1);
            if distance < 2 {
                for x in left + 1..right {
                    self.change_cave_place(Coord { x, y: top }, was_lit, collapses);
                    self.change_cave_place(Coord { x, y: bottom }, was_lit, collapses);
                }
            }
            for y in top..=bottom {
                self.change_cave_place(Coord { x: left, y }, was_lit, collapses);
                self.change_cave_place(Coord { x: right, y }, was_lit, collapses);
            }
            self.flush_screen(true); // Make sure the new glyphs show up.
            self.window.delay_output();
        }
        if !collapses && in_corridor {
            self.level
                .cell_mut(hero)
                .expect("the hero's place is on the map")
                .terrain = Terrain::Room;
            if was_lit {
                self.level.set_was_lit(hero, true);
            }
            self.update_location(hero.x, hero.y); // In case player is invisible.
        }
        self.display.vision.full_recalc = true; // Everything changed.
    }

    /// The cave grows at `at`, or if it `collapses` is filled.
    /// C: dig.c:mkcavepos()
    fn change_cave_place(&mut self, at: Coord, was_lit: bool, collapses: bool) {
        let Coord { x, y } = at;
        if !crate::dungeon::level::is_on_map(x, y) {
            return;
        }
        let terrain = self.level.terrain_at(x, y);
        if collapses {
            // Don't cover the portal.
            if terrain.is_obstructed() || self.level.trap_at(at).is_some() {
                return;
            }
            // Make sure crucial monsters survive.
            if let Some(monster) = self.level.monster_at_position(x, y)
                && !self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .passes_walls()
            {
                self.relocate_monster_with(monster, crate::dungeon::teleport::RLOC_NOMSG);
            }
        } else if terrain == Terrain::Room {
            return;
        }
        self.display.unblock_point(x, y); // Make sure vision knows this location is open.
        // Fake out saved state.
        self.level.set_seen_angles(at, 0);
        if was_lit {
            self.level.set_was_lit(at, !collapses);
        }
        let cell = self
            .level
            .cell_mut(at)
            .expect("is_on_map() checked the spot above");
        cell.door_flags = 0;
        cell.lit = !collapses;
        cell.horizontal = false;
        cell.terrain = if collapses {
            Terrain::Stone
        } else {
            Terrain::Room
        };
        // Short-circuit vision recalc.
        self.display.vision.set_could_see_bits_at(
            x,
            y,
            crate::display::vision::IN_SIGHT | crate::display::vision::COULD_SEE,
        );
        self.feel_or_update_location(x, y);
    }

    /// The watchman `watchman`, or else any who can see the hero, objects to
    /// damage to the town's walls, doors, trees or fountains at (`x`, `y`); by
    /// magic (`zap`) it is a crime at once.
    /// C: dig.c:watch_dig()
    /// C: dig.c:watchman_canseeu()
    pub(crate) fn watchman_sees_digging(
        &mut self,
        watchman: Option<MonsterId>,
        x: i16,
        y: i16,
        zap: bool,
    ) {
        let terrain = self.level.terrain_at(x, y);
        if !self.level.in_town(Coord { x, y })
            || !(self.level.closed_door(x, y)
                || terrain == Terrain::SecretDoor
                || terrain.is_wall()
                || terrain == Terrain::Fountain
                || self.level.is_tree(terrain))
        {
            return;
        }
        let watchman = watchman.or_else(|| {
            self.monsters
                .monster_chain(self.level.monsters)
                .into_iter()
                .find(|&id| {
                    let m = self.monsters.get(id);
                    !m.is_dead()
                        && self.monsters.monster_type_of(&self.catalog, id).is_watch()
                        && m.can_see
                        && self.monster_can_see_hero(id)
                        && m.peaceful
                })
        });
        if watchman.is_none() {
            return;
        }
        if zap || self.context.action.digging.warned {
            self.verbalize("Halt, vandal!  You're under arrest!");
            let deaf = self.hero.deaf();
            self.anger_guards(deaf);
        } else {
            let what = if terrain == Terrain::Door {
                "door"
            } else if self.level.is_tree(terrain) {
                "tree"
            } else if terrain.is_obstructed() {
                "wall"
            } else {
                "fountain"
            };
            self.verbalize(&format!("Hey, stop damaging that {what}!"));
            self.context.action.digging.warned = true;
        }
        if self.context.is_digging() {
            self.stop_occupation();
        }
    }

    /// A hero whose form tunnels without a pick chews on what is at (`x`,
    /// `y`): true while that is not through.
    /// C: hack.c:still_chewing()
    pub(crate) fn still_chewing(&mut self, x: i16, y: i16) -> bool {
        let at = Coord { x, y };
        let boulder = self.level.boulder_at(&self.objects, x, y);
        let you = self.creature_type(Creature::Hero);
        if self.context.action.digging.down {
            // Not continuing previous dig (with pick-axe).
            self.context.forget_digging();
        }
        let cell = *self
            .level
            .cell(at)
            .expect("still_chewing() is given the hero's place or a step on the map");
        let terrain = cell.terrain;
        let bars = terrain == Terrain::IronBars;
        let tree = self.level.is_tree(terrain);
        let rock = terrain.is_obstructed();
        let effort = i32::from(self.hero.damage_bonus);
        let digging = &self.context.action.digging;
        if boulder.is_none()
            && ((rock && !self.level.may_dig(x, y))
                || (bars && cell.door_flags & W_NONDIGGABLE != 0))
        {
            let what = if bars {
                "bars"
            } else if tree {
                "tree"
            } else {
                "hard stone"
            };
            self.you(&format!("hurt your teeth on the {what}."));
            self.set_multi_turn(0);
            return true;
        }
        if bars && you.metallivorous() && self.hero.nutrition > 1500 {
            self.you("are too full to eat the bars.");
            self.set_multi_turn(0);
            return true;
        }
        if !digging.chew || digging.position != at || digging.level != self.hero.level {
            let hero_level = self.hero.level;
            let digging = &mut self.context.action.digging;
            digging.down = false;
            digging.chew = true;
            digging.warned = false;
            digging.position = at;
            digging.level = hero_level;
            // Solid rock takes more work & time to dig through.
            digging.effort = if rock && !tree { 30 } else { 60 } + effort;
            let on = if boulder.is_some() || tree || bars {
                "on a"
            } else {
                "a hole in the"
            };
            let what = if boulder.is_some() {
                "boulder"
            } else if tree {
                "tree"
            } else if rock {
                "rock"
            } else if bars {
                "bar"
            } else {
                "door"
            };
            self.you(&format!("start chewing {on} {what}."));
            self.watchman_sees_digging(None, x, y, false);
            return true;
        }
        self.context.action.digging.effort += 30 + effort;
        if self.context.action.digging.effort <= 100 {
            if self.flags.verbose {
                let what = if boulder.is_some() {
                    "boulder"
                } else if tree {
                    "tree"
                } else if rock {
                    "rock"
                } else if bars {
                    "bars"
                } else {
                    "door"
                };
                self.you(&format!("continue chewing on the {what}."));
            }
            self.watchman_sees_digging(None, x, y, false);
            return true;
        }
        // Okay, you've chewed through something.
        if self.hero.first_breach(|c| &mut c.food) {
            let what = if boulder.is_some() {
                "a boulder"
            } else if tree {
                "a tree"
            } else if rock {
                "rock"
            } else if bars {
                "iron bars"
            } else {
                "a door"
            };
            let text = format!("ate for the first time, by chewing through {what}");
            self.live_log(crate::command::chronicle::LOG_CONDUCT, &text);
        }
        self.hero.nutrition += self.rng.roll(20);
        let mut text = "";
        let mut damage = None;
        let shop = !self.level.in_rooms(x, y, Some(RoomKind::Shop)).is_empty();
        let became = |g: &mut Self, terrain: Terrain, flags: u8| {
            let cell = g
                .level
                .cell_mut(at)
                .expect("still_chewing() is given the hero's place or a step on the map");
            cell.terrain = terrain;
            cell.door_flags = flags;
        };
        if let Some(boulder) = boulder {
            self.destroy_object(boulder); // Boulder goes bye-bye.
            self.you("eat the boulder."); // Yum.
            // The location could still block because of more than one boulder,
            // or a boulder stuck in a wall, stone or door.
            if rock
                || self.level.closed_door(x, y)
                || self.level.boulder_at(&self.objects, x, y).is_some()
            {
                self.display.block_point(x, y); // That will have unblocked the point.
                self.context.forget_digging();
                return true;
            }
        } else if terrain.is_wall() {
            if shop {
                // What a shop asks for a damaged wall.
                let cost = 10 * i64::from(self.condensed_strength());
                self.add_damage(x, y, cost);
                damage = Some("damage");
            }
            text = "chew a hole in the wall.";
            if self.level.is_maze {
                self.level
                    .cell_mut(at)
                    .expect("still_chewing() is given the hero's place or a step on the map")
                    .terrain = Terrain::Room;
            } else if self.level.is_cavernous && !self.level.in_town(at) {
                self.level
                    .cell_mut(at)
                    .expect("still_chewing() is given the hero's place or a step on the map")
                    .terrain = Terrain::Corridor;
            } else {
                became(self, Terrain::Door, D_NODOOR);
            }
        } else if tree {
            text = "chew through the tree.";
            self.level
                .cell_mut(at)
                .expect("still_chewing() is given the hero's place or a step on the map")
                .terrain = Terrain::Room;
        } else if bars {
            if you.metallivorous() {
                // Arbitrary amount; unlike proper eating, nutrition is
                // bestowed in a lump sum at the end.
                let nutrition = self.catalog.object_types.types[HEAVY_IRON_BALL.index()].weight;
                self.more_hungry(-(nutrition as i32));
            }
            text = if self.hero.is_at(x, y) {
                "devour the iron bars."
            } else {
                "eat through the bars."
            };
            self.dissolve_iron_bars(x, y);
        } else if terrain == Terrain::SecretDoor {
            if cell.door_flags & D_TRAPPED != 0 {
                self.level
                    .cell_mut(at)
                    .expect("still_chewing() is given the hero's place or a step on the map")
                    .door_flags = D_NODOOR;
                self.body_part_trapped("secret door", false);
            } else {
                text = "chew through the secret door.";
                self.level
                    .cell_mut(at)
                    .expect("still_chewing() is given the hero's place or a step on the map")
                    .door_flags = D_BROKEN;
            }
            self.level
                .cell_mut(at)
                .expect("still_chewing() is given the hero's place or a step on the map")
                .terrain = Terrain::Door;
        } else if terrain == Terrain::Door {
            if shop {
                self.add_damage(x, y, SHOP_DOOR_COST);
                damage = Some("break");
            }
            if cell.door_flags & D_TRAPPED != 0 {
                self.level
                    .cell_mut(at)
                    .expect("still_chewing() is given the hero's place or a step on the map")
                    .door_flags = D_NODOOR;
                self.body_part_trapped("door", false);
            } else {
                text = "chew through the door.";
                self.level
                    .cell_mut(at)
                    .expect("still_chewing() is given the hero's place or a step on the map")
                    .door_flags = D_BROKEN;
            }
        } else {
            text = "chew a passage through the rock.";
            self.level
                .cell_mut(at)
                .expect("still_chewing() is given the hero's place or a step on the map")
                .terrain = Terrain::Corridor;
        }
        self.recalculate_block_point(x, y);
        self.update_location(x, y);
        if !text.is_empty() {
            self.you(text); // After newsym.
        }
        if let Some(damage) = damage {
            self.pay_for_damage(damage, false);
        }
        self.context.forget_digging();
        false
    }

    /// A random fruit falls from a tree to (`x`, `y`).
    /// C: mkobj.c:rnd_treefruit_at()
    pub(super) fn make_tree_fruit(&mut self, x: i16, y: i16) -> ObjectId {
        const FRUITS: [ObjectTypeId; 5] = [APPLE, ORANGE, PEAR, BANANA, EUCALYPTUS_LEAF];
        let fruit = FRUITS[self.rng.below(FRUITS.len() as i32) as usize];
        self.make_object_at(fruit, x, y, true, false)
    }

    /// What fills a hole dug at (`x`, `y`): nearby liquid, or nothing
    /// (`Terrain::Room`); with `always`, if there is any nearby.
    /// C: dig.c:fillholetyp()
    pub(crate) fn hole_filling(&mut self, x: i16, y: i16, always: bool) -> Terrain {
        let (mut pools, mut moats, mut lavas) = (0, 0, 0);
        for near_x in (x - 1).max(1)..=(x + 1).min(crate::dungeon::level::COLNO as i16 - 1) {
            for near_y in (y - 1).max(0)..=(y + 1).min(crate::dungeon::level::ROWNO as i16 - 1) {
                if self.is_moat(near_x, near_y) {
                    moats += 1;
                } else if self.is_pool(near_x, near_y) {
                    pools += 1;
                } else if self.level.is_lava(near_x, near_y) {
                    lavas += 1;
                }
            }
        }
        if !always {
            pools /= 3; // Not as much liquid as the others.
        }
        if (lavas > moats + pools && self.rng.below(lavas + 1) != 0) || (lavas > 0 && always) {
            Terrain::LavaPool
        } else if moats > 0 && (self.rng.below(moats + 1) != 0 || always) {
            Terrain::Moat
        } else if pools > 0 && (self.rng.below(pools + 1) != 0 || always) {
            Terrain::Pool
        } else {
            Terrain::Room
        }
    }

    /// The hero digs a pit (only, if `pit_only`) or hole at `at`, perhaps
    /// `by_magic`: whether they did.
    /// C: dig.c:dighole()
    pub(super) fn dig_hole(&mut self, pit_only: bool, by_magic: bool, at: Coord) -> bool {
        let terrain = self.level.terrain_at(at.x, at.y);
        let dug = self.try_to_dig_hole(pit_only, by_magic, at);
        self.check_former_ice(at, terrain);
        dug
    }

    /// Where ice was, objects and timers no longer depend on it.
    /// C: hack.c:spot_checks()
    pub(crate) fn check_former_ice(&mut self, at: Coord, old_terrain: Terrain) {
        use crate::dungeon::drawbridge::{DB_ICE, DB_UNDER};
        let Coord { x, y } = at;
        let terrain = self.level.terrain_at(x, y);
        let gone = match old_terrain {
            Terrain::DrawbridgeUp => {
                terrain != old_terrain || self.level.door_flags_at(x, y) & DB_UNDER != DB_ICE
            }
            Terrain::Ice => terrain != old_terrain,
            _ => false,
        };
        if gone {
            // Make sure there's no such timer.
            if self.level_extras.spot_time_left(
                &self.clock,
                Coord { x, y },
                crate::timer::MELT_ICE_AWAY,
            ) != 0
            {
                self.level_extras
                    .spot_stop_timers(x, y, crate::timer::MELT_ICE_AWAY);
            }
            // Adjust things affected by the ice.
            self.object_ice_effects(x, y, false);
        }
    }

    fn report_floor_too_hard(&mut self, at: Coord) {
        let there = if self.hero.is_at(at.x, at.y) { "" } else { "t" };
        let surface = self.surface(at.x, at.y);
        self.print_message_the(&format!("{surface} {there}here is too hard to dig in."));
    }

    /// C: dig.c:dighole()
    fn try_to_dig_hole(&mut self, pit_only: bool, by_magic: bool, at: Coord) -> bool {
        const FILLS: &str = "As you dig, the hole fills with %s!";
        let Coord { x, y } = at;
        let trap = self.level.trap_at(at);
        let kind = trap.map(|t| i32::from(self.level.traps[t].kind));
        let check = self.dig_check(Digger::Hero, x, y);
        let no_hole = matches!(check, DigCheck::CannotDig | DigCheck::TooHard);
        let terrain = self.level.terrain_at(x, y);
        if matches!(kind, Some(MAGIC_PORTAL | VIBRATING_SQUARE))
            || (trap.is_some() && no_hole)
            || (terrain.is_obstructed()
                && terrain != Terrain::SecretDoor
                && self.level.door_flags_at(x, y) & W_NONDIGGABLE != 0)
        {
            self.report_floor_too_hard(at);
            return false;
        }
        if matches!(
            kind,
            Some(TELEP_TRAP | LEVEL_TELEP | MAGIC_TRAP | ANTI_MAGIC | POLY_TRAP)
        ) {
            let damage = 20 + self.rng.dice(3, 6);
            self.explode(
                x,
                y,
                0,
                damage,
                crate::combat::explosions::BlastSource::Trap,
                crate::combat::explosions::BlastLook::Magical,
                false,
            );
            if let Some(trap) = self.level.trap_at(at) {
                self.delete_trap(trap);
            }
            self.update_location(x, y);
            return false;
        }
        if self.is_pool(x, y) || self.level.is_lava(x, y) {
            let liquid = if self.level.is_lava(x, y) {
                "lava"
            } else {
                "water"
            };
            let liquid = self
                .hero
                .hallucination_liquid(&self.program, &mut self.rng, liquid);
            self.print_message_the(&format!(
                "{liquid} sloshes furiously for a moment, then subsides."
            ));
            self.wake_nearby_monsters(false); // Splashing.
            return false;
        }
        if terrain == Terrain::DrawbridgeDown || self.level.is_drawbridge_wall(x, y) {
            // Drawbridge_down is the platform crossing the moat when the bridge
            // is extended; drawbridge_wall is the open "doorway" or closed
            // "door" where the portcullis/mechanism is located.
            if pit_only {
                self.print_message_the("drawbridge seems too hard to dig through.");
                return false;
            }
            // If under the portcullis, the bridge is adjacent.
            if let Some(span) = self.level.drawbridge_span(x, y) {
                self.destroy_drawbridge(span);
            }
            return true;
        }
        if let Some(boulder) = self.level.object_kind_id_at(&self.objects, BOULDER, x, y) {
            if let Some(trap) = trap.filter(|_| kind.is_some_and(is_pit))
                && self.rng.below(2) != 0
            {
                let adjacent = if self.hero.is_at(x, y) {
                    ""
                } else {
                    "adjacent "
                };
                self.print_message_the(&format!("boulder settles into the {adjacent}pit."));
                self.level.traps[trap].kind = PIT as u8; // Crush spikes.
            } else {
                // Digging makes a hole, but the boulder immediately fills it.
                self.print_message("KADOOM!  The boulder falls in!");
                self.wake_nearby_monsters(false);
                if let Some(trap) = trap {
                    self.remove_floor_trap(trap);
                }
            }
            self.destroy_object(boulder);
            return false;
        }
        match terrain {
            Terrain::Grave => {
                self.make_dug_hole(Digger::Hero, at, PIT);
                self.dig_up_grave(at);
                return true;
            }
            Terrain::DrawbridgeUp => {
                // Must be floor or ice, other cases handled above. Dig "pit" and
                // let fluid flow in (if possible).
                use crate::dungeon::drawbridge::{DB_LAVA, DB_MOAT, DB_UNDER};
                let filling = self.hole_filling(x, y, false);
                if filling == Terrain::Room {
                    self.report_floor_too_hard(at);
                    return false;
                }
                let under = if filling == Terrain::LavaPool {
                    DB_LAVA
                } else {
                    DB_MOAT
                };
                self.level
                    .set_door_flags(x, y, |flags| flags & !DB_UNDER | under);
                self.liquid_flows(at, filling, trap, Some(FILLS));
                return true;
            }
            // The following two are here for the wand of digging.
            Terrain::Throne => {
                self.print_message_the("throne is too hard to break apart.");
                return false;
            }
            Terrain::Altar => {
                self.print_message_the("altar is too hard to break apart.");
                return false;
            }
            _ => {}
        }
        let filling = self.hole_filling(x, y, false);
        self.level.set_door_flags(x, y, |_| 0);
        if filling != Terrain::Room {
            if !self.digging_wrecks_furniture(at, true) {
                self.level
                    .cell_mut(at)
                    .expect("dig_hole() digs at the hero's place or a spot is_on_map() passed")
                    .terrain = filling;
                self.liquid_flows(at, filling, trap, Some(FILLS));
            }
            return true;
        }
        // Magical digging disarms settable traps.
        if by_magic && let Some(trap) = trap {
            // Convert trap into buried object (deletes trap).
            match i32::from(self.level.traps[trap].kind) {
                LANDMINE => self.trap_becomes_object(trap, LAND_MINE, 1, true),
                BEAR_TRAP => self.trap_becomes_object(trap, BEARTRAP, 1, true),
                _ => {}
            }
        }
        // Finally we get to make a hole.
        let kind =
            if no_hole || pit_only || matches!(check, DigCheck::DestroysTrap | DigCheck::PitOnly) {
                PIT
            } else {
                HOLE
            };
        self.make_dug_hole(Digger::Hero, at, kind);
        true
    }

    /// The hero has dug up the grave at `at`.
    /// C: dig.c:dig_up_grave()
    fn dig_up_grave(&mut self, at: Coord) {
        let Coord { x, y } = at;
        // Grave-robbing is frowned upon...
        self.exercise(A_WIS, false);
        let alignment = self.hero.alignment;
        let side = i32::from(alignment.kind).signum();
        if self.hero_extras.role.species == PM_ARCHEOLOGIST {
            self.adjust_alignment(-side * 3);
            self.you_feel("like a despicable grave-robber!");
        } else if self.hero_extras.role.species == PM_SAMURAI {
            self.adjust_alignment(-side);
            self.you("disturb the honorable dead!");
        } else if alignment.kind > 0 {
            if alignment.record > -10 {
                self.adjust_alignment(-1);
            }
            self.you("have violated the sanctity of this grave!");
        }
        // In a grave, C's `emptygrave` is the door flags.
        let empty = self.level.door_flags_at(x, y) != 0;
        let what = if empty { -1 } else { self.rng.below(5) };
        match what {
            0 | 1 => {
                const TAINT_AGE: i64 = 100;
                self.you("unearth a corpse.");
                let corpse = self.make_topten_object(CORPSE, x, y);
                self.objects.get_mut(corpse).age -= TAINT_AGE + 1; // This is an *old* corpse.
            }
            2 | 3 => {
                let zombie = what == 2;
                if !self.hero.blind() {
                    self.print_message(match (zombie, self.hero.hallucination()) {
                        (true, true) => "Dude!  The living dead!",
                        (true, false) => "The grave's owner is very upset!",
                        (false, true) => "I want my mummy!",
                        (false, false) => "You've disturbed a tomb!",
                    });
                }
                let class = if zombie { S_ZOMBIE } else { S_MUMMY };
                let species = self.random_species_of_class(class, GenerationFlags::empty());
                self.make_monster(species, Coord { x, y }, MM_NOMSG);
            }
            _ => self.print_message_the("grave is unoccupied.  Strange..."),
        }
        let cell = self
            .level
            .cell_mut(at)
            .expect("dig_hole() digs at the hero's place or a spot is_on_map() passed");
        cell.terrain = Terrain::Room;
        cell.door_flags = 0;
        cell.horizontal = false;
        self.level.delete_engraving_at(x, y);
        self.update_location(x, y);
    }

    /// Digging at `at` breaks a fountain, sink or drawbridge there: whether
    /// there was one.
    /// C: dig.c:furniture_handled()
    fn digging_wrecks_furniture(&mut self, at: Coord, by_hero: bool) -> bool {
        let Coord { x, y } = at;
        let terrain = self.level.terrain_at(x, y);
        if terrain == Terrain::Fountain {
            self.fountain_gushes(false);
            // Force it to dry up.
            self.level
                .set_door_flags(x, y, |flags| flags | crate::action::fountain::WARNED);
            self.dry_up_fountain(x, y, by_hero);
        } else if terrain == Terrain::Sink {
            self.break_sink(Coord { x, y });
        } else if terrain == Terrain::DrawbridgeDown || self.level.is_drawbridge_wall(x, y) {
            // If under the portcullis, the bridge is adjacent.
            if let Some(span) = self.level.drawbridge_span(x, y) {
                self.destroy_drawbridge(span);
            }
        } else {
            return false;
        }
        true
    }

    /// Liquid, which the caller has made the terrain at `at`, flows in where
    /// `trap` was; `message` has "%s" for what it is.
    /// C: dig.c:liquid_flow()
    pub(crate) fn liquid_flows(
        &mut self,
        at: Coord,
        liquid: Terrain,
        trap: Option<usize>,
        message: Option<&str>,
    ) {
        let Coord { x, y } = at;
        if !self.is_pool(x, y) && !self.level.is_lava(x, y) {
            return;
        }
        if let Some(trap) = trap {
            self.remove_floor_trap(trap); // Will untrap monster if one is here.
        }
        // If any objects were frozen here, they're released now.
        self.object_ice_effects(x, y, true);
        self.unearth_objects(x, y);
        let lava = liquid == Terrain::LavaPool;
        if let Some(message) = message {
            let name = self.hero.hallucination_liquid(
                &self.program,
                &mut self.rng,
                if lava { "lava" } else { "water" },
            );
            self.print_message(&message.replacen("%s", name, 1));
        }
        // Handle object damage before hero damage; affects potential bones.
        let objects = self.level.objects_at[cell_index(x, y)];
        if objects.is_some() {
            if lava {
                self.fire_damage_chain(objects, true, true, Coord { x, y });
            } else {
                self.water_damage_chain(objects, true);
            }
        }
        // Damage to the hero.
        if self.hero.is_at(x, y) {
            self.pool_effects(false);
        } else if let Some(monster) = self.level.monster_at_position(x, y) {
            self.monster_in_liquid(monster);
        }
    }

    /// Boulders at (`x`, `y`) fall into the liquid that is there now.
    /// C: apply.c:maybe_dunk_boulders()
    pub(crate) fn boulders_sink_in_liquid(&mut self, x: i16, y: i16) {
        while (self.is_pool(x, y) || self.level.is_lava(x, y))
            && let Some(boulder) = self.level.object_kind_id_at(&self.objects, BOULDER, x, y)
        {
            self.extract_object(boulder);
            self.boulder_hits_pool(boulder, x, y, false);
        }
    }

    /// `digger` makes a trap of `kind` (`PIT` or `HOLE`) at `at`.
    /// C: dig.c:digactualhole()
    fn make_dug_hole(&mut self, digger: Digger, at: Coord, kind: i32) {
        let Coord { x, y } = at;
        let by_hero = digger == Digger::Hero;
        let at_hero = self.hero.is_at(x, y);
        if at_hero && self.hero.trap_turns != 0 {
            if self.hero.trap_type == HOLD_BURIED_BALL {
                self.buried_ball_to_punishment();
            } else if self.hero.trap_type == HOLD_IN_FLOOR {
                self.free_hero_from_trap(false);
            }
        }
        // These furniture checks were in dighole(), but wand breaking allows
        // dig-down on them as well.
        if self.digging_wrecks_furniture(at, by_hero) {
            return;
        }
        let terrain = self.level.terrain_at(x, y);
        let shop_door = terrain == Terrain::Door && self.level.shop_room_at(x, y) != 0;
        // Creating the trap might change the terrain, but the messages come
        // after that, so prepare in advance.
        let mut surface = self.surface(x, y);
        let mut altar = 0;
        let furniture = terrain.is_furniture().then(|| {
            let what = surface;
            surface = if self.topology.is_named(self.hero.level, "earth") {
                "ground"
            } else {
                "floor"
            };
            if terrain == Terrain::Altar {
                altar = crate::monster::priest::altar_alignment(
                    self.level.altar_mask_at(&self.monsters, x, y) & !crate::display::AM_SANCTUM,
                );
                format!("{} {what}", crate::hero::role::alignment_text(altar))
            } else {
                what.to_owned()
            }
        });
        let pile = |g: &Game| g.level.objects_at[cell_index(x, y)];
        let old_objects = pile(self);
        let Some(trap) = self.make_trap(at, kind) else {
            return;
        };
        let new_objects = pile(self);
        // A broken wand means the hero broke it, so blame them for it.
        self.level.traps[trap].made_by_hero = true;
        self.level.traps[trap].seen = false;
        let in_sight = self.display.vision.can_see_location(x, y);
        if in_sight {
            self.see_trap(trap);
        } else if by_hero {
            self.feel_trap(trap);
        }
        let name = self.trap_name(kind as u8, true);
        if by_hero {
            if at_hero {
                let how = if kind == HOLE { "through" } else { "in" };
                self.you(&format!("dig {} {how} the {surface}.", an(&name)));
            } else {
                self.you(&format!("dig an adjacent {name}."));
            }
        } else if in_sight && self.flags.verbose {
            if terrain <= Terrain::DrawbridgeWall {
                self.print_message_the(&format!("{surface} crumbles into {}.", an(&name)));
            } else {
                let what = crate::object::names::grammar::an_upper(&name);
                self.print_message(&format!("{what} appears in the {surface}."));
            }
        }
        if let Some(furniture) = furniture.filter(|_| in_sight) {
            self.print_message_the(&format!("{furniture} falls into the {name}!"));
        }
        // Wrath should immediately follow altar destruction message.
        if terrain == Terrain::Altar {
            self.desecrate_altar(false, altar);
        }
        // In case we're digging down while encased in solid rock which is
        // blocking levitation or flight.
        if kind == PIT {
            if shop_door {
                self.pay_for_damage("ruin", false);
            } else {
                self.add_damage(x, y, SHOP_PIT_COST);
            }
            if by_hero {
                self.wake_nearby_monsters(false);
            }
            self.switch_terrain();
            if at_hero {
                if self.hero.levitation() || self.flying() {
                    self.free_hero_from_trap(true);
                } else {
                    let turns = self.rng.range(4, 2) as u32;
                    self.set_hero_trapped(turns, HOLD_PIT);
                    self.display.vision.full_recalc = true; // Vision limits change.
                }
                if old_objects != new_objects {
                    self.pickup(1); // Something unearthed; detects pit.
                }
            } else if let Some(monster) = self.level.monster_at_position(x, y) {
                let t = self.monsters.monster_type_of(&self.catalog, monster);
                if t.is_flyer() || t.is_floater() {
                    if self.can_see_monster(monster) {
                        let who = self.monster_name_upper(monster);
                        let how = if t.is_flyer() { "flies" } else { "floats" };
                        self.print_message(&format!("{who} {how} over the pit."));
                    }
                } else {
                    self.trigger_monster_trap(monster, 0);
                }
            }
        } else if at_hero {
            self.switch_terrain();
            let mut stays = self.hero.levitation() || self.flying() || self.hero.stuck_to.is_some();
            // A leashed pet may not be able to fall right now.
            if !stays && self.leashed_pet_is_away() {
                self.you("are jerked back by your pet!");
                stays = true;
            }
            if stays {
                // Floor objects get a chance of falling down.
                if new_objects.is_some() {
                    self.impact_drop(None, x, y, None);
                }
                if old_objects != new_objects {
                    self.pickup(1);
                }
                if shop_door {
                    self.pay_for_damage("ruin", false);
                }
            } else {
                if self.hero.shops[0] != 0 {
                    self.shopkeeper_sees_digging(true); // Might snatch pack.
                } else {
                    // Handle any earlier hero-caused damage.
                    self.pay_for_damage("dig into", true);
                }
                self.you("fall through...");
                let mut below = self.hero.level;
                below.level += 1;
                self.go_to_level(below, false, true, false);
                // Messages for arriving in special rooms.
                self.spot_effects(false);
            }
        } else {
            if shop_door {
                self.pay_for_damage("ruin", false);
            }
            if new_objects.is_some() {
                self.impact_drop(None, x, y, None);
            }
            if let Some(monster) = self.level.monster_at_position(x, y) {
                self.monster_falls_into_dug_hole(monster);
            }
        }
    }

    /// Breaking a wand of digging makes a hole at (`x`, `y`), next to or under
    /// the hero; `filled` says if one has filled already. Whether it damages a
    /// shop.
    /// C: apply.c:do_break_wand(), for WAN_DIGGING
    pub(super) fn broken_wand_digs(
        &mut self,
        wand: ObjectId,
        at: Coord,
        filled: &mut bool,
    ) -> bool {
        let Coord { x, y } = at;
        let mut damage = false;
        let check = self.dig_check(Digger::BrokenWand, x, y);
        if !check.failed() || check == DigCheck::Boulder {
            let terrain = self.level.terrain_at(x, y);
            if terrain.is_wall() || terrain == Terrain::Door {
                // Normally, pits and holes don't anger guards, but they do if it's
                // a wall or door that's being dug.
                self.watchman_sees_digging(None, x, y, true);
                damage = self.level.shop_room_at(x, y) != 0;
            }
            // Let liquid flow into the newly created pits; adjust corresponding
            // code in music.c for drum of earthquake if you alter this sequence.
            if terrain == Terrain::Ice {
                self.level_extras
                    .spot_stop_timers(x, y, crate::timer::MELT_ICE_AWAY);
            }
            let filling = self.hole_filling(x, y, false);
            if filling != Terrain::Room {
                let cell = self
                    .level
                    .cell_mut(at)
                    .expect("do_break_wand() skips the spots off the map");
                cell.terrain = filling;
                cell.door_flags = 0;
                let message = (!*filled).then_some("Some holes are quickly filled with %s!");
                let trap = self.level.trap_at(at);
                self.liquid_flows(at, filling, trap, message);
                *filled = true;
            } else {
                let charges = i32::from(self.objects.get(wand).special);
                let shallow = self.rng.below(charges) < 3
                    || (!self.level.can_dig_down(&self.topology, self.hero.level)
                        && !self
                            .level
                            .cell(at)
                            .expect("do_break_wand() skips the spots off the map")
                            .can_dig);
                let kind = if shallow { PIT } else { HOLE };
                self.make_dug_hole(Digger::BrokenWand, at, kind);
            }
        }
        self.fill_pit(x, y);
        self.boulders_sink_in_liquid(x, y);
        self.recalculate_block_point(x, y);
        damage
    }

    /// Whether a zap from a pit can dig another at `at`; says why not.
    /// C: dig.c:adj_pit_checks()
    fn can_dig_adjacent_pit(&mut self, at: Coord) -> bool {
        const FOUNDATION: &str = "The foundation is too hard to dig through from this angle.";
        let Coord { x, y } = at;
        let terrain = self.level.terrain_at(x, y);
        // C clears the flags here, so that it finds neither a closed door nor
        // rock that cannot be dug (UB-060, bug-compatible with C).
        self.level.set_door_flags(x, y, |_| 0);
        if self.is_pool(x, y) || self.level.is_lava(x, y) {
            return false; // This is handled by the caller.
        }
        let message = match terrain {
            Terrain::SecretDoor => FOUNDATION,
            _ if terrain.is_wall() => FOUNDATION,
            _ if self.level.is_tree(terrain) => "The tree's roots glow then fade.",
            Terrain::Stone | Terrain::SecretCorridor => return true,
            Terrain::IronBars => "The bars go much deeper than your pit.",
            Terrain::Sink => "A tangled mass of plumbing remains below the sink.",
            Terrain::Ladder => "The ladder is unaffected.",
            Terrain::Fountain => "The fountain's supporting structures remain intact.",
            Terrain::Throne => "The throne's supporting structures remain intact.",
            Terrain::Altar => "The altar's supporting structures remain intact.",
            Terrain::Stairs => "The stairs' supporting structures remain intact.",
            Terrain::DrawbridgeDown | Terrain::DrawbridgeWall => {
                "The drawbridge's supporting structures remain intact."
            }
            _ => return true,
        };
        self.print_message(message);
        false
    }

    /// The hero in a pit zaps digging at `at`, next to them.
    /// C: dig.c:zap_dig()
    pub(super) fn zap_digs_from_pit(&mut self, at: Coord) {
        let Coord { x, y } = at;
        let hero = self.hero.position;
        let with_hero = self
            .level
            .trap_at(hero)
            .expect("zap_dig() checked that a trap is under the hero");
        let direction = direction_from_delta(self.hero.dx, self.hero.dy)
            .expect("with dz 0, a zap's dx or dy is not 0");
        let is_pit_there = |g: &Self, trap: Option<usize>| {
            trap.filter(|&t| is_pit(i32::from(g.level.traps[t].kind)))
        };
        let mut adjacent = is_pit_there(self, self.level.trap_at(at));
        if adjacent.is_none() && self.can_dig_adjacent_pit(at) {
            // This can also result in a pool there.
            self.dig_hole(true, true, at);
            adjacent = is_pit_there(self, self.level.trap_at(at));
        }
        let mut flows = None;
        if let Some(adjacent) = adjacent {
            let with_hero = self.level.trap_at(hero).unwrap_or(with_hero);
            self.level.traps[with_hero].launch_info[0] |= 1 << direction;
            self.level.traps[adjacent].launch_info[0] |= 1 << ((direction + 4) % 8);
            flows = Some(at);
        }
        if self.is_pool(x, y) || self.level.is_lava(x, y) {
            flows = Some(Coord {
                x: x - self.hero.dx as i16,
                y: y - self.hero.dy as i16,
            });
        }
        self.temporary_glyph_at(crate::display::DISP_END, 0);
        if let Some(from) = flows
            && let Some(pit) = is_pit_there(self, self.level.trap_at(from))
        {
            let filling = self.hole_filling(from.x, from.y, true);
            if filling != Terrain::Room {
                self.liquid_fills_pits(pit, filling);
            }
        }
    }

    /// Liquid fills pit `pit` and, through it, those joined to it.
    /// C: dig.c:pit_flow()
    fn liquid_fills_pits(&mut self, pit: usize, filling: Terrain) {
        // The flow changes the trap, so use a copy of what it was.
        let t = &self.level.traps[pit];
        let (at, joined) = (t.position, t.launch_info[0]);
        let cell = self.level.cell_mut(at).expect("a pit lies on the map");
        cell.terrain = filling;
        cell.door_flags = 0;
        let message = self
            .hero
            .is_at(at.x, at.y)
            .then_some("Suddenly %s flows in from the adjacent pit!");
        self.liquid_flows(at, filling, Some(pit), message);
        for direction in 0..8 {
            if joined & (1 << direction) != 0 {
                let next = Coord {
                    x: at.x + i16::from(crate::command::XDIR[direction]),
                    y: at.y + i16::from(crate::command::YDIR[direction]),
                };
                if let Some(trap) = self
                    .level
                    .trap_at(next)
                    .filter(|&t| is_pit(i32::from(self.level.traps[t].kind)))
                {
                    self.liquid_fills_pits(trap, filling);
                }
            }
        }
    }

    /// C: dig.c:digactualhole(), for a monster at the hole
    fn monster_falls_into_dug_hole(&mut self, monster: MonsterId) {
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        if !t.grounded(self.topology.has_ceiling(self.hero.level))
            || (self.monsters.get(monster).worm_number != 0
                && self.monsters.count_worm_segments(&self.level, monster) > 5)
            || t.size >= MZ_HUGE
            || self.hero.stuck_to == Some(monster)
            || !self.teleport_frees_pet(monster)
        {
            return;
        }
        let here = self.hero.level;
        if self.topology.is_bottom_level(here) && !self.topology.is_named(here, "castle") {
            if self.can_see_monster(monster) {
                let who = self.monster_name_upper(monster);
                self.print_message(&format!("{who} avoids the trap."));
            }
            return;
        }
        if self.monsters.get(monster).is_shopkeeper {
            self.anger_shopkeeper(monster);
        }
        let below = if self.topology.is_named(here, "castle") {
            self.topology.named_levels["valley"]
        } else {
            self.hero.level_below()
        };
        self.migrate_to_level(monster, below, MIGR_RANDOM);
    }

    /// Takes floor trap `trap` away, and whoever is in it out.
    /// C: trap.c:delfloortrap()
    pub(super) fn remove_floor_trap(&mut self, trap: usize) -> bool {
        let t = &self.level.traps[trap];
        let (kind, at) = (i32::from(t.kind), t.position);
        if !matches!(
            kind,
            SQKY_BOARD
                | BEAR_TRAP
                | LANDMINE
                | FIRE_TRAP
                | PIT
                | SPIKED_PIT
                | HOLE
                | TRAPDOOR
                | TELEP_TRAP
                | LEVEL_TELEP
                | WEB
                | MAGIC_TRAP
                | ANTI_MAGIC
        ) {
            return false;
        }
        if self.hero.is_at(at.x, at.y) {
            if self.hero.trap_type != HOLD_BURIED_BALL {
                self.free_hero_from_trap(true);
            }
        } else if let Some(monster) = self.level.monster_at_position(at.x, at.y) {
            self.monsters.get_mut(monster).trapped = false;
        }
        self.delete_trap(trap);
        true
    }

    /// Buries what lies at (`x`, `y`).
    /// C: dig.c:bury_objs()
    pub(crate) fn bury_objects(&mut self, x: i16, y: i16) {
        let owner = self
            .shopkeeper_of(self.level.shop_room_at(x, y))
            .filter(|_| self.is_costly_spot(x, y));
        let mut loss = 0;
        let head = self.level.objects_at[cell_index(x, y)];
        for object in self.objects.next_here_chain(head) {
            if !self.objects.contains(object) {
                continue; // The chain, which went when the ball was buried.
            }
            if let Some(shopkeeper) = owner
                && !self.context.action.monster_moving
            {
                let peaceful = !self.monsters.is_angry(shopkeeper);
                loss += self.steal_from_shop(object, x, y, peaceful, true);
                let o = self.objects.get_mut(object);
                if o.class != COIN_CLASS {
                    o.no_charge = true;
                }
            }
            self.bury_an_object(object);
        }
        // Don't expect any engravings here, but just in case.
        self.level.delete_engraving_at(x, y);
        self.update_location(x, y);
        self.maybe_unhide_at(x, y);
        if let Some(shopkeeper) = owner.filter(|_| loss != 0) {
            let (name, zorkmids) = self.in_call_order(
                |g| g.shopkeeper_name(shopkeeper),
                |g| g.hero.currency(&mut g.rng, loss),
            );
            self.you(&format!(
                "owe {name} {loss} {zorkmids} for burying merchandise."
            ));
        }
    }

    /// Monster `monster` digs through where it is: whether it died.
    /// C: dig.c:mdig_tunnel()
    pub(crate) fn monster_digs_tunnel(&mut self, monster: MonsterId) -> bool {
        let pile = self.rng.roll(12);
        let m = self.monsters.get(monster);
        let at = m.position;
        let Coord { x, y } = at;
        if self.level.terrain_at(x, y) == Terrain::SecretDoor {
            self.secret_door_to_door(at);
        }
        let shop = !self.level.in_rooms(x, y, Some(RoomKind::Shop)).is_empty();
        let dug = |g: &mut Game, terrain: Terrain, flags: u8| {
            let cell = g
                .level
                .cell_mut(at)
                .expect("the monster has just moved to where it digs, on the map");
            cell.terrain = terrain;
            cell.door_flags = flags;
        };
        // Eats away door if present and closed or locked.
        if self.level.closed_door(x, y) {
            if shop {
                self.add_damage(x, y, 0);
            }
            // A closed door location is more visible than an open one.
            let saw = self.can_see_monster(monster);
            let trapped = self
                .level
                .cell(at)
                .expect("the monster has just moved to where it digs, on the map")
                .door_flags
                & D_TRAPPED
                != 0;
            dug(
                self,
                Terrain::Door,
                if trapped { D_NODOOR } else { D_BROKEN },
            );
            self.recalculate_block_point(x, y);
            self.update_location(x, y);
            if trapped {
                let sees = self.can_see_monster(monster);
                if self.door_explodes_on(monster, saw || sees) {
                    self.update_location(x, y);
                    return true;
                }
            } else if self.flags.verbose
                && !self.hero.unaware(&self.context)
                && self.rng.below(3) == 0
            {
                self.feel_draft(true);
            }
            return false;
        }
        let terrain = self.level.terrain_at(x, y);
        if terrain == Terrain::SecretCorridor {
            dug(self, Terrain::Corridor, 0);
            self.display.unblock_point(x, y);
            self.update_location(x, y);
            self.feel_draft(false);
            return false;
        } else if !terrain.is_obstructed() && !self.level.is_tree(terrain) {
            return false; // No dig.
        }
        // Only rock, trees, and walls fall through to this point.
        if self
            .level
            .cell(at)
            .expect("the monster has just moved to where it digs, on the map")
            .door_flags
            & W_NONDIGGABLE
            != 0
        {
            let what = if terrain.is_wall() {
                "wall"
            } else if self.level.is_tree(terrain) {
                "tree"
            } else {
                "stone"
            };
            self.impossible(&format!("mdig_tunnel:  {what} at ({x},{y}) is undiggable"));
            return false;
        }
        if terrain.is_wall() {
            if self.flags.verbose && self.rng.below(5) == 0 {
                self.you_hear("crashing rock.");
            }
            if shop {
                self.add_damage(x, y, 0);
            }
            if self.level.is_maze {
                dug(self, Terrain::Room, 0);
            } else if self.level.is_cavernous && !self.level.in_town(at) {
                dug(self, Terrain::Corridor, 0);
            } else {
                dug(self, Terrain::Door, D_NODOOR);
            }
        } else if self.level.is_tree(terrain) {
            dug(self, Terrain::Room, 0);
            if pile < 5 {
                self.make_tree_fruit(x, y);
            }
        } else {
            dug(self, Terrain::Corridor, 0);
            if pile < 5 {
                let what = if pile == 1 { BOULDER } else { ROCK };
                self.make_object_at(what, x, y, true, false);
            }
        }
        self.update_location(x, y);
        if !self.level.object_kind_at(&self.objects, BOULDER, x, y) {
            self.display.unblock_point(x, y);
        }
        false
    }

    /// The hero feels air moving where something was opened.
    /// C: dig.c:draft_message()
    pub(super) fn feel_draft(&mut self, unexpected: bool) {
        if !self.hero.hallucination() {
            self.you_feel(if unexpected {
                "an unexpected draft."
            } else {
                "a draft."
            });
        } else if unexpected {
            let unfit = [A_STR, A_DEX, A_CON, A_CHA, A_INT, A_WIS]
                .into_iter()
                .any(|a| self.current_attribute(a) < 6);
            let class = if unfit { "4-F" } else { "1-A" };
            self.you_feel(&format!("like you are {class}."));
        } else {
            const REACTIONS: [&str; 4] = ["enlisting", "marching", "protesting", "fleeing"];
            const STRIDENT: i32 = 4;
            // Lawful: 0..1, Neutral: 1..2, Chaotic: 2..3
            let alignment = i32::from(self.hero.alignment.kind).signum();
            let mut which = self.rng.range(2, 1 - alignment);
            if self.hero.alignment.record < STRIDENT {
                which += self.rng.range(3, alignment - 1);
            }
            self.you_feel(&format!("like {}.", REACTIONS[which as usize]));
        }
    }

    /// The hero digs with magic, in the direction chosen.
    /// C: dig.c:zap_dig()
    pub(super) fn zap_dig(&mut self) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let hero_level = self.hero.level;
        if self.hero.swallowed {
            let engulfer = self
                .hero
                .stuck_to
                .expect("a swallowed hero is held by the engulfer");
            let t = self.monsters.monster_type_of(&self.catalog, engulfer);
            if !t.is_whirly() {
                if t.digests() {
                    let whose =
                        crate::object::names::grammar::possessive(&self.monster_name(engulfer));
                    let stomach = self.monsters.monster_body_part(
                        &self.catalog,
                        engulfer,
                        crate::monster::body_parts::STOMACH,
                    );
                    self.you(&format!("pierce {whose} {stomach} wall!"));
                }
                let unique = t.generation_flags.intersects(G_UNIQ);
                let m = self.monsters.get_mut(engulfer);
                m.hit_points = if unique {
                    (m.hit_points + 1) / 2
                } else {
                    1 // Almost dead.
                };
                self.expel_hero(engulfer, !t.digests());
            }
            return;
        }
        if self.hero.dz != 0 {
            let planes = self.topology.is_named(hero_level, "air")
                || self.topology.is_named(hero_level, "water");
            if planes || self.underwater() {
                return;
            }
            let stairs = self.level.stairway_at(hero_x, hero_y);
            if self.hero.dz > 0 && stairs.is_none() {
                self.watchman_sees_digging(None, hero_x, hero_y, true);
                self.dig_hole(false, true, self.hero.position);
                return;
            }
            let ceiling = self.ceiling(Coord {
                x: hero_x,
                y: hero_y,
            });
            if let Some(s) = stairs {
                let what = if self.level.stairs[s].is_ladder {
                    "ladder"
                } else {
                    "stairs"
                };
                self.print_message_the(&format!(
                    "beam bounces off the {what} and hits the {ceiling}."
                ));
            }
            self.you(&format!("loosen a rock from the {ceiling}."));
            let head = self.hero.body_part(&self.catalog, HEAD);
            self.print_message(&format!("It falls on your {head}!"));
            self.rock_falls();
            return;
        }
        let from_pit = self.hero.trap_turns != 0
            && self.hero.trap_type == crate::dungeon::trap::HOLD_PIT
            && self.level.trap_at(self.hero.position).is_some();
        let maze_dig = self.level.is_maze && !self.topology.is_named(hero_level, "earth");
        let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
        let (mut x, mut y) = (hero_x + dx, hero_y + dy);
        let mut shop_damage = None;
        let mut dig_depth = self.rng.range(18, 8);
        let glyph = self.topology.map_symbol_glyph(&self.hero, S_digbeam);
        self.temporary_glyph_at(DISP_BEAM, glyph as i16);
        loop {
            dig_depth -= 1;
            if dig_depth < 0 || !crate::dungeon::level::is_on_map(x, y) {
                break;
            }
            let at = Coord { x, y };
            let terrain = self.level.terrain_at(x, y);
            self.temporary_glyph_at(x, y);
            self.window.delay_output();
            if from_pit {
                // We are already in a pit if this is true.
                if self.level.zap_would_join_pits(&self.hero, at) {
                    self.zap_digs_from_pit(at); // Limited to the adjacent location only.
                    return;
                }
                x += dx;
                y += dy;
                continue;
            }
            let in_shop = self.level.shop_room_at(x, y) != 0;
            let dug = |g: &mut Game, terrain: Terrain| {
                let cell = g
                    .level
                    .cell_mut(at)
                    .expect("zap_dig() stops at the edge of the map");
                cell.terrain = terrain;
                cell.door_flags = D_NODOOR;
            };
            if self.level.closed_door(x, y) || terrain == Terrain::SecretDoor {
                if in_shop {
                    self.add_damage(x, y, crate::action::digging::SHOP_DOOR_COST);
                    shop_damage = Some("destroy");
                }
                if terrain != Terrain::SecretDoor && self.display.vision.can_see_location(x, y) {
                    self.print_message_the("door is razed!");
                }
                self.level
                    .cell_mut(at)
                    .expect("zap_dig() stops at the edge of the map")
                    .terrain = Terrain::Door;
                self.watchman_sees_digging(None, x, y, true);
                dug(self, Terrain::Door);
                self.recalculate_block_point(x, y);
                dig_depth -= 2;
                if maze_dig {
                    break;
                }
            } else if maze_dig {
                let (new, safe) = if terrain.is_wall() {
                    (Terrain::Room, "wall glows then fades.")
                } else if terrain == Terrain::Tree {
                    (Terrain::Room, "tree shudders but is unharmed.")
                } else if matches!(terrain, Terrain::Stone | Terrain::SecretCorridor) {
                    (Terrain::Corridor, "rock glows then fades.")
                } else {
                    x += dx;
                    y += dy;
                    continue;
                };
                let flags = self
                    .level
                    .cell(at)
                    .expect("zap_dig() stops at the edge of the map")
                    .door_flags;
                if flags & W_NONDIGGABLE == 0 {
                    if terrain.is_wall() && in_shop {
                        self.add_damage(x, y, crate::action::digging::SHOP_WALL_COST);
                        shop_damage = shop_damage.or(Some("dig into"));
                    }
                    dug(self, new);
                    self.display.unblock_point(x, y);
                } else if !self.hero.blind() {
                    self.print_message_the(safe);
                }
                break;
            } else if terrain.is_obstructed() {
                if !self.level.may_dig(x, y) {
                    break;
                }
                if terrain.is_wall() {
                    if in_shop {
                        self.add_damage(x, y, crate::action::digging::SHOP_WALL_COST);
                        shop_damage = shop_damage.or(Some("dig into"));
                    }
                    self.watchman_sees_digging(None, x, y, true);
                    if self.level.is_cavernous && !self.level.in_town(at) {
                        dug(self, Terrain::Corridor);
                    } else {
                        dug(self, Terrain::Door);
                    }
                    dig_depth -= 2;
                } else if terrain == Terrain::Tree {
                    dug(self, Terrain::Room);
                    dig_depth -= 2;
                } else {
                    dug(self, Terrain::Corridor);
                    dig_depth -= 1;
                }
                self.display.unblock_point(x, y);
            }
            x += dx;
            y += dy;
        }
        self.temporary_glyph_at(DISP_END, 0);
        if let Some(how) = shop_damage {
            self.pay_for_damage(how, false);
        }
    }
}

impl Context {
    /// The hero is done digging for now.
    /// C: dig.c:dig(), at cleanup
    fn stop_digging(&mut self, clock: &Clock) {
        self.action.digging.last_dig_time = clock.moves;
        self.action.digging.quiet = false;
        self.finish_digging();
    }
}

impl Hero {
    /// Whether the hero goes from the pit `from`, where they are, into pit
    /// `into` without a wall between them.
    /// C: trap.c:conjoined_pits(), with `u_entering_trap2`
    pub(crate) fn enters_joined_pit(
        &self,
        level: &Level,
        into: usize,
        from: Option<usize>,
    ) -> bool {
        self.is_in_pit() && level.pits_are_joined(Some(into), from)
    }

    /// Whether the hero goes from the pit `from`, where they are, into another
    /// next to it.
    /// C: trap.c:adj_nonconjoined_pit()
    pub(crate) fn enters_adjacent_pit(
        &self,
        level: &Level,
        into: usize,
        from: Option<usize>,
    ) -> bool {
        let pit = |t: usize| is_pit(i32::from(level.traps[t].kind));
        self.is_in_pit()
            && from.is_some_and(pit)
            && pit(into)
            && direction_from_delta(self.dx, self.dy).is_some()
    }

    /// Whether the hero is at the edge of trap `trap`, a pit they know of.
    /// C: trap.c:uteetering_at_seen_pit()
    pub(crate) fn teeters_at_pit(&self, level: &Level, trap: usize) -> bool {
        let t = &level.traps[trap];
        is_pit(i32::from(t.kind))
            && t.seen
            && self.is_at(t.position.x, t.position.y)
            && !self.is_in_pit()
    }

    /// Whether the hero is at the edge of trap `trap`, a hole they know of.
    /// C: trap.c:uescaped_shaft()
    pub(crate) fn escaped_shaft(&self, level: &Level, trap: usize) -> bool {
        let t = &level.traps[trap];
        is_hole(i32::from(t.kind)) && t.seen && self.is_at(t.position.x, t.position.y)
    }

    /// Whether any place near the hero was lit.
    /// C: dig.c:rm_waslit()
    fn was_lit_around(&self, level: &Level) -> bool {
        let hero = self.position;
        if level.terrain_at(hero.x, hero.y) == Terrain::Room && level.was_lit_at(hero) {
            return true;
        }
        (hero.x - 2..=hero.x + 2).any(|x| {
            (hero.y - 1..=hero.y + 1)
                .any(|y| crate::dungeon::level::is_on_map(x, y) && level.was_lit_at(Coord { x, y }))
        })
    }
}

impl Level {
    /// Whether the zap digs another pit at `at` next to the one the hero is in.
    /// C: dig.c:zap_dig()
    pub(super) fn zap_would_join_pits(&self, hero: &Hero, at: Coord) -> bool {
        !self.pits_are_joined(self.trap_at(at), self.trap_at(hero.position))
    }
}

impl Hero {
    /// Whether the hero is in a pit.
    fn is_in_pit(&self) -> bool {
        self.trap_turns != 0 && self.trap_type == HOLD_PIT
    }
}

impl Level {
    /// Whether two pits have no wall between them. `trap_into` is where one
    /// goes from `trap_from`.
    /// C: trap.c:conjoined_pits(), without `u_entering_trap2`
    fn pits_are_joined(&self, trap_into: Option<usize>, trap_from: Option<usize>) -> bool {
        let (Some(into), Some(from)) = (trap_into, trap_from) else {
            return false;
        };
        let (into, from) = (&self.traps[into], &self.traps[from]);
        if !is_pit(i32::from(into.kind)) || !is_pit(i32::from(from.kind)) {
            return false;
        }
        let dx = (into.position.x - from.position.x).signum();
        let dy = (into.position.y - from.position.y).signum();
        // C `conjoined` is the first byte of the launch union.
        direction_from_delta(i32::from(dx), i32::from(dy)).is_some_and(|d| {
            from.launch_info[0] & (1 << d) != 0 && into.launch_info[0] & (1 << ((d + 4) % 8)) != 0
        })
    }
}

impl Context {
    /// Whether the hero is busy digging.
    /// C: dig.c:is_digging()
    pub(crate) fn is_digging(&self) -> bool {
        self.loop_state
            .occupation
            .as_ref()
            .is_some_and(|o| o.action == OccupationAction::Dig)
    }

    /// Forgets where the hero was digging.
    fn reset_digging(&mut self) {
        let dig = &mut self.action.digging;
        dig.effort = 0;
        dig.level.dungeon = 0;
        dig.level.level = 0;
        dig.position = Coord { x: 0, y: 0 };
        dig.last_dig_time = 0;
        dig.down = false;
        dig.chew = false;
        dig.warned = false;
        dig.quiet = false;
    }

    /// Digging here won't be resumed.
    fn finish_digging(&mut self) {
        let dig = &mut self.action.digging;
        dig.level.dungeon = 0;
        dig.level.level = -1;
    }

    /// Forgets what the hero was digging at.
    fn forget_digging(&mut self) {
        self.action.digging = crate::option_defaults::context().digging;
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from apply.c and do.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Jumping.
//! C: apply.c
//! C: do.c

use super::display_positions;
use crate::command::CommandResult;
use crate::dungeon::level::D_ISOPEN;
use crate::dungeon::level::Terrain;
use crate::game::Game;
use crate::hero::hurtling::walk_path;
use crate::monster::body_parts::LEG;
use crate::monster::traits::Creature;
use crate::object::names::grammar::plural;
use nethack_data::support::coord::Coord;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// C: apply.c:get_valid_jump_position()
fn is_valid_jump_position(game: &Game, x: i16, y: i16) -> bool {
    crate::dungeon::level::is_on_map(x, y)
        && (game.level.terrain_at(x, y) >= Terrain::Door || game.hero.has_property(PASSES_WALLS))
        && game
            .jump_obstacle(Coord { x, y }, game.context.loop_state.jumping_is_magic)
            .is_none()
}

/// C: apply.c:display_jump_positions()
fn display_jump_positions(game: &mut Game, on_off: bool) {
    display_positions(game, on_off, 4, is_valid_jump_position, false);
}

impl Game {
    /// Jumps: by magic of skill level `magic`, unless it is 0.
    /// C: apply.c:jump()
    /// C: apply.c:dojump()
    pub(crate) fn jump(&mut self, magic: i32) -> CommandResult {
        let jumping = self.hero.has_property(JUMPING);
        let physical = magic == 0;
        if physical
            && !jumping
            && self
                .hero_extras
                .spellbook
                .iter()
                .any(|s| s.id == SPE_JUMPING && s.retention > 0)
        {
            return self.spell_effects(SPE_JUMPING, false);
        }
        let hero_level = self.hero.level;
        let t = self.creature_type(Creature::Hero);
        if physical && (t.has_no_limbs() || t.slithy()) {
            self.you_cant("jump; you have no legs!");
            return CommandResult::OK;
        } else if physical && !jumping {
            self.you_cant("jump very far.");
            return CommandResult::OK;
        } else if self.hero.swallowed {
            if !physical {
                self.you("bounce around a little.");
                return CommandResult::TIME;
            }
            self.print_message("You've got to be kidding!");
            return CommandResult::OK;
        } else if self.hero.underwater {
            if !physical {
                self.you("swish around a little.");
                return CommandResult::TIME;
            }
            self.print_message("This calls for swimming, not jumping!");
            return CommandResult::OK;
        } else if physical && self.steed_is_stuck(false) {
            return CommandResult::OK; // The steed cannot jump.
        } else if let Some(holder) = self.hero.stuck_to {
            let m = self.monsters.get(holder);
            let lets_go = m.tameness != 0 && !self.hero.conflict() && !m.confused;
            if lets_go {
                self.hero.set_stuck_to(&mut self.display, None);
                let name = self.monster_name(holder);
                self.you(&format!("pull free from {name}."));
                return CommandResult::TIME;
            }
            let name = self.monster_name(holder);
            if !physical {
                self.you(&format!("writhe a little in the grasp of {name}!"));
                return CommandResult::TIME;
            }
            self.you(&format!("cannot escape from {name}!"));
            return CommandResult::OK;
        } else if self.hero.levitation()
            || self.topology.is_named(hero_level, "air")
            || self.topology.is_named(hero_level, "water")
        {
            if !physical {
                self.you("flail around a little.");
                return CommandResult::TIME;
            }
            self.you("don't have enough traction to jump.");
            return CommandResult::OK;
        } else if physical && self.near_capacity() > 0 {
            self.you("are carrying too much to jump!");
            return CommandResult::OK;
        } else if physical && (self.hero.nutrition <= 100 || self.current_attribute(A_STR) < 6) {
            self.you("lack the strength to jump!");
            return CommandResult::OK;
        } else if physical && self.hero.has_property(WOUNDED_LEGS) {
            self.legs_in_no_shape("jumping", true);
            return CommandResult::OK;
        } else if let Some(steed) = self.hero.steed.filter(|_| self.hero.trap_turns != 0) {
            let name = self.monster_name_upper(steed);
            self.print_message(&format!("{name} is stuck in a trap."));
            return CommandResult::OK;
        }
        self.print_message("Where do you want to jump?");
        let mut spot = self.hero.position;
        self.context.loop_state.jumping_is_magic = magic;
        self.set_position_highlight(Some(display_jump_positions), Some(is_valid_jump_position));
        if self.get_position(&mut spot, true, Some("the desired position")) < 0 {
            return CommandResult::CANCEL;
        }
        if let Some(msg) = self.jump_obstacle(spot, magic) {
            self.print_message(msg);
            return CommandResult::FAIL;
        }
        if let Some(steed) = self.hero.steed.filter(|_| self.hero.is_at(spot.x, spot.y)) {
            let name = self.monster_name_your_upper(steed);
            self.print_message(&format!("{name} isn't capable of jumping in place."));
            return CommandResult::FAIL;
        }
        let was_trapped = self.hero.trap_turns != 0;
        if was_trapped {
            if !self.jump_out_of_trap() {
                return CommandResult::TIME;
            }
            if self.hero.trap_type == crate::dungeon::trap::HOLD_LAVA {
                spot = self.hero.position;
            }
            self.free_hero_from_trap(true);
        }
        if self.hero.is_at(spot.x, spot.y) {
            // Escaping from a trap takes precedence over jumping in place.
            if was_trapped {
                let hunger = self.rng.roll(10);
                self.more_hungry(hunger);
                return CommandResult::TIME;
            }
            // Jumping in place on a trap will trigger it.
            if let Some(trap) = self.level.trap_at(spot) {
                let how = if self.flying() { "fly" } else { "come" };
                self.you(&format!("jump up and {how} back down."));
                self.trigger_trap(
                    trap,
                    crate::monster::trap_effects::FORCETRAP
                        | crate::monster::trap_effects::TOOKPLUNGE,
                );
                return CommandResult::TIME;
            }
            self.you(if self.hero.hallucination() {
                "hop up and down a bit."
            } else {
                "decide not to jump after all."
            });
            return CommandResult::OK;
        }
        let source = self.hero.position;
        let mut range = i32::from((spot.x - source.x).abs().max((spot.y - source.y).abs()));
        if let Some(previous) = walk_path(source, spot, |x, y| {
            self.hurtle_step(&mut range, x, y, true)
        }) {
            spot = previous;
        }
        self.teleport_hero_to(spot, crate::hero::teleport::MOVE_QUIETLY);
        self.set_multi_turn(-1);
        self.context.loop_state.multi_reason = Some("jumping around".to_owned());
        self.context.loop_state.can_move_message = Some(String::new());
        let n = self.rng.roll(25);
        self.more_hungry(n);
        CommandResult::TIME
    }

    /// The hero jumps out of the trap they are in; false if it holds.
    /// C: apply.c:jump()
    fn jump_out_of_trap(&mut self) -> bool {
        use crate::dungeon::trap::{
            HOLD_BEAR_TRAP, HOLD_BURIED_BALL, HOLD_IN_FLOOR, HOLD_LAVA, HOLD_PIT, HOLD_WEB,
        };
        const LEFT_SIDE: WornSlots = W_RINGL;
        const RIGHT_SIDE: WornSlots = W_RINGR;
        let trap_type = self.hero.trap_type;
        match trap_type {
            HOLD_BEAR_TRAP => {
                let side = if self.rng.below(3) != 0 {
                    LEFT_SIDE
                } else {
                    RIGHT_SIDE
                };
                self.you("rip yourself free of the bear trap!  Ouch!");
                let damage = self.rng.roll(10);
                let damage = self.hero.maybe_half_physical_damage(damage);
                self.lose_hit_points(
                    damage,
                    crate::end_of_game::Killer::By("jumping out of a bear trap"),
                );
                let turns = self.rng.range(1000, 500);
                self.set_wounded_legs(side, turns);
            }
            HOLD_PIT => self.you("leap from the pit!"),
            HOLD_WEB => {
                self.you("tear the web apart as you pull yourself free!");
                if let Some(trap) = self.level.trap_at(self.hero.position) {
                    self.delete_trap(trap);
                }
            }
            HOLD_LAVA => {
                let lava = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "lava");
                self.you(&format!("pull yourself above the {lava}!"));
            }
            HOLD_BURIED_BALL | HOLD_IN_FLOOR => {
                let legs = plural(self.hero.body_part(&self.catalog, LEG));
                let how = if trap_type == HOLD_IN_FLOOR {
                    "stuck in the floor"
                } else {
                    "attached to the buried ball"
                };
                self.you(&format!("strain your {legs}, but you're still {how}."));
                for side in [LEFT_SIDE, RIGHT_SIDE] {
                    let turns = self.rng.range(10, 11);
                    self.set_wounded_legs(side, turns);
                }
                return false;
            }
            _ => {}
        }
        true
    }

    /// The hero's legs, or with `by_steed` those of a steed they ride, are
    /// wounded.
    /// C: do.c:legs_in_no_shape()
    pub(crate) fn legs_in_no_shape(&mut self, what: &str, by_steed: bool) {
        if let Some(steed) = self.hero.steed.filter(|_| by_steed) {
            let name = self.monster_name_upper(steed);
            self.print_message(&format!("{name} is in no shape for {what}."));
            return;
        }
        let wounded_legs = self.hero.properties[WOUNDED_LEGS].extrinsic & (W_RINGL | W_RINGR);
        let leg = self.hero.body_part(&self.catalog, LEG);
        let msg = match wounded_legs {
            W_RINGL => format!("left {leg} is"),
            W_RINGR => format!("right {leg} is"),
            none if none.is_empty() => format!("{leg} is"), // The player made them so.
            _ => format!("{} are", plural(leg)),
        };
        self.your(&format!("{msg} in no shape for {what}."));
    }

    /// What keeps the hero from jumping to `at`.
    /// C: apply.c:is_valid_jump_pos()
    /// C: apply.c:check_jump()
    fn jump_obstacle(&self, at: Coord, magic: i32) -> Option<&'static str> {
        let Coord { x, y } = at;
        // C `enum jump_trajectory`.
        const ANY: i32 = 0;
        const HORZ: i32 = 1;
        const VERT: i32 = 2;
        const DIAG: i32 = 3;
        let jumping = self.hero.properties[JUMPING];
        let distance = self.hero.distance_to(x, y);
        if magic == 0
            && jumping.intrinsic & !INTRINSIC == 0
            && jumping.extrinsic.is_empty()
            && distance != 5
        {
            return Some("Illegal move!");
        }
        if distance > if magic != 0 { 6 + magic * 3 } else { 9 } {
            return Some("Too far!");
        }
        if !crate::dungeon::level::is_on_map(x, y) {
            return Some("You cannot jump there!");
        }
        if !self.display.vision.can_see_location(x, y) {
            return Some("You cannot see where to land!");
        }
        let at = self.hero.position;
        let (dx, dy) = (x - at.x, y - at.y);
        let kind = |dx: i16, dy: i16| {
            if magic != 0 || self.hero.has_property(PASSES_WALLS) || (dx == 0 && dy == 0) {
                ANY
            } else if dy == 0 {
                HORZ
            } else if dx == 0 {
                VERT
            } else {
                DIAG
            }
        };
        let line_kind = kind(dx, dy);
        let (mut abs_x, mut abs_y) = (dx.abs(), dy.abs());
        if abs_x >= 2 * abs_y {
            abs_y = 0;
        } else if abs_y >= 2 * abs_x {
            abs_x = 0;
        }
        let trajectory = kind(abs_x, abs_y);
        // Whether an open door at `c` is in the way.
        let door_blocks = |c: Coord| {
            let cell = self
                .level
                .cell(c)
                .expect("the landing spot is on the map, and so is the path to it");
            cell.terrain == Terrain::Door
                && cell.door_flags & D_ISOPEN != 0
                && (trajectory == DIAG || (trajectory & HORZ != 0) == cell.horizontal)
        };
        if line_kind == DIAG && door_blocks(at) {
            return Some("You can't jump diagonally out of a doorway.");
        }
        let passes = |x: i16, y: i16| {
            if self.hero.has_property(PASSES_WALLS) {
                return true;
            }
            let terrain = self.level.terrain_at(x, y);
            terrain > Terrain::DrawbridgeWall
                && !(terrain == Terrain::Door
                    && (self.level.closed_door(x, y)
                        || (trajectory != ANY && door_blocks(Coord { x, y }))))
                && !(self.level.object_kind_at(&self.objects, BOULDER, x, y)
                    && !self.catalog.monster_types[self.hero.current_species.index()]
                        .throws_rocks())
        };
        walk_path(at, Coord { x, y }, passes).map(|_| "There is an obstacle preventing that jump.")
    }
}

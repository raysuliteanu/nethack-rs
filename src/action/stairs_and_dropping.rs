// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from do.c, stairs.c, fountain.c, dungeon.c,
// insight.c, mon.c, hack.c, botl.c, questpgr.c, invent.c, dothrow.c, dokick.c,
// mkobj.c, pickup.c and worn.c. The Git history records each change and its
// date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) 2024 by Pasi Kallinen
// Copyright Scott R. Turner, srt@ucla, 10/27/86
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Michael Allison, 2006.
// Copyright 1991, M. Stephenson
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Izchak Miller, Mike Stephenson, Steve Linhart, 1989.
// NetHack may be freely redistributed.  See license for details.

//! `do.c`: going up and down stairs and changing level. The module is
//! named after the C file, whose name is a Rust keyword. Dropping
//! objects, and their fall to other levels (`dokick.c`), are here too.
//!
//! C: do.c

use crate::command::{ECMD_FAIL, ECMD_OK, ECMD_TIME};
use crate::dungeon::LevelAddress;
use crate::dungeon::level::{Coord, Terrain};
use crate::flags::{MENU_COMBINATION, MENU_FULL, MENU_PARTIAL, MENU_TRADITIONAL};
use crate::game::{Game, MonsterId, ObjectId};
use crate::interface::menu_styles::{ClassChoice, Task};
use crate::interface::window_helpers::PICK_ANY;
use crate::object::inventory::{Chosen, ObjectSuitability};
use crate::object::pickup::{ALL_TYPES_SELECTED, CategoryFlags, ObjectListFlags};
use crate::shop::dealings::SellMode;
use crate::tables::ids::*;
use crate::timer::{TIMER_OBJECT, TimerArg, ZOMBIFY_MON};

/// Whose fault it is that something breaks.
/// C: BRK_BY_HERO, BRK_FROM_INV
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Breaker {
    Other,
    Hero,
    /// The hero, whose it was: they held or threw it.
    HeroHolding,
}

/// Heavier things make a splash in water.
/// C: WT_SPLASH_THRESHOLD
pub(crate) const SPLASH_WEIGHT: i32 = 9;

/// How a scheduled level change arrives.
/// C: UTOTYPE_*
pub(crate) const UTOTYPE_NONE: i32 = 0x00;
pub(crate) const UTOTYPE_ATSTAIRS: i32 = 0x01;
pub(crate) const UTOTYPE_FALLING: i32 = 0x02;
pub(crate) const UTOTYPE_PORTAL: i32 = 0x04;
const UTOTYPE_RMPORTAL: i32 = 0x10;
const UTOTYPE_DEFERRED: i32 = 0x20;

/// C: ACH_MINE, ACH_SOKO, ACH_BGRM
const ACH_HELL: i8 = 2;
const ACH_ENDG: i8 = 7;
const ACH_ASTR: i8 = 8;
const ACH_MINE: i8 = 15;
const ACH_SOKO: i8 = 21;
const ACH_BGRM: i8 = 22;

impl Game {
    /// The stairway at (`x`, `y`), by index in `level.stairs`.
    /// C: stairs.c:stairway_at()
    /// C: stairs.c:On_stairs()
    /// C: stairs.c:On_ladder()
    pub(crate) fn stairway_at(&self, x: i16, y: i16) -> Option<usize> {
        self.level
            .stairs
            .iter()
            .position(|s| s.position == crate::dungeon::level::Coord { x, y })
    }

    /// The stairway (or ladder, with `is_ladder`) leading to `from_level`.
    /// C: stairs.c:stairway_find_from()
    fn stairway_find_from(&self, from_level: LevelAddress, is_ladder: bool) -> Option<usize> {
        self.level
            .stairs
            .iter()
            .position(|s| s.destination == from_level && s.is_ladder == is_ladder)
    }

    /// Puts the hero on the down stairs, or the special equivalent.
    /// C: stairs.c:u_on_dnstairs()
    fn hero_on_down_stairs(&mut self) {
        let stairs = self.level.stairs.iter().find(|s| !s.up).map(|s| s.position);
        match stairs {
            Some(at) => self.hero_on_new_position(at.x, at.y),
            None => self.hero_on_special_stairs(true),
        }
    }

    /// Whether the hero is held or engulfed and so can't take the stairs.
    /// C: do.c:u_stuck_cannot_go()
    fn hero_stuck_cannot_go(&mut self, where_to: &str) -> bool {
        let Some(holder) = self.hero.stuck_to else {
            return false;
        };
        let you = &self.monster_types[self.hero.current_species as usize];
        if !self.hero.swallowed && you.sticks() {
            self.set_hero_stuck_to(None);
            let name = self.monster_name(holder);
            self.you(&format!("release {name}."));
            return false;
        }
        let how = if !self.hero.swallowed {
            "being held"
        } else if self.monster_type_of(holder).digests() {
            "swallowed"
        } else {
            "engulfed"
        };
        self.you(&format!("are {how}, and cannot go {where_to}."));
        true
    }

    /// The `>` command.
    /// C: do.c:dodown()
    /// C: fountain.c:floating_above()
    pub(crate) fn down_command(&mut self) -> i32 {
        self.set_move_command(crate::command::DIR_DOWN, 0);
        if self.hero_is_rooted() {
            return ECMD_TIME;
        }
        if self.steed_is_stuck(true) {
            return ECMD_OK;
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let (mut stairs_down, mut ladder_down) = (false, false);
        if let Some(s) = self.stairway_at(hero_x, hero_y)
            && !self.level.stairs[s].up
        {
            stairs_down = !self.level.stairs[s].is_ladder;
            ladder_down = !stairs_down;
        }
        let level = self.hero.properties[crate::tables::ids::LEVITATION];
        if level.intrinsic != 0 || level.extrinsic != 0 {
            if level.intrinsic & I_SPECIAL != 0 || level.extrinsic & W_ARTI != 0 {
                // End controlled levitation.
                if level.extrinsic & W_ARTI != 0 {
                    self.tire_floating_artifacts();
                }
                if self.float_down(I_SPECIAL | crate::hero::attributes::TIMEOUT, W_ARTI) {
                    return ECMD_TIME;
                }
                let level = self.hero.properties[LEVITATION];
                if level.intrinsic == 0 && level.extrinsic == 0 {
                    self.your("latent levitation ceases.");
                    return ECMD_TIME;
                }
            }
            if level.blocked == 0 && self.blind() {
                // Does not give away stairs the hero does not know of.
                let glyph =
                    self.level.memory[crate::dungeon::level::cell_index(hero_x, hero_y)].glyph;
                let shown = crate::display::glyph_map_symbol(glyph);
                stairs_down &= shown == S_dnstair;
                ladder_down &= shown == S_dnladder;
            }
            let hero_level = self.hero.level;
            let surface = self.surface(hero_x, hero_y);
            if self.topology.is_named(hero_level, "air") {
                self.you(&format!("are floating in the {surface}."));
            } else if self.topology.is_named(hero_level, "water") {
                self.you(if self.is_pool(hero_x, hero_y) {
                    "are floating in the water."
                } else {
                    "are floating in a bubble of air."
                });
            } else {
                let what = if stairs_down {
                    "stairs"
                } else if ladder_down {
                    "ladder"
                } else {
                    surface
                };
                self.report_floating_above(what);
            }
            return ECMD_OK;
        }
        let you = &self.monster_types[self.hero.current_species as usize];
        if self.hero_polymorphed() && you.ceiling_hider() && self.hero.undetected {
            self.hero.undetected = false;
            if self.flying() {
                self.you("fly out of hiding."); // Lurker above.
            } else {
                let surface = self.surface(hero_x, hero_y); // Piercer.
                self.you(&format!("drop to the {surface}."));
                if self.is_pool(hero_x, hero_y) || self.is_lava(hero_x, hero_y) {
                    self.pool_effects(false);
                } else {
                    self.pickup(1);
                    if let Some(trap) = self.trap_at(crate::dungeon::level::Coord {
                        x: hero_x,
                        y: hero_y,
                    }) {
                        self.trigger_trap(trap, crate::monster::trap::TOOKPLUNGE);
                    }
                }
            }
            return ECMD_TIME; // Came out of hiding; need '>' again to go down.
        }
        if self.hero_stuck_cannot_go("down") {
            return ECMD_TIME;
        }
        if !stairs_down && !ladder_down {
            let trap = self.trap_at(crate::dungeon::level::Coord {
                x: hero_x,
                y: hero_y,
            });
            if let Some(trap) =
                trap.filter(|&t| self.hero_teeters_at_pit(t) || self.hero_escaped_shaft(t))
            {
                self.trigger_trap(trap, crate::monster::trap::TOOKPLUNGE);
                return ECMD_TIME;
            }
            // C goes on for a known hole that can be fallen through, but the
            // hero has escaped that one above.
            if self.flags.autodig
                && !self.action_context.no_pickup
                && let Some(tool) = self.worn.weapon.filter(|&w| self.is_pick(w))
            {
                return self.use_digging_tool(tool);
            }
            let yet = trap.is_some_and(|t| i32::from(self.level.traps[t].kind) == VIBRATING_SQUARE);
            self.you_cant(if yet {
                "go down here yet."
            } else {
                "go down here."
            });
            return ECMD_OK;
        }
        if self.topology.is_named(self.hero.level, "valley") && !self.hero.events.gehennom_entered {
            self.you("are standing at the gate to Gehennom.");
            self.print_message("Unspeakable cruelty and harm lurk down there.");
            if self.y_n("Are you sure you want to enter?") != b'y' {
                return ECMD_OK;
            }
            self.print_message("So be it.");
            self.hero.events.gehennom_entered = true; // Don't ask again.
        }
        if self.leashed_pet_is_away() {
            self.you("are held back by your pet!");
            return ECMD_OK;
        }
        self.loop_state.at_ladder = self.terrain_at(hero_x, hero_y) == Terrain::Ladder;
        self.go_to_next_level(true);
        self.loop_state.at_ladder = false;
        ECMD_TIME
    }

    /// The `<` command.
    /// C: do.c:doup()
    pub(crate) fn up_command(&mut self) -> i32 {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let stairway = self.stairway_at(hero_x, hero_y);
        self.set_move_command(crate::command::DIR_UP, 0);
        if self.hero_is_rooted() {
            return ECMD_TIME;
        }
        // "Up" to get out of a pit...
        if self.hero.trap_turns != 0 && self.hero.trap_type == crate::dungeon::trap::TT_PIT {
            self.climb_out_of_pit();
            return ECMD_TIME;
        }
        if stairway.is_none_or(|s| !self.level.stairs[s].up) {
            self.you_cant("go up here.");
            return ECMD_OK;
        }
        if self.steed_is_stuck(true) {
            return ECMD_OK;
        }
        if self.hero_stuck_cannot_go("up") {
            return ECMD_TIME;
        }
        if self.near_capacity() > crate::hero::movement::SLT_ENCUMBER {
            let what = if self.terrain_at(hero_x, hero_y) == Terrain::Stairs {
                "stairs"
            } else {
                "ladder"
            };
            self.your(&format!("load is too heavy to climb the {what}."));
            return ECMD_TIME;
        }
        if self.topology.ledger_no(self.hero.level) == 1 {
            assert!(
                self.instance_flags.debug_fuzzer == 0,
                "the fuzzer is not ported"
            );
            if self.ask_yes_no(
                "Beware, there will be no return!  Still climb?",
                "yn",
                b'n',
                true,
            ) != b'y'
            {
                return ECMD_OK;
            }
        }
        if self.leashed_pet_is_away() {
            self.you("are held back by your pet!");
            return ECMD_OK;
        }
        self.loop_state.at_ladder = self.terrain_at(hero_x, hero_y) == Terrain::Ladder;
        self.go_to_previous_level(true);
        self.loop_state.at_ladder = false;
        ECMD_TIME
    }

    /// Goes to the next level down, or where the stairs lead.
    /// C: dungeon.c:next_level()
    fn go_to_next_level(&mut self, at_stairs: bool) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let stairway = self.stairway_at(hero_x, hero_y);
        if at_stairs && let Some(s) = stairway {
            self.level.stairs[s].traversed = true;
            let new_level = self.level.stairs[s].destination;
            self.go_to_level(new_level, at_stairs, false, false);
        } else {
            let hero_level = self.hero.level;
            let new_level = LevelAddress {
                dungeon: hero_level.dungeon,
                level: hero_level.level + 1,
            };
            self.go_to_level(new_level, at_stairs, !at_stairs, false);
        }
    }

    /// Goes to the previous level up, or where the stairs lead.
    /// C: dungeon.c:prev_level()
    fn go_to_previous_level(&mut self, at_stairs: bool) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let stairway = self.stairway_at(hero_x, hero_y);
        if at_stairs && let Some(s) = stairway {
            self.level.stairs[s].traversed = true;
        }
        let hero_level = self.hero.level;
        if at_stairs
            && let Some(s) = stairway
            && self.level.stairs[s].destination.dungeon != hero_level.dungeon
        {
            // An up dungeon branch.
            if hero_level.dungeon == 0 && hero_level.level == 1 && !self.hero.special_items.amulet {
                self.end_game_alive(crate::end_of_game::Death::Escaped);
            }
            let new_level = self.level.stairs[s].destination;
            self.go_to_level(new_level, at_stairs, false, false);
        } else {
            let new_level = LevelAddress {
                dungeon: hero_level.dungeon,
                level: hero_level.level - 1,
            };
            self.go_to_level(new_level, at_stairs, false, false);
        }
    }

    /// Schedules a level change for the end of this turn.
    /// C: do.c:schedule_goto()
    pub fn schedule_level_change(
        &mut self,
        to_level: LevelAddress,
        arrival_flags: i32,
        early_message: Option<&str>,
        post_msg: Option<&str>,
    ) {
        self.hero.level_change_flags = arrival_flags | UTOTYPE_DEFERRED;
        self.hero.destination_level = to_level;
        if let Some(m) = early_message {
            self.loop_state.deferred_pre_message = Some(m.to_owned());
        }
        if let Some(m) = post_msg {
            self.loop_state.deferred_post_message = Some(m.to_owned());
        }
    }

    /// Takes a level change that was scheduled for the end of the move.
    /// C: do.c:deferred_goto()
    pub(crate) fn do_deferred_level_change(&mut self) {
        if self.hero.level != self.hero.destination_level {
            let destination = self.hero.destination_level;
            let old_level = self.hero.level;
            // goto_level() zeroes u.utotype.
            let change_flags = self.hero.level_change_flags;
            if let Some(m) = self.loop_state.deferred_pre_message.clone() {
                self.print_message(&m);
            }
            self.go_to_level(
                destination,
                change_flags & UTOTYPE_ATSTAIRS != 0,
                change_flags & UTOTYPE_FALLING != 0,
                change_flags & UTOTYPE_PORTAL != 0,
            );
            if change_flags & UTOTYPE_RMPORTAL != 0
                && let Some(portal) = self.trap_at(self.hero.position)
            {
                self.delete_trap(portal);
                let at = self.hero.position;
                self.update_location(at.x, at.y);
            }
            if let Some(m) = self.loop_state.deferred_post_message.clone()
                && self.hero.level != old_level
            {
                self.print_message(&m);
            }
        }
        self.hero.level_change_flags = UTOTYPE_NONE;
        self.loop_state.deferred_pre_message = None;
        self.loop_state.deferred_post_message = None;
    }

    /// The player has been on this level in an earlier game.
    /// C: do.c:familiar_level_msg()
    fn feel_deja_vu(&mut self) {
        let which = self.rng.below(4);
        let seems = if self.blind() { "seems" } else { "looks" };
        let text = match (which, self.hallucination()) {
            (0, false) => "You have a sense of deja vu.".to_owned(),
            (1, false) => "You feel like you've been here before.".to_owned(),
            (2, false) => format!("This place {seems} familiar..."),
            (0, true) => format!("Whoa!  Everything {seems} different."),
            (1, true) => "You are surrounded by twisty little passages, all alike.".to_owned(),
            (2, true) => format!("Gee, this {seems} like uncle Conan's place..."),
            _ => return,
        };
        self.print_message(&text);
    }

    /// Records achievement `achievement` (C `ACH_*`), once.
    /// C: insight.c:record_achievement()
    pub(crate) fn record_achievement(&mut self, achievement: i8) {
        let mut i = 0;
        while self.hero.achievements[i] != 0 {
            if self.hero.achievements[i].abs() == achievement.abs() {
                // Already recorded.
                return;
            }
            i += 1;
        }
        self.hero.achievements[i] = achievement;
        // What is recorded during the final disclosure is not logged.
        if !self.program_state.game_over {
            self.log_achievement(achievement);
        }
    }

    /// Takes achievement `achievement` back, if the hero has it.
    /// C: insight.c:remove_achievement()
    pub(crate) fn remove_achievement(&mut self, achievement: i8) -> bool {
        let achievements = &mut self.hero.achievements;
        let Some(at) = achievements
            .iter()
            .position(|a| a.abs() == achievement.abs())
        else {
            return false;
        };
        achievements.copy_within(at + 1.., at);
        true
    }

    /// Takes the hero to level `new_level`: leaves and keeps the current
    /// level, makes or reloads the new one, and places the hero there, by
    /// the stairs (`at_stairs`), falling, or through a portal.
    /// C: do.c:goto_level()
    /// C: mon.c:set_ustuck()
    /// C: hack.c:set_uinwater()
    /// C: botl.c:check_gold_symbol()
    /// C macro: flag.h:notice_mon_off()
    /// C: do.c:maybe_lvltport_feedback()
    /// C: questpgr.c:deliver_splev_message()
    pub(crate) fn go_to_level(
        &mut self,
        new_level: LevelAddress,
        at_stairs: bool,
        falling: bool,
        portal: bool,
    ) {
        let mut new_level = new_level;
        let hero_level = self.hero.level;
        // The branch to Fort Ludios leads here until a vault connects to it; in
        // C this is below ledger number 1.
        if new_level.dungeon as usize >= self.topology.dungeons.len() {
            self.end_game_alive(crate::end_of_game::Death::Escaped);
        }
        let up = self.topology.depth(new_level) < self.topology.depth(hero_level);
        let fall_depth = self.topology.depth(new_level) - self.topology.depth(hero_level);
        let new_dungeon = hero_level.dungeon != new_level.dungeon;
        let prev_temperature = self.level.temperature;
        let level_count = self.topology.dungeons[new_level.dungeon as usize].level_count;
        if new_level.level > level_count {
            new_level.level = level_count;
        }
        if new_dungeon && self.topology.in_endgame(new_level) {
            if !self.hero.special_items.amulet {
                return;
            }
            if !self.wizard_mode {
                new_level = self.topology.named_levels["earth"];
            }
        }
        let tutorial = self.topology.special_dungeons.tutorial;
        let enters_tutorial = new_dungeon && new_level.dungeon == tutorial;
        let leaves_tutorial = new_dungeon && hero_level.dungeon == tutorial && !enters_tutorial;
        let up = up && !leaves_tutorial; // Arrive as if the game started.
        if enters_tutorial || leaves_tutorial {
            self.tell_of_tutorial(enters_tutorial);
        }
        let (mut at_stairs, was_in_tower) = (
            at_stairs,
            self.in_wizards_tower(self.hero.position.x, self.hero.position.y),
        );
        let mut new_ledger = self.topology.ledger_no(new_level);
        if new_ledger <= 0 {
            self.end_game_alive(crate::end_of_game::Death::Escaped);
        }
        // If you have the amulet and are trying to go up, the mysterious force
        // prevents you from doing so one time out of four, and may send you
        // deeper. The chance of its happening decreases with each time.
        if self.topology.in_hell(hero_level)
            && up
            && self.hero.special_items.amulet
            && !new_dungeon
            && !portal
            && hero_level.level < self.topology.dungeon(hero_level).level_count - 3
            && self.rng.below(4 + self.action_context.mysterious_force) == 0
        {
            match self.mysterious_force_moves_hero(was_in_tower) {
                Some(elsewhere) => new_level = elsewhere,
                None => return,
            }
            new_ledger = self.topology.ledger_no(new_level);
            at_stairs = false;
            self.loop_state.at_ladder = false;
        }
        // Prevent the player from going past the first quest level unless they
        // have been given the go-ahead by the leader.
        if self.topology.is_named(hero_level, "x-strt") && !new_dungeon && !self.may_go_on_quest() {
            self.print_message("A mysterious force prevents you from descending.");
            return;
        }
        if new_level == hero_level {
            return;
        }
        self.run_core_callbacks(crate::lua::core_state::NHCB_LVL_LEAVE, "goto_level");
        // Tethered movement makes level change while trapped feasible.
        if self.hero.trap_turns != 0 && self.hero.trap_type == crate::dungeon::trap::TT_BURIEDBALL {
            self.buried_ball_to_punishment(); // Before we leave the old level.
        }
        // Writing the current level flushes output before writing.
        self.window.mark_synch();
        // Context that applies to the level being left; a carried container's
        // lock stays.
        self.abandon_lock_of(None);
        self.loop_state.trap_setting.object = None;
        self.instance_flags.travel_destination = crate::dungeon::level::Coord { x: 0, y: 0 };
        self.action_context.polearm.hit_monster = None;
        if falling {
            // Only a trap door or hole.
            let hero = self.hero.position;
            self.impact_drop(None, hero.x, hero.y, Some(new_level.level));
        }
        self.check_special_room(true);
        if self.worn.ball.is_some() {
            self.lift_ball_and_chain();
        }
        self.free_hero_from_trap(false);
        let hero = self.hero.position;
        self.fill_pit(hero.x, hero.y);
        self.set_hero_stuck_to(None);
        self.hero.underwater = false;
        self.hero.undetected = false;
        if !self.instance_flags.no_followers {
            self.gather_followers(false);
        }
        self.note_level_features();
        // The hero sees nothing on the level any more.
        self.recalculate_vision(2);
        // Keep the level being left.
        self.note_last_moves();
        if leaves_tutorial || (new_dungeon && self.topology.in_endgame(new_level)) {
            self.leave_levels_for_good(leaves_tutorial);
        } else {
            self.save_level_and_keep()
                .unwrap_or_else(|why| panic!("{why}"));
        }
        let rogue = self.topology.is_named(new_level, "rogue");
        if rogue || self.topology.is_named(hero_level, "rogue") {
            use crate::display::symbols::GraphicsSet;
            self.symbols.assign_graphics(if rogue {
                GraphicsSet::Rogue
            } else {
                GraphicsSet::Primary
            });
            self.reset_glyph_map(crate::display::GlyphMapTrigger::SymChange);
        }
        // As C's `check_gold_symbol()`. Level teleports don't show the way.
        if at_stairs || falling || portal {
            self.note_branch(hero_level, new_level);
        }
        self.hero.previous_level = hero_level;
        self.hero.level = new_level;
        self.hero.destination_level = new_level;
        self.hero.level_change_flags = UTOTYPE_NONE;
        let builds_up = self.topology.builds_up(new_level);
        let reached = &mut self.topology.dungeons[new_level.dungeon as usize].deepest_reached;
        if !builds_up {
            if new_level.level > *reached {
                *reached = new_level.level;
            }
        } else if *reached == 0 || new_level.level < *reached {
            *reached = new_level.level;
        }
        // The special level code may override these.
        self.up_destination = Default::default();
        self.down_destination = Default::default();

        let new = self.level_info[new_ledger as usize] & crate::program::playground::HAS_FILE == 0;
        let mut familiar = false;
        if new {
            let data_dir = self.data_dir.clone();
            let strong_seed = self.strong_seed;
            self.make_level(&data_dir, strong_seed)
                .unwrap_or_else(|e| panic!("mklev: {e:?}"));
            familiar = self.died_here_before();
        } else {
            // Returning to a level: C reseeds from a strong seed, then
            // reloads it.
            if let Some(seed) = self.strong_seed {
                self.rng
                    .reseed_random(crate::rng::RngStream::Core, true, || seed);
                self.rng
                    .reseed_random(crate::rng::RngStream::Display, true, || seed);
            }
            self.return_to_level(new_ledger);
            self.init_level_objects();
        }
        self.reglyph_dark_room();
        self.hero.underwater = false;
        // Before the level change messages.
        self.vision_reset();
        self.vision.full_recalc = false;
        self.flush_screen_postpone();

        let at_ladder = self.loop_state.at_ladder;
        let mut falls = false;
        if portal && !self.topology.in_endgame(self.hero.level) {
            // Find the portal on the new level.
            let portal = self
                .level
                .traps
                .iter()
                .position(|t| i32::from(t.kind) == crate::tables::ids::MAGIC_PORTAL);
            if let Some(portal) = portal {
                self.see_trap(portal);
                let at = self.level.traps[portal].position;
                self.hero_on_new_position(at.x, at.y);
            } else {
                // The quest's is gone once the hero has been expelled.
                let quest_start = |g: &Self, level| g.topology.is_named(level, "x-strt");
                if !self.hero.events.quest_expelled
                    || !(quest_start(self, self.hero.previous_level)
                        || quest_start(self, self.hero.level))
                {
                    self.impossible("goto_level: no corresponding portal!");
                }
                self.hero_on_random_spot(false, false);
            }
        } else if at_stairs && !self.topology.in_endgame(self.hero.level) {
            let previous_level = self.hero.previous_level;
            if let Some(s) = self.stairway_find_from(previous_level, at_ladder) {
                let p = self.level.stairs[s].position;
                self.hero_on_new_position(p.x, p.y);
                self.level.stairs[s].traversed = true;
            } else if new_dungeon {
                self.hero_on_special_stairs(up);
            } else if up {
                self.hero_on_down_stairs();
            } else {
                self.hero_on_up_stairs();
            }
            if up {
                let great_effort = self.worn.ball.is_some() && !self.levitation();
                if self.flags.verbose || great_effort {
                    let climb = self.hero_locomotion("climb");
                    let who = if great_effort {
                        "With great effort, you"
                    } else {
                        "You"
                    };
                    self.print_message(&format!(
                        "{who} {climb} up{} the {}.",
                        if self.flying() && at_ladder {
                            " along"
                        } else {
                            ""
                        },
                        if at_ladder { "ladder" } else { "stairs" }
                    ));
                }
            } else if self.hero.dz == 0 {
                // Stayed on the same level?
            } else if self.flying() {
                if self.flags.verbose {
                    self.you(&format!(
                        "fly down {}.",
                        if at_ladder {
                            "along the ladder"
                        } else {
                            "the stairs"
                        }
                    ));
                }
            } else if self.near_capacity() > crate::hero::movement::UNENCUMBERED
                || self.worn.ball.is_some()
                || self.fumbling()
            {
                let what = if at_ladder { "ladder" } else { "stairs" };
                self.you(&format!("fall down the {what}."));
                if let Some(ball) = self.worn.ball {
                    self.ball_drags_hero_downstairs();
                    if !self.welded(ball) {
                        self.release_ball(false);
                    }
                }
                // Falling off steed has its own loss of hit points.
                if self.hero.steed.is_some() {
                    self.dismount(crate::monster::death::DismountReason::Fell);
                } else {
                    let damage_taken = self.rng.roll(3);
                    let damage_taken = self.maybe_half_physical_damage(damage_taken);
                    self.lose_hit_points(
                        damage_taken,
                        crate::end_of_game::Killer::By(if at_ladder {
                            "falling off a ladder"
                        } else {
                            "tumbling down a flight of stairs"
                        }),
                    );
                }
                self.self_touch();
            } else if self.flags.verbose {
                self.you(if at_ladder {
                    "climb down the ladder."
                } else {
                    "descend the stairs."
                });
            }
        } else {
            self.hero_on_random_spot(up, was_in_tower);
            if falling {
                if self.worn.ball.is_some_and(|ball| !self.welded(ball)) {
                    self.ball_falls();
                }
                self.self_touch(); // "Falling, you"
                falls = true;
            }
        }

        if self.worn.ball.is_some() {
            self.place_ball_and_chain();
        }
        self.deliver_objects(false);
        self.place_arriving_monsters();
        self.kill_genocided_monsters(); // For those wiped out while in limbo.
        // Timers that went off while the hero was away.
        self.run_timers();
        let at = self.hero.position;
        if let Some(monster) = self.monster_at_position(at.x, at.y) {
            self.hero_collides_with_monster(monster);
        }
        let hero_level = self.hero.level;
        // Initial movement of bubbles just before vision_recalc().
        self.drifting_things_move();

        // Reset the screen.
        self.vision_reset();
        self.reset_glyph_map(crate::display::GlyphMapTrigger::LevelChange);
        self.accessibility.notices_blocked += 1; // Not yet!
        self.redraw_screen();
        self.flush_screen_postpone();

        // Messages after the screen reset.
        self.report_materializing();
        if let Some(msg) = self.level_message.take() {
            self.deliver_by_message(&msg);
        }
        let in_hell = self.topology.in_hell(hero_level);
        let in_valley = self.topology.is_named(hero_level, "valley");
        if in_hell && !self.topology.in_hell(self.hero.previous_level) {
            if in_valley {
                self.you("arrive at the Valley of the Dead...");
                self.print_message_the("odor of burnt flesh and decay pervades the air.");
                self.you_hear("groans and moans everywhere.");
            }
            self.record_achievement(ACH_HELL);
        }
        // In case we've managed to bypass the Valley's stairway down.
        if in_hell && !in_valley {
            self.hero.events.gehennom_entered = true;
        }
        if familiar {
            self.feel_deja_vu();
        }
        if self.topology.in_endgame(hero_level) {
            if new_dungeon {
                self.record_achievement(ACH_ENDG);
            }
            if new && self.topology.is_named(hero_level, "astral") {
                self.reach_final_level(); // Guardian angel, &c.
                self.record_achievement(ACH_ASTR);
            } else if new_dungeon && self.hero.special_items.amulet {
                self.resurrect_wizard(); // Force confrontation with Wizard.
            }
        } else if self.topology.in_quest(hero_level) {
            self.hero_arrives_on_quest();
        } else if self.topology.is_named(hero_level, "knox") {
            // Alarm stops working once Croesus has died.
            if new || self.monster_vitals[crate::tables::ids::PM_CROESUS as usize].died == 0 {
                self.you("have penetrated a high security area!");
                self.print_message("An alarm sounds!");
                for monster in self.monsters.monster_chain(self.level.monsters) {
                    if !self.monsters.get(monster).is_dead() {
                        self.monsters.get_mut(monster).sleeping = false;
                    }
                }
            }
        } else if self.topology.in_mines(hero_level) {
            if new_dungeon {
                self.record_achievement(ACH_MINE);
            }
        } else if self.topology.in_sokoban(hero_level) {
            if new_dungeon {
                self.record_achievement(ACH_SOKO);
            }
        } else {
            if new && self.topology.is_named(hero_level, "rogue") {
                self.you("enter what seems to be an older, more primitive world.");
            } else if new && self.topology.is_named(hero_level, "bigrm") {
                self.record_achievement(ACH_BGRM);
            }
            // The quest leader's call from the quest's entrance level.
            let events = &self.hero.events;
            if !self.topology.in_quest(self.hero.previous_level)
                && self.at_quest_entrance()
                && !(events.quest_completed
                    || events.quest_expelled
                    || self.quest_status.leader_is_dead)
            {
                let text = if !events.quest_called {
                    "quest_portal" // Main "leader needs help" message.
                } else if self.role.species == PM_ROGUE {
                    "quest_portal_demand"
                } else {
                    "quest_portal_again"
                };
                self.hero.events.quest_called = true;
                self.show_common_text(text);
            }
        }
        self.temperature_change_message(prev_temperature);
        if new {
            let major = self.topology.in_endgame(hero_level)
                && !self.topology.is_named(hero_level, "astral")
                || self.topology.in_quest(hero_level);
            let flags = if major {
                crate::command::chronicle::LOG_ACHIEVEMENT
            } else {
                crate::command::chronicle::LOG_DEBUG
            };
            let what = self.level_description(hero_level, true);
            self.live_log(flags, &format!("entered {what}"));
            if self.role.species == crate::tables::ids::PM_TOURIST {
                let difference = self.level_difficulty();
                self.more_experienced(difference, 0);
                self.check_new_experience_level();
            }
        }
        self.hero.previous_level = self.hero.level;
        self.save_current_state();
        self.accessibility.notices_blocked -= 1;
        self.notice_all_monsters(true);
        self.recall_annotation();
        self.check_special_room(false);
        self.deliver_objects(true);
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        self.in_out_region(hero_x, hero_y);
        if !new {
            self.catch_up_shop_repairs();
        }
        if falls {
            let levels = fall_depth;
            let damage = self.rng.dice(levels.max(1), 6);
            let damage = self.maybe_half_physical_damage(damage);
            self.lose_hit_points(
                damage,
                crate::end_of_game::Killer::By("falling down a mine shaft"),
            );
        }
        self.pickup(1);
    }

    /// Puts the hero at a random place on the level they come to, from below
    /// if `up`; a hero from the Wizard's Tower stays `in_tower`.
    /// C: dungeon.c:u_on_rndspot()
    pub(crate) fn hero_on_random_spot(&mut self, up: bool, in_tower: bool) {
        let (mut area, kind) = if up && !(in_tower && self.is_wizards_tower_level()) {
            (
                self.up_destination,
                crate::level_generation::special_level::LR_UPTELE,
            )
        } else {
            (
                self.down_destination,
                crate::level_generation::special_level::LR_DOWNTELE,
            )
        };
        if in_tower && self.is_wizards_tower_level() {
            // Stay inside the Wizard's tower when feasible.
            area = crate::level_generation::special_level::DestinationArea {
                low_x: area.excluded_low_x,
                low_y: area.excluded_low_y,
                high_x: area.excluded_high_x,
                high_y: area.excluded_high_y,
                ..Default::default()
            };
        }
        self.place_level_region(
            [area.low_x, area.low_y, area.high_x, area.high_y],
            [
                area.excluded_low_x,
                area.excluded_low_y,
                area.excluded_high_x,
                area.excluded_high_y,
            ],
            kind,
            None,
        )
        .expect("placing the hero makes nothing");
        // Might have just left solid rock and unblocked levitation.
        self.switch_terrain();
    }

    /// Puts a hero who goes `up`, or down, on the stairs from another dungeon,
    /// or else at a random place.
    /// C: stairs.c:u_on_sstairs()
    /// C: stairs.c:stairway_find_special_dir()
    pub(crate) fn hero_on_special_stairs(&mut self, up: bool) {
        let here = self.hero.level.dungeon;
        let stairs = self
            .level
            .stairs
            .iter()
            .find(|s| s.destination.dungeon != here && s.up != up)
            .map(|s| s.position);
        match stairs {
            Some(at) => self.hero_on_new_position(at.x, at.y),
            None => self.hero_on_random_spot(up, false),
        }
    }

    /// The mysterious force stops a hero who goes up in Gehennom: the level they
    /// get to instead, unless it is the same.
    /// C: do.c:goto_level()
    /// C: dungeon.c:assign_rnd_level()
    fn mysterious_force_moves_hero(&mut self, in_tower: bool) -> Option<LevelAddress> {
        let here = self.hero.level;
        let odds = 3 + i32::from(self.hero.alignment.kind); // 2..4
        let mut deeper = if odds <= 1 { 0 } else { self.rng.below(odds) };
        let mut to = here;
        if deeper != 0 {
            let last = self.topology.dungeon(here).level_count;
            to.level = (here.level + self.rng.roll(deeper) as i16).min(last);
            deeper = i32::from(to.level - here.level); // Actual descent.
            // If inside the tower, stay inside.
            let tower = ["wizard1", "wizard2", "wizard3"]
                .iter()
                .any(|name| self.topology.is_named(to, name));
            if in_tower && !tower {
                deeper = 0;
            }
        }
        if deeper == 0 {
            to = here;
        }
        self.print_message("A mysterious force momentarily surrounds you...");
        // Each time it kicks in, the chance of doing so again may drop; that
        // drops faster, on average, when it moves the hero further.
        self.action_context.mysterious_force += self.rng.below(deeper + 2);
        if to == here {
            self.teleport_hero_safely(0);
            self.leashed_pet_is_away();
            return None;
        }
        Some(to)
    }

    /// The hero enters the endgame, or leaves the tutorial: the levels behind
    /// (those of the `tutorial_only`), and all that was on its way to them,
    /// are gone.
    /// C: do.c:goto_level(), with `cant_go_back`
    fn leave_levels_for_good(&mut self, tutorial_only: bool) {
        let tutorial = self.topology.special_dungeons.tutorial;
        let astral = self.topology.named_levels["astral"].dungeon as usize;
        self.free_lua_themes((!tutorial_only).then_some(astral), tutorial_only);
        let tutorial_ledgers: Vec<i32> = (1..=self.topology.dungeons[tutorial as usize]
            .level_count)
            .map(|level| LevelAddress {
                dungeon: tutorial,
                level,
            })
            .map(|level| self.topology.ledger_no(level))
            .collect();
        let is_in_tutorial = |ledger: i32| tutorial_ledgers.contains(&ledger);
        self.save_level_and_free();
        // Discard unreachable levels, but keep number 0.
        for ledger in (1..=self.topology.max_ledger_number()).rev() {
            if !tutorial_only || is_in_tutorial(ledger) {
                self.delete_level_file(ledger);
            }
        }
        self.forget_dungeons(tutorial_only.then_some(tutorial));
        self.discard_migrations();
    }

    /// Whether this level has the quest's entrance.
    /// C: dungeon.c:at_dgn_entrance("The Quest")
    /// C: dungeon.c:at_dgn_entrance()
    pub(crate) fn at_quest_entrance(&self) -> bool {
        let quest = self.topology.special_dungeons.quest;
        self.topology
            .connections
            .iter()
            .any(|b| b.end1 == self.hero.level && b.end2.dungeon == quest)
    }

    /// How hot or cold it is here.
    /// C: do.c:hellish_smoke_mesg()
    pub(crate) fn hellish_smoke_message(&mut self) {
        let hot = self.level.temperature > 0;
        if self.level.temperature != 0 {
            let how = if hot { "hot" } else { "cold" };
            self.print_message(&format!("It is {how} here."));
        }
        if hot && self.topology.in_hell(self.hero.level) {
            let t = self.creature_type(crate::monster::traits::Creature::Hero);
            let how = if t.olfaction() { "smell" } else { "sense" };
            self.you(&format!("{how} smoke..."));
        }
    }

    /// Messages for a change in the level's temperature.
    /// C: do.c:temperature_change_msg()
    fn temperature_change_message(&mut self, prev_temperature: i8) {
        if prev_temperature != self.level.temperature {
            if self.level.temperature != 0 {
                self.hellish_smoke_message();
            } else if prev_temperature > 0 {
                let what = if self.topology.in_hell(self.hero.previous_level) {
                    "and smoke are"
                } else {
                    "is"
                };
                self.print_message_the(&format!("heat {what} gone."));
            } else if prev_temperature < 0 {
                self.you("are out of the cold.");
            }
        }
    }

    /// How the hero moves: "climb" and the like, or flying or a form's
    /// own locomotion.
    /// C: hack.c:u_locomotion()
    pub(crate) fn hero_locomotion(&self, default: &'static str) -> String {
        let capital = default.starts_with(|c: char| c.is_ascii_uppercase());
        if self.levitation() {
            if capital { "Float" } else { "float" }.to_owned()
        } else if self.flying() {
            if capital { "Fly" } else { "fly" }.to_owned()
        } else {
            self.monster_types[self.hero.current_species as usize]
                .locomotion(default)
                .to_owned()
        }
    }
}

/// How something arrives on another level.
/// C: MIGR_*
const MIGR_RANDOM: i64 = 0;
const MIGR_STAIRS_UP: i64 = 3;
const MIGR_LADDER_UP: i64 = 5;
const MIGR_SSTAIRS: i64 = 7;
pub(crate) const MIGR_WITH_HERO: i64 = 9;
pub(crate) const MIGR_NOBREAK: i64 = 1024;
pub(crate) const MIGR_NOSCATTER: i64 = 2048;
const MIGR_TO_SPECIES: i64 = 4096;

/// Where a thing dropped on a spot falls to; C's `down_gate()` and
/// `drop_to()` results.
pub(crate) struct Fall {
    /// C: MIGR_*
    how: i64,
    to: LevelAddress,
    /// C: gg.gate_str
    gate: &'static str,
}

/// C: invent.c:any_obj_ok()
pub(super) fn any_object_ok(_: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        Some(_) => ObjectSuitability::Suggest,
        None => ObjectSuitability::Exclude,
    }
}

// Dropping things.
impl Game {
    /// The `d` command.
    /// C: do.c:dodrop()
    pub(crate) fn drop_command(&mut self) -> i32 {
        if self.hero.shops[0] != 0 {
            self.set_sell_mode(SellMode::Deliberate);
        }
        let result = match self.get_object("drop", any_object_ok, true, true) {
            Some(Chosen::Object(object)) => self.drop_object(object),
            _ => ECMD_FAIL,
        };
        if self.hero.shops[0] != 0 {
            self.set_sell_mode(SellMode::Normal);
        }
        if result != 0 {
            self.reset_occupations();
        }
        result
    }

    /// Whether the hero can let go of `object`, saying why not if `word`
    /// says what for.
    /// C: do.c:canletgo()
    pub(crate) fn can_let_go(&mut self, object: ObjectId, word: &str) -> bool {
        let o = self.objects.get(object);
        let (worn, object_type, cursed, quantity, mut some) = (
            o.worn_mask,
            o.kind,
            o.cursed,
            o.quantity,
            o.corpse_species != 0,
        );
        if word == "throw" && object_type == LOADSTONE && cursed && quantity > 1 {
            some = true;
        }
        if worn & (W_ARMOR | W_ACCESSORY) != 0 {
            if !word.is_empty() {
                self.message_no_repeat(&format!("You cannot {word} something you are wearing."));
            }
            return false;
        }
        if self.welded(object) {
            if !word.is_empty() {
                let mut hand = self
                    .body_part(crate::object::names::body_parts::HAND)
                    .to_owned();
                if self.bimanual(object) {
                    hand = crate::command::item_actions::plural(&hand);
                }
                self.message_no_repeat(&format!(
                    "You cannot {word} something welded to your {hand}."
                ));
            }
            return false;
        }
        if object_type == LOADSTONE && cursed {
            if !word.is_empty() {
                // getobj() leaves the count asked for in corpsenm.
                let any = if some { " any of" } else { "" };
                let s = if quantity == 1 { "" } else { "s" };
                self.print_message(&format!(
                    "For some reason, you cannot {word}{any} the stone{s}!"
                ));
            }
            self.objects.get_mut(object).corpse_species = 0;
            self.set_buc_known(object, true);
            return false;
        }
        if object_type == LEASH && self.objects.get(object).corpse_species > 0 {
            if !word.is_empty() {
                let hand = self.body_part(crate::object::names::body_parts::HAND);
                self.print_message_the(&format!("leash is tied around your {hand}."));
            }
            return false;
        }
        if worn & W_SADDLE != 0 {
            if !word.is_empty() {
                self.you(&format!("cannot {word} something you are sitting on."));
            }
            return false;
        }
        true
    }

    /// Drops `object`.
    /// C: do.c:drop()
    /// C: do.c:better_not_try_to_drop_that()
    pub(crate) fn drop_object(&mut self, object: ObjectId) -> i32 {
        if !self.can_let_go(object, "drop") {
            return ECMD_FAIL;
        }
        let o = self.objects.get(object);
        let (object_type, class) = (o.kind, o.class);
        if object_type == CORPSE && self.hand_is_petrified_by(object) {
            let name = self.object_monster_name(object);
            let hand = self.body_part(crate::object::names::body_parts::HAND);
            let query = format!("Drop the {name} corpse without {hand} protection on?");
            if !self.ask_carefully(true, &query) {
                return ECMD_FAIL;
            }
        }
        // C checks for a welded weapon again, which canletgo() refused.
        self.unwield_dropped(object);
        if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            // Barrier between you and the floor.
            if self.flags.verbose {
                let mut whom = self.monster_name(engulfer);
                if self.monster_type_of(engulfer).digests() {
                    let stomach =
                        self.monster_body_part(engulfer, crate::object::names::body_parts::STOMACH);
                    whom = format!("{} {stomach}", crate::monster::death::possessive(&whom));
                }
                let what = if self.is_unpaid(object) {
                    self.your_object_name(object)
                } else {
                    self.full_object_name(object)
                };
                self.you(&format!("drop {what} into {whom}."));
            }
            self.objects.get_mut(object).how_lost = crate::object::pickup::LOST_DROPPED;
            self.drop_carried(object);
            return ECMD_TIME;
        }
        let terrain = self
            .level
            .cell(self.hero.position)
            .expect("on the map")
            .terrain;
        if (class == RING_CLASS || object_type == MEAT_RING) && terrain == Terrain::Sink {
            self.drop_ring_down_sink(object);
            return ECMD_TIME;
        }
        if !self.can_reach_floor(true) {
            // The hero might be levitating due to #invoke Heart of Ahriman; if
            // so, that would end as it leaves the inventory, and the object
            // should hit the floor before the hero comes down.
            let keeps_afloat = self.object_keeps_hero_afloat(object);
            if keeps_afloat {
                // Other than W_ARTI.
                self.hero.properties[LEVITATION].extrinsic = W_ART;
            }
            if self.flags.verbose {
                let name = self.full_object_name(object);
                self.you(&format!("drop {name}."));
            }
            self.remove_from_inventory(object);
            self.hit_floor(object, true);
            if keeps_afloat {
                self.float_down(I_SPECIAL | crate::hero::attributes::TIMEOUT, W_ARTI | W_ART);
            }
            return ECMD_TIME;
        }
        if terrain != Terrain::Altar && self.flags.verbose {
            let name = self.full_object_name(object);
            self.you(&format!("drop {name}."));
        }
        self.objects.get_mut(object).how_lost = crate::object::pickup::LOST_DROPPED;
        self.drop_carried(object);
        ECMD_TIME
    }

    /// Takes `object` out of the hero's hands and quiver.
    fn unwield_dropped(&mut self, object: ObjectId) {
        if Some(object) == self.worn.weapon {
            self.set_weapon(None);
        }
        if Some(object) == self.worn.quiver {
            self.set_quiver(None);
        }
        if Some(object) == self.worn.swap_weapon {
            self.set_swap_weapon(None);
        }
    }

    /// Drops carried `object` silently.
    /// C: do.c:dropx()
    pub(crate) fn drop_carried(&mut self, object: ObjectId) {
        self.remove_from_inventory(object);
        if self.hero.swallowed {
            return self.drop_free(object, false);
        }
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        if self.ship_object(object, x, y, false) {
            return;
        }
        if self
            .level
            .cell(self.hero.position)
            .expect("on the map")
            .terrain
            == Terrain::Altar
        {
            self.altar_object(object);
        }
        self.drop_free(object, false);
    }

    /// Puts free `object` on the floor under the hero, hard if
    /// `with_impact`.
    /// C: do.c:dropz()
    /// C: do.c:dropy()
    pub(crate) fn drop_free(&mut self, object: ObjectId, with_impact: bool) {
        self.unwield_dropped(object);
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        if let Some(engulfer) = self.hero.stuck_to.filter(|_| self.hero.swallowed) {
            // It doesn't pick up the ball.
            if Some(object) != self.worn.ball {
                // Moving shop item into engulfer's inventory treated as theft.
                if self.is_unpaid(object) {
                    self.steal_from_shop(object, x, y, true, false);
                }
                // Add to engulfer's inventory if not immediately eaten.
                if !self.engulfer_digests_food(engulfer, object) {
                    self.monster_pick_up(engulfer, object);
                }
            }
            self.encumbrance_message();
            return;
        }
        if self.floor_effects_with(object, x, y, "drop") {
            return;
        }
        self.place_object(object, x, y);
        if with_impact {
            self.container_impact_damage(object, x, y, false);
        }
        self.impact_disturbs_zombies(object, with_impact);
        if Some(object) == self.worn.ball {
            self.drop_ball(x, y);
        } else if self.level.has_shop {
            self.sell_object(object, x, y);
        }
        self.stack_object(object);
        if self.blind() && self.levitation() {
            self.map_object(object, false);
        }
        self.update_location(x, y);
        self.encumbrance_message();
    }

    /// Free `object` falls to the floor under a hero who cannot reach it.
    /// C: dothrow.c:hitfloor()
    /// C: dothrow.c:hero_breaks()
    pub(crate) fn hit_floor(&mut self, object: ObjectId, verbosely: bool) {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let terrain = self.terrain_at(x, y);
        if matches!(terrain, Terrain::Air | Terrain::Cloud)
            || self.is_pool(x, y)
            || self.hero.underwater
            || self.hero.swallowed
        {
            self.drop_free(object, false);
            return;
        }
        if terrain == Terrain::Altar {
            self.altar_object(object);
        } else if verbosely {
            let verb = if self.objects.get(object).kind == WAN_STRIKING {
                "strike"
            } else {
                "hit"
            };
            let mut surface_name = self.surface(x, y);
            if let Some(t) = self
                .trap_at(Coord { x, y })
                .filter(|&t| self.level.traps[t].seen)
            {
                match i32::from(self.level.traps[t].kind) {
                    TRAPDOOR => surface_name = "trap door",
                    HOLE => surface_name = "edge of the hole",
                    PIT | SPIKED_PIT => surface_name = "edge of the pit",
                    _ => {}
                }
            }
            let name = self.full_object_name_capitalized(object);
            let verb = self.object_tense(object, verb);
            self.print_message(&format!("{name} {verb} the {surface_name}."));
        }
        if self.hero_breaks(object, x, y, true) || self.ship_object(object, x, y, false) {
            return;
        }
        self.drop_free(object, true);
    }

    /// Says that `object` breaks.
    /// C: dothrow.c:breakmsg()
    pub(crate) fn break_message(&mut self, object: ObjectId, in_view: bool) {
        // Which erode_obj() will say.
        if self.is_crackable(object) {
            return;
        }
        let o = self.objects.get(object);
        match o.kind {
            EGG | MELON => self.print_message("Splat!"),
            CREAM_PIE => {
                if in_view {
                    self.print_message("What a mess!");
                }
            }
            ACID_VENOM | BLINDING_VENOM => self.print_message("Splash!"),
            _ if !in_view => self.you_hear("something shatter!"),
            _ => {
                let s = if o.quantity == 1 { "s" } else { "" };
                let pieces = if o.class == POTION_CLASS {
                    ""
                } else {
                    " into a thousand pieces"
                };
                let name = self.full_object_name_capitalized(object);
                self.print_message(&format!("{name} shatter{s}{pieces}!"));
            }
        }
    }

    /// The demon in a broken camera may come out at (`x`, `y`), angry if it was
    /// `cursed`.
    /// C: dothrow.c:release_camera_demon()
    pub(crate) fn release_camera_demon(&mut self, cursed: bool, x: i16, y: i16) {
        if self.rng.below(3) != 0 {
            return;
        }
        let species = if self.rng.below(3) != 0 {
            PM_HOMUNCULUS
        } else {
            PM_IMP
        };
        let Some(demon) = self.make_monster(Some(species), x, y, MM_NOMSG) else {
            return;
        };
        if self.can_spot_monster(demon) {
            let who = if self.hallucination() {
                let name = crate::object::names::grammar::an(&self.random_monster_name());
                crate::object::names::grammar::capitalized(name)
            } else {
                "The picture-painting demon".to_owned()
            };
            self.print_message(&format!("{who} is released!"));
        }
        self.monsters.get_mut(demon).peaceful = !cursed;
        self.set_malign(demon);
    }

    /// The hero pays for `object`, broken at (`x`, `y`), if it was their fault.
    /// C: dothrow.c:breakobj()
    pub(super) fn charge_for_broken_object(
        &mut self,
        object: ObjectId,
        x: i16,
        y: i16,
        breaker: Breaker,
    ) {
        let unpaid = self.objects.get(object).unpaid;
        match breaker {
            Breaker::Other => {}
            Breaker::Hero if !unpaid => self.pay_for_breakage(object, x, y),
            _ => {
                if self.hero.shops[0] != 0 || unpaid {
                    self.check_shop_object(object, x, y, true);
                }
            }
        }
    }

    /// `object` breaks at (`x`, `y`): false if it does not after all.
    /// C: dothrow.c:breakobj()
    pub(crate) fn break_object(
        &mut self,
        object: ObjectId,
        x: i16,
        y: i16,
        breaker: Breaker,
    ) -> bool {
        let hero_caused = breaker != Breaker::Other;
        use crate::object::erosion::{EF_DESTROY, EF_VERBOSE, ErosionOutcome, ErosionType};
        if self.is_crackable(object) {
            let name = self.armor_simple_name(object);
            return self.erode_object(
                object,
                Some(&name),
                ErosionType::Crack,
                EF_DESTROY | EF_VERBOSE,
            ) == ErosionOutcome::Destroyed;
        }
        let mut explodes = false;
        let o = self.objects.get(object);
        match o.kind {
            MIRROR if hero_caused => self.change_luck(-2),
            EXPENSIVE_CAMERA => {
                let cursed = o.cursed;
                self.release_camera_demon(cursed, x, y);
            }
            EGG => {
                explodes = o.corpse_species == i32::from(PM_PYROLISK);
                if hero_caused && o.special != 0 && o.corpse_species >= 0 {
                    let n = o.quantity.min(5) as i8;
                    self.change_luck(-n);
                }
            }
            object_type if o.class == POTION_CLASS => {
                self.objects.get_mut(object).in_use = true;
                let near =
                    (x - self.hero.position.x).abs() <= 1 && (y - self.hero.position.y).abs() <= 1;
                if object_type == POT_OIL && self.objects.get(object).lit {
                    self.explode_oil(object, x, y);
                } else if near
                    && (!self.hero_form_breathless()
                        || self
                            .creature_type(crate::monster::traits::Creature::Hero)
                            .has_eyes())
                {
                    let towel = self.worn.blindfold.is_some_and(|b| {
                        let b = self.objects.get(b);
                        b.kind == TOWEL && b.special > 0
                    });
                    if object_type != POT_WATER && !towel {
                        if self.hero_form_breathless() {
                            let (eyes, water) = self.eyes_that("water");
                            self.your(&format!("{eyes} {water}."));
                        } else {
                            self.you("smell a peculiar odor...");
                        }
                    }
                    self.potion_vapors(object);
                }
            }
            _ => {}
        }
        self.charge_for_broken_object(object, x, y, breaker);
        self.destroy_object(object);
        if explodes {
            let damage = self.rng.dice(3, 6);
            self.explode(
                x,
                y,
                crate::combat::explosions::MONSTER_FIREBALL,
                damage,
                crate::combat::explosions::BlastSource::Magic,
                crate::combat::explosions::BlastLook::Fiery,
                false,
            );
        }
        true
    }

    /// Breaks what is fragile in container `object`, which was at (`x`, `y`)
    /// before it landed hard. If it was dropped or thrown rather than `kicked`,
    /// what is not unpaid is the hero's.
    /// C: dokick.c:container_impact_dmg()
    pub(crate) fn container_impact_damage(
        &mut self,
        object: ObjectId,
        x: i16,
        y: i16,
        kicked: bool,
    ) {
        let o = self.objects.get(object);
        if !Self::is_container(o.kind) || Self::is_magic_bag(o.kind) {
            return;
        }
        let contents = self.objects.object_chain(o.contents);
        let room = self.shop_room_at(x, y);
        let shopkeeper = self
            .shopkeeper_of(room)
            .filter(|_| self.is_costly_spot(x, y));
        let hero = self.hero.position;
        let insider = self.hero.shops[0] != 0
            && self.shop_room_inside(hero.x, hero.y) != 0
            && room == self.hero.shops[0];
        let mut loss = 0;
        let mut changed = false;
        for content in contents {
            let c = self.objects.get(content);
            let (object_type, class) = (c.kind, c.class);
            let (special, corpse_species, quantity) = (c.special, c.corpse_species, c.quantity);
            let glass = self.object_types.types[object_type as usize].material == GLASS;
            let result = if glass && class != GEM_CLASS && !self.object_resists(content, 33, 100) {
                "shatter"
            } else if object_type == EGG && self.rng.below(3) == 0 {
                "cracking"
            } else {
                continue;
            };
            if object_type == MIRROR {
                self.change_luck(-2);
            }
            if object_type == EGG && special != 0 && corpse_species >= 0 {
                self.change_luck(-1);
            }
            self.you_hear(&format!("a muffled {result}."));
            if let Some(shopkeeper) = shopkeeper {
                let c = self.objects.get_mut(content);
                if !kicked && !c.unpaid {
                    c.no_charge = true;
                }
                let peaceful = self.monsters.get(shopkeeper).peaceful;
                loss += self.steal_from_shop(content, x, y, peaceful, true);
            }
            if quantity > 1 {
                self.use_up(content);
            } else {
                self.extract_object(content);
                self.delete_object(content, None);
            }
            self.objects.get_mut(object).contents_known = false;
            changed = true;
        }
        if changed {
            let weight = self.weight(object) as u32;
            self.objects.get_mut(object).weight = weight;
        }
        if let Some(shopkeeper) = shopkeeper.filter(|_| loss != 0) {
            if insider {
                let (name, zorkmids) =
                    self.in_call_order(|g| g.shopkeeper_name(shopkeeper), |g| g.currency(loss));
                self.you(&format!(
                    "owe {name} {loss} {zorkmids} for objects destroyed."
                ));
            } else {
                let zorkmids = self.currency(loss);
                self.you(&format!("caused {loss} {zorkmids} worth of damage!"));
                self.anger_shopkeeper(shopkeeper);
            }
        }
    }

    /// What happens to free `object` as it lands at (`x`, `y`): whether it
    /// is gone.
    pub(super) fn floor_effects(&mut self, object: ObjectId, x: i16, y: i16) -> bool {
        self.floor_effects_with(object, x, y, "fall")
    }

    /// What happens to free `object` as it lands at (`x`, `y`), which messages
    /// call `verb`: whether it is gone. Without a verb, a boulder says nothing.
    /// C: do.c:flooreffects()
    pub(crate) fn floor_effects_with(
        &mut self,
        object: ObjectId,
        x: i16,
        y: i16,
        verb: &str,
    ) -> bool {
        // Erosion needs the spot; restored before returning.
        let saved = self.projectile_position;
        self.projectile_position = Coord { x, y };
        let gone = self.lands_on_floor(object, x, y, verb);
        self.projectile_position = saved;
        gone
    }

    /// C: do.c:flooreffects()
    fn lands_on_floor(&mut self, object: ObjectId, x: i16, y: i16, verb: &str) -> bool {
        let trap = self
            .trap_at(Coord { x, y })
            .map(|t| i32::from(self.level.traps[t].kind));
        let pit_or_hole = trap
            .is_some_and(|t| crate::dungeon::trap::is_pit(t) || crate::dungeon::trap::is_hole(t));
        let here = self.hero_at(x, y);
        let o = self.objects.get(object);
        let (kind, class, globby, blessed) = (o.kind, o.class, o.globby, o.blessed);
        let was_hero_s = o.inventory_letter != 0;
        if kind == BOULDER {
            if self.boulder_hits_pool(object, x, y, false) {
                return true;
            }
            if pit_or_hole {
                self.boulder_fills_trap(object, x, y, verb);
                return true;
            }
        }
        if self.is_lava(x, y) {
            return self.lava_damage(object, x, y);
        } else if self.is_pool(x, y) {
            let in_air = self.levitation() || self.flying();
            if (self.blind() || in_air) && !self.deaf() && here {
                if !self.underwater() {
                    if self.weight(object) > SPLASH_WEIGHT {
                        self.print_message("Splash!");
                    } else if in_air {
                        self.print_message("Plop!");
                    }
                }
                self.map_background(x, y, false);
                self.update_location(x, y);
            }
            return self.water_damage(object, false)
                == crate::object::erosion::ErosionOutcome::Destroyed;
        } else if here
            && let Some(trap) = self
                .trap_at(Coord { x, y })
                .filter(|&t| self.hero_teeters_at_pit(t) || self.hero_escaped_shaft(t))
        {
            let t = &self.level.traps[trap];
            if !crate::dungeon::trap::is_pit(i32::from(t.kind)) {
                return self.ship_object(object, x, y, false);
            }
            let whose = if t.made_by_hero { "your" } else { "the" };
            if self.blind() && !self.deaf() {
                let what = self.object_name(object);
                let what = self.the(&what);
                self.you_hear(&format!("{what} tumble downwards."));
            } else {
                let tumbles = self.the_object_with_verb(object, Some("tumble"));
                self.print_message(&format!("{tumbles} into {whose} pit."));
            }
        } else if globby {
            // Globby things like puddings might stick together.
            let mut glob = object;
            while let Some(other) = self.mergeable_object_near(glob, x, y, true) {
                self.report_globs_merging(glob, other);
                let merged = self.meld_globs(glob, other);
                if merged != glob {
                    return true;
                }
                glob = merged;
            }
        } else if self.action_context.monster_moving
            && self.terrain_at(x, y) == crate::dungeon::level::Terrain::Altar
            && self.vision.can_see_location(x, y)
        {
            self.altar_object(object);
        } else if class == POTION_CLASS
            && self.level.temperature > 0
            && matches!(
                self.terrain_at(x, y),
                crate::dungeon::level::Terrain::Room | crate::dungeon::level::Terrain::Corridor
            )
        {
            return self.potion_lands_on_hot_ground(object, x, y, kind, blessed, was_hero_s);
        }
        false
    }

    /// Boulder `boulder` fills the pit or hole at (`x`, `y`).
    /// C: do.c:flooreffects()
    fn boulder_fills_trap(&mut self, boulder: ObjectId, x: i16, y: i16, verb: &str) {
        let trap = self
            .trap_at(Coord { x, y })
            .expect("a pit or hole is there");
        let t = &self.level.traps[trap];
        let (kind, seen) = (i32::from(t.kind), t.seen);
        let here = self.hero_at(x, y);
        let monster = self.monster_at_position(x, y);
        let trapped = monster.filter(|&m| self.monsters.get(m).trapped);
        let hero_trapped = self.hero.trap_turns != 0 && here;
        let mut squished = false;
        if trapped.is_some() || hero_trapped {
            if !verb.is_empty() && (self.vision.can_see_location(x, y) || here) {
                let which = if self.blind() { "A" } else { "The" };
                let falls = crate::object::names::grammar::verb_tense(None, verb);
                let with = if monster.is_some() { "" } else { " with you" };
                self.print_message(&format!("{which} boulder {falls} into the pit{with}."));
            }
            if let Some(monster) = trapped {
                self.boulder_falls_on_monster(boulder, monster);
                if self.monsters.contains(monster) {
                    self.monsters.get_mut(monster).trapped = false;
                }
            } else if !self.has_property(PASSES_WALLS)
                && !self
                    .creature_type(crate::monster::traits::Creature::Hero)
                    .throws_rocks()
            {
                let damage = self.rng.roll(15);
                let damage = self.maybe_half_physical_damage(damage);
                self.lose_hit_points(
                    damage,
                    crate::end_of_game::Killer::Plain("squished under a boulder"),
                );
                squished = true;
            } else {
                self.free_hero_from_trap(true);
            }
        }
        if !squished && !verb.is_empty() {
            if self.blind() && here {
                self.you_hear("a CRASH! beneath you.");
            } else if !self.blind() && self.vision.can_see_location(x, y) {
                self.print_message_the(match kind {
                    TRAPDOOR if !seen => "boulder triggers and plugs a trap door.",
                    TRAPDOOR => "boulder plugs a trap door.",
                    HOLE => "boulder plugs a hole.",
                    _ => "boulder fills a pit.",
                });
            } else {
                self.you_hear(&format!("a boulder {verb}."));
            }
        }
        // The trap might have gone away with a monster's death.
        if let Some(trap) = self.trap_at(Coord { x, y }) {
            self.remove_floor_trap(trap);
            if self.hero.trap_turns != 0 && here {
                self.free_hero_from_trap(false);
            }
        }
        self.use_up_count(boulder, 1);
        self.bury_objects(x, y);
        self.update_location(x, y);
    }

    /// C: do.c:flooreffects(), for a monster trapped under boulder `boulder`
    fn boulder_falls_on_monster(&mut self, boulder: ObjectId, monster: MonsterId) {
        let t = self.monster_type_of(monster);
        if t.passes_walls() || t.throws_rocks() {
            return;
        }
        if !self.action_context.monster_moving {
            // The trapped target is a sitting duck.
            self.hero_hits_monster(
                monster,
                Some(boulder),
                crate::combat::hero_attack::BlowKind::Thrown,
                1,
            );
            return;
        }
        let damage =
            self.weapon_damage(boulder, crate::monster::traits::Creature::Monster(monster));
        let m = self.monsters.get_mut(monster);
        m.hit_points -= damage;
        if m.hit_points <= 0 {
            if self.can_spot_monster(monster) {
                let who = self.monster_name_upper(monster);
                let how = if t.nonliving() || self.monsters.get(monster).is_vampire_shapeshifter() {
                    "destroyed"
                } else {
                    "killed"
                };
                self.print_message(&format!("{who} is {how}!"));
            }
            self.monster_dies(monster);
        }
    }

    /// Boulder `boulder` goes into the water or lava at (`x`, `y`), if any,
    /// `pushed` by the hero or not: whether it did, and is gone.
    /// C: do.c:boulder_hits_pool()
    pub(crate) fn boulder_hits_pool(
        &mut self,
        boulder: ObjectId,
        x: i16,
        y: i16,
        pushed: bool,
    ) -> bool {
        let lava = self.is_lava(x, y);
        if !lava && !self.is_pool(x, y) {
            return false;
        }
        let place = self.water_body_name(x, y);
        let terrain = self.terrain_at(x, y);
        let chance = self.rng.below(10);
        let fills = if self.topology.is_named(self.hero.level, "water") {
            false
        } else if self.is_water_wall(x, y) {
            chance < 5
        } else if lava {
            chance == 0
        } else {
            chance != 0
        };
        if fills {
            let cell = self.level.cell_mut(Coord { x, y }).expect("on the map");
            if terrain == Terrain::DrawbridgeUp {
                use crate::dungeon::drawbridge::{DB_FLOOR, DB_UNDER};
                cell.door_flags &= !DB_UNDER; // Clear lava.
                cell.door_flags |= DB_FLOOR;
            } else {
                cell.terrain = Terrain::Room;
                cell.door_flags = 0;
                self.recalculate_block_point(x, y);
            }
            if let Some(monster) = self.monster_at_position(x, y)
                && self.monsters.get(monster).hit_points > 0
                && !self.monster_in_air(self.monsters.get(monster))
            {
                self.monster_dies(monster);
            }
            if let Some(trap) = self.trap_at(Coord { x, y }) {
                self.remove_floor_trap(trap);
            }
            self.bury_objects(x, y);
            self.update_location(x, y);
            if pushed {
                let what = self.object_name(boulder);
                let what = self.the(&what);
                if let Some(steed) = self.hero.steed {
                    let name = self.monster_name_your_upper(steed);
                    self.print_message(&format!("{name} pushes {what} into the {place}."));
                } else {
                    self.you(&format!("push {what} into the {place}."));
                }
                if self.flags.verbose && !self.blind() {
                    self.print_message("Now you can cross it!");
                }
            }
        }
        if !fills || !pushed {
            let seen = if pushed {
                !self.blind()
            } else {
                self.vision.can_see_location(x, y)
            };
            if !self.hero.underwater {
                if seen {
                    // Only now, as naming the boulder is to have seen it.
                    let what = self.object_name(boulder);
                    let what = self.the(&what);
                    let how = if fills { "fills" } else { "falls into" };
                    self.print_message(&format!(
                        "There is a large splash as {what} {how} the {place}."
                    ));
                } else if !self.deaf() {
                    let how = if lava { " sizzling" } else { "" };
                    self.you_hear(&format!("a{how} splash."));
                }
                self.wake_monsters_near(x, y, 40);
            }
            let hero = self.hero.position;
            if fills && self.hero.underwater && hero == (Coord { x, y }) {
                self.hero.underwater = false;
                self.redraw_screen();
                self.vision.full_recalc = true;
                self.you("find yourself on dry land again!");
            } else if lava && (x - hero.x).abs() <= 1 && (y - hero.y).abs() <= 1 {
                let resists = self.resists_fire(crate::monster::traits::Creature::Hero);
                let lava = self.hallucination_liquid("lava");
                let end = if resists { '.' } else { '!' };
                self.you(&format!("are hit by molten {lava}{end}"));
                self.burn_away_slime();
                let damage = self.rng.dice(if resists { 1 } else { 3 }, 6);
                let damage = self.maybe_half_physical_damage(damage);
                self.lose_hit_points(damage, crate::end_of_game::Killer::By("molten lava"));
            } else if !fills
                && self.flags.verbose
                && if pushed {
                    !self.blind()
                } else {
                    self.vision.can_see_location(x, y) // The splash may change that.
                }
            {
                self.print_message("It sinks without a trace!");
            }
        }
        // The boulder is now gone.
        if pushed {
            let quantity = self.objects.get(boulder).quantity;
            self.use_up_count(boulder, quantity);
        } else {
            self.delete_object(boulder, None);
        }
        true
    }

    /// Potions are sometimes destroyed when landing on very hot ground.
    /// C: do.c:flooreffects()
    fn potion_lands_on_hot_ground(
        &mut self,
        object: ObjectId,
        x: i16,
        y: i16,
        kind: i16,
        blessed: bool,
        was_hero_s: bool,
    ) -> bool {
        let seen = self.vision.can_see_location(x, y);
        let plural = self.is_plural(object);
        if seen {
            let heats = self.the_object_with_verb(object, Some("heat"));
            let hits = if plural { "they hit" } else { "it hits" };
            self.print_message(&format!("{heats} up as {hits} the hot ground."));
        }
        // The odds are adjusted by Luck if the hero has handled it.
        let mut survival = if blessed { 70 } else { 50 };
        if was_hero_s {
            survival += self.luck() * 2;
        }
        if kind == POT_OIL {
            survival = 100; // Its boiling point is higher than that of water.
        }
        if self.object_resists(object, survival, 100) {
            return false;
        }
        if seen {
            self.print_message(if plural {
                "They shatter from the heat!"
            } else {
                "It shatters from the heat!"
            });
        } else {
            self.you_hear("a shattering noise.");
        }
        self.break_object(object, x, y, Breaker::Other);
        true
    }

    /// Merges `glob` with those like it next to it; what it became.
    /// C: mon.c:make_corpse()
    /// C: mkobj.c:obj_nexto()
    pub(crate) fn merge_globs_nearby(&mut self, glob: ObjectId) -> ObjectId {
        let mut glob = glob;
        loop {
            let o = self.objects.get(glob);
            let (x, y) = (o.x, o.y);
            let Some(other) = self.mergeable_object_near(glob, x, y, true) else {
                return glob;
            };
            self.report_globs_merging(glob, other);
            glob = self.meld_globs(glob, other);
        }
    }

    /// Something on the floor at (`x`, `y`), or around it if `around`, that
    /// `object` can merge with.
    /// C: mkobj.c:obj_nexto_xy()
    fn mergeable_object_near(
        &mut self,
        object: ObjectId,
        x: i16,
        y: i16,
        around: bool,
    ) -> Option<ObjectId> {
        // Check under our "feet" first.
        let kind = self.objects.get(object).kind;
        let here = self.level.objects_at[crate::dungeon::level::cell_index(x, y)];
        let found = self.objects.next_here_chain(here).into_iter().find(|&o| {
            o != object && self.objects.get(o).kind == kind && self.mergeable(o, object)
        });
        if found.is_some() || !around {
            return found;
        }
        // Search in a random order.
        let dx: i16 = if self.rng.below(2) != 0 { -1 } else { 1 };
        let dy: i16 = if self.rng.below(2) != 0 { -1 } else { 1 };
        for i in 0..3 {
            for j in 0..3 {
                let (from_x, from_y) = (x - dx + i * dx, y - dy + j * dy);
                if crate::dungeon::teleport::is_on_map(from_x, from_y)
                    && (from_x, from_y) != (x, y)
                    && let Some(found) = self.mergeable_object_near(object, from_x, from_y, false)
                {
                    return Some(found);
                }
            }
        }
        None
    }

    /// Globs `one` and `other` are about to merge.
    /// C: mkobj.c:pudding_merge_message()
    pub(crate) fn report_globs_merging(&mut self, one: ObjectId, other: ObjectId) {
        let hero = self.hero.position;
        let (a, b) = (self.objects.get(one), self.objects.get(other));
        let kind = a.kind;
        let visible =
            self.vision.can_see_location(a.x, a.y) || self.vision.can_see_location(b.x, b.y);
        let on_floor =
            a.location == crate::object::OBJ_FLOOR || b.location == crate::object::OBJ_FLOOR;
        let in_pack =
            a.location == crate::object::OBJ_INVENT || b.location == crate::object::OBJ_INVENT;
        let adjacent = (a.x, a.y) != (hero.x, hero.y) && (b.x, b.y) != (hero.x, hero.y);
        // The player will know something happened inside his own inventory.
        if !((!self.blind() && visible) || in_pack) {
            self.you_hear("a faint sloshing sound.");
        } else if self.hallucination() {
            if on_floor {
                self.you_see("parts of the floor melting!");
            } else if in_pack {
                self.your("pack reaches out and grabs something!");
            }
        } else if on_floor || in_pack {
            let near = if on_floor && adjacent {
                "adjacent "
            } else {
                ""
            };
            let what = self.object_type_name(kind);
            let what = crate::object::names::grammar::make_plural(what.as_bytes());
            let what = String::from_utf8_lossy(&what).into_owned();
            let place = if in_pack { " inside your pack" } else { "" };
            self.print_message(&format!("The {near}{what} coalesce{place}."));
        }
    }

    /// The lighter of globs `one` and `other` melds into the heavier; which
    /// that is.
    /// C: mkobj.c:obj_meld()
    fn meld_globs(&mut self, one: ObjectId, other: ObjectId) -> ObjectId {
        let (a, b) = (self.objects.get(one), self.objects.get(other));
        let dropped =
            b.location == crate::object::OBJ_FLOOR && a.location == crate::object::OBJ_FREE;
        let (a_weight, b_weight) = (a.weight, b.weight);
        let first_stays =
            !dropped && (a_weight > b_weight || (a_weight == b_weight && self.rng.below(2) != 0));
        let (stays, goes) = if first_stays {
            (one, other)
        } else {
            (other, one)
        };
        let g = self.objects.get(goes);
        let place = (g.location == crate::object::OBJ_FLOOR && g.x != 0).then_some((g.x, g.y));
        self.absorb_glob(stays, goes);
        if let Some((x, y)) = place {
            if self.vision.can_see_location(x, y) {
                self.update_location(x, y);
            }
            // A monster might be hiding under the glob that went away.
            self.maybe_unhide_at(x, y);
        }
        stays
    }

    /// `stays` absorbs `goes`, which is gone.
    /// C: mkobj.c:obj_absorb()
    pub(crate) fn absorb_glob(&mut self, stays: ObjectId, goes: ObjectId) {
        let moves = self.moves;
        let g = self.objects.get(goes).clone();
        let s = self.objects.get_mut(stays);
        if s.buc_known != g.buc_known {
            s.buc_known = false;
        }
        if s.erosion_proof_known != g.erosion_proof_known {
            s.erosion_proof_known = false;
        }
        if s.greased != g.greased {
            s.greased = false;
        }
        if s.erosion != 0 || g.erosion != 0 {
            s.erosion = 1; // Rotten.
        }
        let eaten_or = |eaten: u32, weight: u32| i64::from(if eaten != 0 { eaten } else { weight });
        let one = eaten_or(s.nutrition_left, s.weight);
        let two = eaten_or(g.nutrition_left, g.weight);
        // Averaging the relative ages is less likely to overflow.
        let age = ((moves - s.age) * one + (moves - g.age) * two) / (one + two);
        s.age = moves - age;
        s.weight += two as u32;
        if s.nutrition_left != 0 || g.nutrition_left != 0 {
            s.nutrition_left = (one + two) as _;
        }
        s.quantity = 1;
        if s.globby && g.globby {
            // Average the two globs' shrink timers.
            let mut left = |object| match self
                .stop_timer(crate::timer::SHRINK_GLOB, TimerArg::Object(object))
            {
                0 => 25,
                turns => turns,
            };
            let turns = (left(stays) + left(goes) + 1) / 2;
            self.start_glob_timeout(stays, turns);
        }
        self.extract_object(goes);
        self.free_object(goes);
    }

    /// Disturbs the zombies buried near where heavy `object` landed.
    /// C: hack.c:impact_disturbs_zombies()
    /// C: hack.c:disturb_buried_zombies()
    pub(crate) fn impact_disturbs_zombies(&mut self, object: ObjectId, violent: bool) {
        let o = self.objects.get(object);
        let class = &self.object_types.types[o.kind as usize];
        // C is_flimsy()
        let flimsy = class.material <= LEATHER || o.kind == RUBBER_HOSE;
        if o.weight < if violent { 10 } else { 100 } || flimsy {
            return;
        }
        let (x, y) = (o.x, o.y);
        for z in self.objects.object_chain(self.level.buried_objects) {
            let b = self.objects.get(z);
            let near = (b.x - x).abs() <= 1 && (b.y - y).abs() <= 1;
            if !(b.kind == CORPSE && b.timer_count != 0 && near) {
                continue;
            }
            let arg = TimerArg::Object(z);
            if self.peek_timer(ZOMBIFY_MON, arg) > 0 {
                let t = self.stop_timer(ZOMBIFY_MON, arg);
                self.start_timer((t * 2 / 3).max(1), TIMER_OBJECT, ZOMBIFY_MON, arg);
            }
        }
    }

    /// Shows the hero the curse state of `object`, dropped on an altar.
    /// C: do.c:doaltarobj()
    pub(crate) fn altar_object(&mut self, object: ObjectId) {
        if self.blind() {
            return;
        }
        if self.objects.get(object).class != COIN_CLASS {
            if !self.action_context.monster_moving && self.first_breach(|c| &mut c.gnostic) {
                let what = self.full_object_name(object);
                let text = format!("eschewed atheism, by dropping {what} on an altar");
                self.live_log(crate::command::chronicle::LOG_CONDUCT, &text);
            }
        } else {
            let o = self.objects.get_mut(object);
            o.blessed = false;
            o.cursed = false;
        }
        let o = self.objects.get(object);
        let (blessed, cursed, coins) = (o.blessed, o.cursed, o.class == COIN_CLASS);
        if blessed || cursed {
            let color = self.hallucination_color(Some(if blessed { "amber" } else { "black" }));
            let color = crate::object::names::grammar::an(color);
            let name = self.full_object_name(object);
            let hit = self.object_tense(object, "hit");
            self.there(&format!("is {color} flash as {name} {hit} the altar."));
            if !self.hallucination() {
                self.objects.get_mut(object).buc_known = true;
            }
        } else {
            let name = self.full_object_name_capitalized(object);
            let land = self.object_tense(object, "land");
            self.print_message(&format!("{name} {land} on the altar."));
            if !coins {
                self.objects.get_mut(object).buc_known = true;
            }
        }
    }

    /// The `D` command.
    /// C: do.c:doddrop()
    pub(crate) fn multi_drop_command(&mut self) -> i32 {
        if self.inventory.is_none() {
            self.you("have nothing to drop.");
            return ECMD_OK;
        }
        self.loop_state.menu_classes.add(0);
        if self.hero.shops[0] != 0 {
            self.set_sell_mode(SellMode::Deliberate);
        }
        let choice = if self.flags.menu_style == MENU_TRADITIONAL {
            match self.act_on_classes(Task::Drop, 0, false) {
                ClassChoice::Menu { everything } => Some(everything),
                // Upstream bug UB-097 (docs/upstream-bugs.md): bug-compatible
                // with C, which takes the number of objects for flags, so that
                // dropping an even number takes no time.
                ClassChoice::Done(count) | ClassChoice::Finished(count) => {
                    return self.finish_multi_drop(count);
                }
            }
        } else {
            None
        };
        let result = self.menu_drop(choice);
        self.finish_multi_drop(result)
    }

    /// C: do.c:doddrop()
    fn finish_multi_drop(&mut self, result: i32) -> i32 {
        if self.hero.shops[0] != 0 {
            self.set_sell_mode(SellMode::Normal);
        }
        if result != 0 {
            self.reset_occupations();
        }
        result
    }

    /// Drops `count` (all if 0) of `object`.
    /// C: do.c:menudrop_split()
    fn menu_drop_split(&mut self, object: ObjectId, count: i64) -> i32 {
        let mut object = object;
        if count != 0 && count < self.objects.get(object).quantity && !self.welded(object) {
            let o = self.objects.get_mut(object);
            if o.kind == LOADSTONE && o.cursed {
                // For canletgo()'s message.
                o.corpse_species = count as i32;
            } else {
                object = self.split_object(object, count);
            }
        }
        self.drop_object(object)
    }

    /// Drops things chosen with menus: for an `earlier` choice of everything or
    /// of classes, or else one asked for here.
    /// C: do.c:menu_drop()
    /// C: pickup.c:allow_all()
    /// C: pickup.c:count_justpicked()
    /// C: pickup.c:find_justpicked()
    fn menu_drop(&mut self, earlier: Option<bool>) -> i32 {
        let mut all_categories = earlier.unwrap_or(self.flags.menu_style == MENU_PARTIAL);
        let mut picks = Vec::new();
        if earlier.is_none() && self.flags.menu_style == MENU_COMBINATION {
            match self.act_on_classes(Task::Drop, 0, true) {
                ClassChoice::Menu { everything } => all_categories = everything,
                ClassChoice::Finished(count) => {
                    return if count != 0 { ECMD_TIME } else { ECMD_OK };
                }
                ClassChoice::Done(_) => {}
            }
        }
        let asks_for_classes = earlier.is_none() && self.flags.menu_style == MENU_FULL;
        let flags = CategoryFlags {
            all_types: true,
            choose_all: true,
            buc_types: true,
            just_picked: true,
            include_venom: true,
            ..CategoryFlags::default()
        };
        if asks_for_classes {
            picks =
                self.query_category("Drop what type of items?", self.inventory, flags, PICK_ANY);
            if picks.is_empty() {
                return ECMD_OK;
            }
        }
        let mut drop_everything = false;
        let mut auto_pick = false;
        let mut picked_before = None;
        for (id, count) in picks {
            if id == ALL_TYPES_SELECTED {
                all_categories = true;
            } else if id == i32::from(b'A') {
                drop_everything = true;
                auto_pick = true;
            } else {
                if id == i32::from(b'P') {
                    picked_before = Some(count.max(0));
                }
                self.loop_state.menu_classes.add(id);
                drop_everything = false;
            }
        }
        let invent = self.objects.object_chain(self.inventory);
        let just: Vec<ObjectId> = invent
            .iter()
            .copied()
            .filter(|&o| self.objects.get(o).previously_picked_up)
            .collect();
        let mut n_dropped = 0;
        if auto_pick {
            self.bypass_object_list(self.inventory, false);
            while let Some(object) = self.next_unbypassed_object(self.inventory) {
                if drop_everything || all_categories || self.allow_category(object) {
                    n_dropped += self.drop_object(object) & ECMD_TIME;
                }
            }
            self.bypass_object_list(self.inventory, false);
        } else if let (Some(quantity), [only]) = (picked_before, &just[..]) {
            n_dropped += self.menu_drop_split(*only, quantity) & ECMD_TIME;
        } else {
            let mut allowed = Vec::new();
            for object in invent {
                if all_categories || self.allow_category(object) {
                    allowed.push(object);
                }
            }
            let flags = ObjectListFlags {
                use_inventory_letters: true,
                in_inventory_order: true,
                include_venom: true,
                ..ObjectListFlags::default()
            };
            let picks = self
                .query_object_list("What would you like to drop?", &allowed, flags, PICK_ANY)
                .unwrap_or_default();
            if !picks.is_empty() {
                // What is still in the inventory, and was there before.
                self.bypass_object_list(self.inventory, true);
                for (object, count) in picks {
                    let still = self.objects.object_chain(self.inventory).contains(&object)
                        && self.objects.get(object).bypass;
                    if still {
                        n_dropped += self.menu_drop_split(object, count) & ECMD_TIME;
                    }
                }
                self.bypass_object_list(self.inventory, false);
            }
        }
        if n_dropped != 0 { ECMD_TIME } else { ECMD_OK }
    }

    /// Marks `object` as already dealt with.
    /// C: worn.c:bypass_obj()
    pub(crate) fn bypass_object(&mut self, object: ObjectId) {
        self.objects.get_mut(object).bypass = true;
        self.action_context.bypasses = true;
    }

    /// Marks the objects from `head` as already dealt with, or not.
    /// C: worn.c:bypass_objlist()
    pub(crate) fn bypass_object_list(&mut self, head: Option<ObjectId>, on: bool) {
        if on && head.is_some() {
            self.action_context.bypasses = true;
        }
        for object in self.objects.object_chain(head) {
            self.objects.get_mut(object).bypass = on;
        }
    }

    /// The next object from `head` not dealt with yet, which is now
    /// marked.
    /// C: worn.c:nxt_unbypassed_obj()
    /// C: worn.c:bypass_obj()
    pub(crate) fn next_unbypassed_object(&mut self, head: Option<ObjectId>) -> Option<ObjectId> {
        let object = self
            .objects
            .object_chain(head)
            .into_iter()
            .find(|&o| !self.objects.get(o).bypass)?;
        self.objects.get_mut(object).bypass = true;
        self.action_context.bypasses = true;
        Some(object)
    }

    // dokick.c: things falling to another level.

    /// Where what is dropped at (`x`, `y`) falls to.
    /// C: dokick.c:down_gate()
    /// C: dokick.c:drop_to()
    pub(crate) fn down_gate(&self, x: i16, y: i16) -> Option<Fall> {
        let hero_level = self.hero.level;
        // This matches the player restriction in go_to_level().
        if self.topology.is_named(hero_level, "x-strt") && !self.may_go_on_quest() {
            return None;
        }
        if let Some(i) = self.stairway_at(x, y) {
            let stairway = &self.level.stairs[i];
            if stairway.up {
                return None;
            }
            let to = stairway.destination;
            // C has no destination on level 0 of a dungeon.
            if to.level == 0 {
                return None;
            }
            return Some(if stairway.is_ladder {
                Fall {
                    how: MIGR_LADDER_UP,
                    to,
                    gate: "down the ladder",
                }
            } else {
                Fall {
                    how: if to.dungeon == hero_level.dungeon {
                        MIGR_STAIRS_UP
                    } else {
                        MIGR_SSTAIRS
                    },
                    to,
                    gate: "down the stairs",
                }
            });
        }
        // A hole will always be flagged as seen; a trap door might or might not.
        let trap = &self.level.traps[self.trap_at(Coord { x, y })?];
        if trap.seen && crate::dungeon::trap::is_hole(i32::from(trap.kind)) {
            // Things fall one level, however deep the shaft is for the hero.
            let topology = &self.topology;
            let to = if topology.is_named(hero_level, "castle") {
                topology.named_level("valley")?
            } else if topology.in_endgame(hero_level) || topology.is_bottom_level(hero_level) {
                return None;
            } else {
                LevelAddress {
                    level: hero_level.level + 1,
                    ..hero_level
                }
            };
            return Some(Fall {
                how: MIGR_RANDOM,
                to,
                gate: if i32::from(trap.kind) == TRAPDOOR {
                    "through the trap door"
                } else {
                    "through the hole"
                },
            });
        }
        None
    }

    /// Lets free `object` fall down the stairs at (`x`, `y`), from a shop's
    /// floor if `from_shop_floor`: whether it went.
    /// C: dokick.c:ship_object()
    pub(crate) fn ship_object(
        &mut self,
        object: ObjectId,
        x: i16,
        y: i16,
        from_shop_floor: bool,
    ) -> bool {
        let Some(fall) = self.down_gate(x, y) else {
            return false;
        };
        let ball_or_chain = Some(object) == self.worn.ball || Some(object) == self.worn.chain;
        let no_drop = ball_or_chain || (fall.how != MIGR_LADDER_UP && self.rng.below(3) != 0);
        let mut chain_there = false;
        let mut n = 0;
        let here = self.level.objects_at[crate::dungeon::level::cell_index(x, y)];
        for o in self.objects.next_here_chain(here) {
            if Some(o) == self.worn.chain {
                chain_there = true;
            } else if o != object {
                n += self.objects.get(o).quantity;
            }
        }
        let impact = n != 0;
        // Boulders never fall through trap doors, but they might knock other
        // things down before plugging the hole.
        if self.objects.get(object).kind == BOULDER
            && self
                .trap_at(Coord { x, y })
                .is_some_and(|t| crate::dungeon::trap::is_hole(i32::from(self.level.traps[t].kind)))
        {
            if impact {
                self.impact_drop(Some(object), x, y, None);
            }
            return false; // The caller finishes the drop.
        }
        if self.vision.can_see_location(x, y) {
            self.object_transit_message(object, no_drop, chain_there, n, fall.gate);
        }
        if no_drop {
            if impact {
                self.impact_drop(Some(object), x, y, None);
                self.maybe_unhide_at(x, y);
            }
            return false;
        }
        let unpaid = self.is_unpaid(object);
        if unpaid || from_shop_floor {
            let hero = self.hero.position;
            if unpaid {
                self.steal_from_shop(object, hero.x, hero.y, true, false);
            } else {
                let o = self.objects.get(object);
                let (from_x, from_y) = (o.x, o.y);
                let room = self.shop_room_at(from_x, from_y);
                let peaceful =
                    self.is_costly_spot(hero.x, hero.y) && self.hero.rooms.contains(&room);
                self.steal_from_shop(object, from_x, from_y, peaceful, false);
            }
            if self.objects.get(object).contents.is_some() {
                self.picked_container(object);
            }
            let o = self.objects.get_mut(object);
            if o.class != COIN_CLASS {
                o.no_charge = false;
            }
        }
        let o = self.objects.get(object);
        let (object_type, worn) = (o.kind, o.worn_mask);
        assert!(worn == 0, "things are taken off before they fall");
        if self.break_test(object) {
            let o = self.objects.get(object);
            let glass = self.object_types.types[object_type as usize].material == GLASS;
            let result = if glass || object_type == EXPENSIVE_CAMERA {
                if object_type == MIRROR {
                    self.change_luck(-2);
                }
                "crash"
            } else {
                // Eggs the hero laid.
                if object_type == EGG && o.special != 0 && o.corpse_species >= 0 {
                    let n = o.quantity.min(5) as i8;
                    self.change_luck(-n);
                }
                "splat"
            };
            self.you_hear(&format!("a muffled {result}."));
            self.delete_object(object, None);
            return true;
        }
        self.migrate_object(object, &fall);
        if impact {
            self.impact_drop(Some(object), x, y, None);
            self.update_location(x, y);
        }
        true
    }

    /// Sends free `object` on its way to another level.
    fn migrate_object(&mut self, object: ObjectId, fall: &Fall) {
        self.add_to_migration(object);
        let o = self.objects.get_mut(object);
        o.x = fall.to.dungeon;
        o.y = fall.to.level;
        o.worn_mask = fall.how;
        if o.kind == BOULDER {
            o.trapped = false;
        }
    }

    /// Tells of `object` going down through `gate`, or not (`no_drop`),
    /// hitting `count` things.
    /// C: dokick.c:otransit_msg()
    fn object_transit_message(
        &mut self,
        object: ObjectId,
        no_drop: bool,
        chain_there: bool,
        count: i64,
        gate: &str,
    ) {
        let name = if self.objects.get(object).kind == CORPSE {
            let mut name = self
                .corpse_name(object, None, crate::object::names::formatting::CXN_PFX_THE)
                .into_bytes();
            crate::support::util::capitalize_first(&mut name);
            String::from_utf8_lossy(&name).into_owned()
        } else {
            self.the_object_with_verb(object, None)
        };
        let fall = self.object_tense(object, "fall");
        if count != 0 || chain_there {
            let what = if count != 0 {
                let hit = self.object_tense(object, "hit");
                let objects = if count == 1 {
                    "another object"
                } else {
                    "other objects"
                };
                format!("{hit} {objects}")
            } else {
                format!("{} your chain", self.object_tense(object, "rattle"))
            };
            let end = if no_drop {
                ".".to_owned()
            } else {
                format!(" and {fall} {gate}.")
            };
            self.print_message(&format!("{name} {what}{end}"));
        } else if !no_drop {
            self.print_message(&format!("{name} {fall} {gate}."));
        }
    }

    /// Knocks some of the objects at (`x`, `y`) down the stairs there,
    /// as `missile` hits them, or through the hole there. They land next to
    /// the hero, on level `with_hero_to` of the dungeon, if that is given.
    /// C: dokick.c:impact_drop()
    pub(crate) fn impact_drop(
        &mut self,
        missile: Option<ObjectId>,
        x: i16,
        y: i16,
        with_hero_to: Option<i16>,
    ) {
        let head = self.level.objects_at[crate::dungeon::level::cell_index(x, y)];
        let Some(mut fall) = head.and_then(|_| self.down_gate(x, y)) else {
            return;
        };
        if let Some(level) = with_hero_to {
            fall.how = MIGR_WITH_HERO;
            fall.to.level = level;
        }
        // What the shopkeeper is owed before the goods are taken.
        let costly = self.is_costly_spot(x, y);
        let shopkeeper = self
            .shopkeeper_of(self.shop_room_at(x, y))
            .filter(|_| costly);
        let before = shopkeeper.map(|s| {
            let shop = self.shop_of(s);
            (shop.debit, shop.robbed, !self.monsters.get(s).peaceful)
        });
        let mut price = 0;
        let is_rock = missile.is_some_and(|m| self.objects.get(m).kind == ROCK);
        let (mut object_count, mut dropped_count) = (0, 0);
        for object in self.objects.next_here_chain(head) {
            if Some(object) == missile {
                continue;
            }
            let o = self.objects.get(object);
            let (quantity, boulder) = (o.quantity, o.kind == BOULDER);
            object_count += quantity;
            if Some(object) == self.worn.ball || Some(object) == self.worn.chain {
                continue;
            }
            if (is_rock && boulder) || self.rng.below(if boulder { 30 } else { 3 }) != 0 {
                continue;
            }
            self.extract_object(object);
            if costly {
                let hero = self.hero.position;
                let in_shop = self.is_costly_spot(hero.x, hero.y)
                    && self.hero.rooms.contains(&self.shop_room_at(x, y));
                price += self.steal_from_shop(object, x, y, in_shop, true);
                if self.objects.get(object).contents.is_some() {
                    self.picked_container(object);
                }
                let o = self.objects.get_mut(object);
                if o.class != COIN_CLASS {
                    o.no_charge = false;
                }
            }
            self.migrate_object(object, &fall);
            dropped_count += quantity;
        }
        if dropped_count != 0 && self.vision.can_see_location(x, y) {
            let gate = fall.gate;
            let what = if dropped_count == 1 {
                "object falls"
            } else {
                "objects fall"
            };
            let all = object_count == dropped_count;
            let line = match (missile, dropped_count) {
                (Some(_), _) => {
                    let other = match (all, dropped_count) {
                        (true, _) => "the ",
                        (_, 1) => "an",
                        _ => "",
                    };
                    format!("From the impact, {other}other {what}.")
                }
                (None, 1) if all => format!("The adjacent {what} {gate}."),
                (None, _) if all => format!("All the adjacent {what} {gate}."),
                (None, 1) => format!("One of the adjacent objects falls {gate}."),
                (None, _) => format!("Some of the adjacent {what} {gate}."),
            };
            self.print_message(&line);
        }
        if let (Some(shopkeeper), Some(before)) = (shopkeeper, before)
            && price != 0
        {
            self.charge_for_fallen_goods(shopkeeper, price, before);
        }
    }

    /// Goods worth `price` have fallen out of the shop of `shopkeeper`, whose
    /// debit, robbery and anger were `before`.
    /// C: dokick.c:impact_drop()
    fn charge_for_fallen_goods(
        &mut self,
        shopkeeper: MonsterId,
        price: i64,
        before: (i64, i64, bool),
    ) {
        let (debit, robbed, angry) = before;
        if self.shop_of(shopkeeper).robbed > robbed {
            let zorkmids = self.currency(price);
            self.you(&format!("removed {price} {zorkmids} worth of goods!"));
            let m = self.monsters.get(shopkeeper);
            if self.vision.can_see_location(m.x, m.y) {
                let player = self.player_name.clone();
                if self.shop_of(shopkeeper).customer.is_empty() {
                    self.shop_of_mut(shopkeeper).customer.clone_from(&player);
                }
                if angry {
                    let name = self.shopkeeper_name_upper(shopkeeper);
                    self.print_message(&format!("{name} is infuriated!"));
                } else {
                    self.print_message(&format!("\"{player}, you are a thief!\""));
                }
            } else {
                self.you_hear("a scream, \"Thief!\"");
            }
            self.shopkeeper_pursues(shopkeeper);
            self.anger_guards(false);
            return;
        }
        let owed = self.shop_of(shopkeeper).debit - debit;
        if owed > 0 {
            let (name, zorkmids) =
                self.in_call_order(|g| g.shopkeeper_name(shopkeeper), |g| g.currency(owed));
            self.you(&format!("owe {name} {owed} {zorkmids} for goods lost."));
        }
    }

    /// Delivers the objects migrating to this level, or with `near_hero`
    /// those that fell with the hero.
    /// C: dokick.c:obj_delivery()
    /// C: dothrow.c:breaks()
    pub(crate) fn deliver_objects(&mut self, near_hero: bool) {
        let hero_level = self.hero.level;
        for object in self.objects.object_chain(self.migrating_objects) {
            let o = self.objects.get(object);
            if o.x != hero_level.dungeon || o.y != hero_level.level {
                continue;
            }
            let destination = o.worn_mask & 0x7fff;
            if destination & MIGR_TO_SPECIES != 0 {
                continue;
            }
            let no_breaking = destination & MIGR_NOBREAK != 0;
            let how = destination & !(MIGR_NOBREAK | MIGR_NOSCATTER);
            // Bug-compatible with C (UB-025): the two calls have each
            // other's objects.
            if near_hero == (how == MIGR_WITH_HERO) {
                continue;
            }
            let from = LevelAddress {
                dungeon: o.migrating_from_dungeon,
                level: o.migrating_from_level,
            };
            self.extract_object(object);
            let o = self.objects.get_mut(object);
            o.worn_mask = 0;
            o.migrating_from_dungeon = 0;
            o.migrating_from_level = 0;
            let spot = match how {
                MIGR_LADDER_UP | MIGR_STAIRS_UP | MIGR_SSTAIRS => self
                    .stairway_find_from(from, how == MIGR_LADDER_UP)
                    .map(|i| self.level.stairs[i].position),
                MIGR_WITH_HERO => Some(self.hero.position),
                _ => None,
            };
            let Some(Coord { x, y }) = spot else {
                // A random place; there is no current one to update.
                let o = self.objects.get_mut(object);
                (o.x, o.y) = (0, 0);
                if self.relocate_object(object) && !no_breaking && self.break_test(object) {
                    self.destroy_object(object); // It broke before the hero came.
                }
                continue;
            };
            self.place_object(object, x, y);
            let terrain = self.level.cell(Coord { x, y }).expect("on the map").terrain;
            let soft = matches!(terrain, Terrain::Air | Terrain::Cloud)
                || (Terrain::Pool..=Terrain::Water).contains(&terrain);
            if !no_breaking && !soft {
                if how == MIGR_WITH_HERO {
                    if self.break_test(object) {
                        let seen = !self.blind() && self.vision.can_see_location(x, y);
                        self.break_message(object, seen);
                        if self.break_object(object, x, y, Breaker::Other) {
                            continue;
                        }
                    }
                } else if self.break_test(object) {
                    // It broke before the hero came.
                    self.destroy_object(object);
                    continue;
                }
            }
            self.stack_object(object);
            // Bug-compatible with C (UB-026): nothing scatters, since
            // every `how` with a spot shares a bit with MIGR_WITH_HERO,
            // which C tests instead of MIGR_NOSCATTER.
            assert!(how & MIGR_WITH_HERO != 0);
            self.update_location(x, y);
        }
    }

    /// Destroys `object`.
    /// C: invent.c:delobj()
    /// C: invent.c:delobj_core()
    pub(crate) fn destroy_object(&mut self, object: ObjectId) {
        if self.object_resists(object, 0, 0) {
            self.objects.get_mut(object).in_use = false;
            return;
        }
        let o = self.objects.get(object);
        let (on_floor, x, y) = (o.location == crate::object::OBJ_FLOOR, o.x, o.y);
        self.extract_object(object);
        if on_floor {
            self.maybe_unhide_at(x, y);
            self.update_location(x, y);
        }
        self.delete_object(object, None);
    }

    /// The hero in a shop has thrown `object` to (`x`, `y`), or it has `broken`
    /// there: they may have to pay, or can sell it.
    /// C: dothrow.c:check_shop_obj()
    pub(crate) fn check_shop_object(&mut self, object: ObjectId, x: i16, y: i16, broken: bool) {
        let shop = self.hero.shops[0];
        let Some(shopkeeper) = self.shopkeeper_of(shop) else {
            return;
        };
        let costly = self.is_costly_spot(x, y);
        let room = self.shop_room_at(x, y);
        if broken || !costly || room != shop {
            // Thrown out of a shop or into a different shop.
            if self.is_unpaid(object) {
                let hero = self.hero.position;
                let peaceful = self.monsters.get(shopkeeper).peaceful;
                self.steal_from_shop(object, hero.x, hero.y, peaceful, false);
            }
            if broken {
                self.objects.get_mut(object).no_charge = true;
            }
        } else if self.is_unpaid(object) {
            let gold = if self.objects.get(object).contents.is_some() {
                self.contained_gold(object, true)
            } else {
                0
            };
            self.take_off_bill(object, shopkeeper);
            if gold > 0 {
                self.donate_gold(gold, shopkeeper, true);
            }
        } else {
            let m = self.monsters.get(shopkeeper);
            if (m.x, m.y) != (x, y) {
                self.sell_object(object, x, y);
            }
        }
    }

    /// The hero broke `object` at (`x`, `y`), perhaps a shop's.
    /// C: dothrow.c:breakobj()
    fn pay_for_breakage(&mut self, object: ObjectId, x: i16, y: i16) {
        let o = self.objects.get(object);
        if o.no_charge || !self.is_costly_spot(x, y) {
            return;
        }
        // It is assumed that the obj is a floor-object.
        let room = self.shop_room_at(x, y);
        let Some(shopkeeper) = self.shopkeeper_of(room) else {
            return;
        };
        // Base shk actions on her peacefulness at start of this turn, so that
        // "simultaneous" multiple breakage isn't drastically worse than single
        // breakage.
        let now = self.loop_state.hero_sequence;
        let peaceful = !self.is_angry(shopkeeper);
        let shop = self.shop_of_mut(shopkeeper);
        let first = shop.break_turn != now;
        if first {
            shop.peaceful_at_break = peaceful;
        }
        let peaceful = shop.peaceful_at_break;
        let loss = self.steal_from_shop(object, x, y, peaceful, false);
        let hero = self.hero.position;
        if loss > 0 && first && (room != self.hero.shops[0] || !self.inside_shop(hero.x, hero.y)) {
            self.anger_shopkeeper(shopkeeper);
        }
        self.shop_of_mut(shopkeeper).break_turn = now;
    }
}

impl Game {
    /// Tells of arriving on another level, if that has been put off.
    /// C: do.c:maybe_lvltport_feedback()
    pub(crate) fn report_materializing(&mut self) {
        if let Some(message) = self
            .loop_state
            .deferred_post_message
            .take_if(|m| m.starts_with("You materialize"))
        {
            self.print_message(&message);
        }
    }
}

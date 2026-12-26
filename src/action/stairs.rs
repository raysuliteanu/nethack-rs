// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from do.c, botl.c, dungeon.c, fountain.c,
// hack.c, mon.c, questpgr.c and stairs.c. The Git history records each change
// and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Michael Allison, 2006.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright Scott R. Turner, srt@ucla, 10/27/86
// Copyright 1991, M. Stephenson
// Copyright (c) 2024 by Pasi Kallinen
// NetHack may be freely redistributed.  See license for details.

//! Going up and down stairs and changing level (`do.c`).
//!
//! C: do.c
//! C: botl.c
//! C: dungeon.c
//! C: fountain.c
//! C: hack.c
//! C: mon.c
//! C: questpgr.c
//! C: stairs.c

use crate::command::CommandResult;
use crate::dungeon::DungeonTopology;
use crate::dungeon::LevelAddress;
use crate::dungeon::level::{Level, Terrain};
use crate::end_of_game::game_panic;
use crate::game::Context;
use crate::game::Game;
use crate::game::Hero;
use nethack_data::tables::ids::I_SPECIAL;
use nethack_data::tables::ids::LEVITATION;
use nethack_data::tables::ids::PM_ROGUE;
use nethack_data::tables::ids::S_dnladder;
use nethack_data::tables::ids::S_dnstair;
use nethack_data::tables::ids::VIBRATING_SQUARE;
use nethack_data::tables::ids::W_ARTI;

/// How a scheduled level change arrives.
/// C: UTOTYPE_*
pub(crate) const UTOTYPE_NONE: i32 = 0x00;
pub(crate) const UTOTYPE_ATSTAIRS: i32 = 0x01;
pub(crate) const UTOTYPE_FALLING: i32 = 0x02;
pub(crate) const UTOTYPE_PORTAL: i32 = 0x04;
const UTOTYPE_RMPORTAL: i32 = 0x10;
const UTOTYPE_DEFERRED: i32 = 0x20;

/// C: ACH_HELL
const ACHIEVEMENT_GEHENNOM: i8 = 2;
/// C: ACH_ENDG
const ACHIEVEMENT_END_GAME: i8 = 7;
/// C: ACH_ASTR
const ACHIEVEMENT_ASTRAL_PLANE: i8 = 8;
/// C: ACH_MINE
const ACHIEVEMENT_MINES: i8 = 15;
/// C: ACH_SOKO
pub(crate) const ACHIEVEMENT_SOKOBAN: i8 = 21;
/// C: ACH_BGRM
const ACHIEVEMENT_BIG_ROOM: i8 = 22;

impl Game {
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
        let you = &self.catalog.monster_types[self.hero.current_species.index()];
        if !self.hero.swallowed && you.sticks() {
            self.hero.set_stuck_to(&mut self.display, None);
            let name = self.monster_name(holder);
            self.you(&format!("release {name}."));
            return false;
        }
        let how = if !self.hero.swallowed {
            "being held"
        } else if self
            .monsters
            .monster_type_of(&self.catalog, holder)
            .digests()
        {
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
    pub(crate) fn down_command(&mut self) -> CommandResult {
        self.set_move_command(crate::command::DIR_DOWN, 0);
        if self.hero_is_rooted() {
            return CommandResult::TIME;
        }
        if self.steed_is_stuck(true) {
            return CommandResult::OK;
        }
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let (mut stairs_down, mut ladder_down) = (false, false);
        if let Some(s) = self.level.stairway_at(hero_x, hero_y)
            && !self.level.stairs[s].up
        {
            stairs_down = !self.level.stairs[s].is_ladder;
            ladder_down = !stairs_down;
        }
        let level = self.hero.properties[nethack_data::tables::ids::LEVITATION];
        if level.intrinsic != 0 || !level.extrinsic.is_empty() {
            if level.intrinsic & I_SPECIAL != 0 || level.extrinsic.contains(W_ARTI) {
                // End controlled levitation.
                if level.extrinsic.contains(W_ARTI) {
                    self.tire_floating_artifacts();
                }
                if self.float_down(I_SPECIAL | crate::hero::attributes::TIMEOUT, W_ARTI) {
                    return CommandResult::TIME;
                }
                let level = self.hero.properties[LEVITATION];
                if level.intrinsic == 0 && level.extrinsic.is_empty() {
                    self.your("latent levitation ceases.");
                    return CommandResult::TIME;
                }
            }
            if level.blocked.is_empty() && self.hero.blind() {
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
            return CommandResult::OK;
        }
        let you = &self.catalog.monster_types[self.hero.current_species.index()];
        if self.hero.is_polymorphed() && you.ceiling_hider() && self.hero.undetected {
            self.hero.undetected = false;
            if self.flying() {
                self.you("fly out of hiding."); // Lurker above.
            } else {
                let surface = self.surface(hero_x, hero_y); // Piercer.
                self.you(&format!("drop to the {surface}."));
                if self.is_pool(hero_x, hero_y) || self.level.is_lava(hero_x, hero_y) {
                    self.pool_effects(false);
                } else {
                    self.pickup(1);
                    if let Some(trap) = self.level.trap_at(nethack_data::support::coord::Coord {
                        x: hero_x,
                        y: hero_y,
                    }) {
                        self.trigger_trap(trap, crate::monster::trap_effects::TOOKPLUNGE);
                    }
                }
            }
            return CommandResult::TIME; // Came out of hiding; need '>' again to go down.
        }
        if self.hero_stuck_cannot_go("down") {
            return CommandResult::TIME;
        }
        if !stairs_down && !ladder_down {
            let trap = self.level.trap_at(nethack_data::support::coord::Coord {
                x: hero_x,
                y: hero_y,
            });
            if let Some(trap) = trap.filter(|&t| {
                self.hero.teeters_at_pit(&self.level, t) || self.hero.escaped_shaft(&self.level, t)
            }) {
                self.trigger_trap(trap, crate::monster::trap_effects::TOOKPLUNGE);
                return CommandResult::TIME;
            }
            // C goes on for a known hole that can be fallen through, but the
            // hero has escaped that one above.
            if self.flags.autodig
                && !self.context.action.no_pickup
                && let Some(tool) = self
                    .hero_extras
                    .worn
                    .weapon
                    .filter(|&w| self.objects.is_pick(&self.catalog, w))
            {
                return self.use_digging_tool(tool);
            }
            let yet = trap.is_some_and(|t| i32::from(self.level.traps[t].kind) == VIBRATING_SQUARE);
            self.you_cant(if yet {
                "go down here yet."
            } else {
                "go down here."
            });
            return CommandResult::OK;
        }
        if self.topology.is_named(self.hero.level, "valley") && !self.hero.events.gehennom_entered {
            self.you("are standing at the gate to Gehennom.");
            self.print_message("Unspeakable cruelty and harm lurk down there.");
            if self.ask_yes_or_no("Are you sure you want to enter?") != b'y' {
                return CommandResult::OK;
            }
            self.print_message("So be it.");
            self.hero.events.gehennom_entered = true; // Don't ask again.
        }
        if self.leashed_pet_is_away() {
            self.you("are held back by your pet!");
            return CommandResult::OK;
        }
        self.context.loop_state.at_ladder =
            self.level.terrain_at(hero_x, hero_y) == Terrain::Ladder;
        self.go_to_next_level(true);
        self.context.loop_state.at_ladder = false;
        CommandResult::TIME
    }

    /// The `<` command.
    /// C: do.c:doup()
    pub(crate) fn up_command(&mut self) -> CommandResult {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let stairway = self.level.stairway_at(hero_x, hero_y);
        self.set_move_command(crate::command::DIR_UP, 0);
        if self.hero_is_rooted() {
            return CommandResult::TIME;
        }
        // "Up" to get out of a pit...
        if self.hero.trap_turns != 0 && self.hero.trap_type == crate::dungeon::trap::HOLD_PIT {
            self.climb_out_of_pit();
            return CommandResult::TIME;
        }
        if stairway.is_none_or(|s| !self.level.stairs[s].up) {
            self.you_cant("go up here.");
            return CommandResult::OK;
        }
        if self.steed_is_stuck(true) {
            return CommandResult::OK;
        }
        if self.hero_stuck_cannot_go("up") {
            return CommandResult::TIME;
        }
        if self.near_capacity() > crate::hero::movement::SLT_ENCUMBER {
            let what = if self.level.terrain_at(hero_x, hero_y) == Terrain::Stairs {
                "stairs"
            } else {
                "ladder"
            };
            self.your(&format!("load is too heavy to climb the {what}."));
            return CommandResult::TIME;
        }
        if self.topology.ledger_no(self.hero.level) == 1 {
            assert!(
                self.options.instance_flags.debug_fuzzer == 0,
                "the fuzzer is not ported"
            );
            if self.ask_yes_no(
                "Beware, there will be no return!  Still climb?",
                "yn",
                b'n',
                true,
            ) != b'y'
            {
                return CommandResult::OK;
            }
        }
        if self.leashed_pet_is_away() {
            self.you("are held back by your pet!");
            return CommandResult::OK;
        }
        self.context.loop_state.at_ladder =
            self.level.terrain_at(hero_x, hero_y) == Terrain::Ladder;
        self.go_to_previous_level(true);
        self.context.loop_state.at_ladder = false;
        CommandResult::TIME
    }

    /// Goes to the next level down, or where the stairs lead.
    /// C: dungeon.c:next_level()
    fn go_to_next_level(&mut self, at_stairs: bool) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let stairway = self.level.stairway_at(hero_x, hero_y);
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
        let stairway = self.level.stairway_at(hero_x, hero_y);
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

    /// Takes a level change that was scheduled for the end of the move.
    /// C: do.c:deferred_goto()
    pub(crate) fn do_deferred_level_change(&mut self) {
        if self.hero.level != self.hero.destination_level {
            let destination = self.hero.destination_level;
            let old_level = self.hero.level;
            // goto_level() zeroes u.utotype.
            let change_flags = self.hero.level_change_flags;
            if let Some(m) = self.context.loop_state.deferred_pre_message.clone() {
                self.print_message(&m);
            }
            self.go_to_level(
                destination,
                change_flags & UTOTYPE_ATSTAIRS != 0,
                change_flags & UTOTYPE_FALLING != 0,
                change_flags & UTOTYPE_PORTAL != 0,
            );
            if change_flags & UTOTYPE_RMPORTAL != 0
                && let Some(portal) = self.level.trap_at(self.hero.position)
            {
                self.delete_trap(portal);
                let at = self.hero.position;
                self.update_location(at.x, at.y);
            }
            if let Some(m) = self.context.loop_state.deferred_post_message.clone()
                && self.hero.level != old_level
            {
                self.print_message(&m);
            }
        }
        self.hero.level_change_flags = UTOTYPE_NONE;
        self.context.loop_state.deferred_pre_message = None;
        self.context.loop_state.deferred_post_message = None;
    }

    /// The player has been on this level in an earlier game.
    /// C: do.c:familiar_level_msg()
    fn feel_deja_vu(&mut self) {
        let which = self.rng.below(4);
        let seems = if self.hero.blind() { "seems" } else { "looks" };
        let text = match (which, self.hero.hallucination()) {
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

    /// Takes the hero to level `new_level`: leaves and keeps the current
    /// level, makes or reloads the new one, and places the hero there, by
    /// the stairs (`at_stairs`), falling, or through a portal.
    /// C: do.c:goto_level()
    /// C macro: flag.h:notice_mon_off()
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
            if !self.options.wizard_mode {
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
        let (mut at_stairs, was_in_tower) = (at_stairs, self.in_wizards_tower(self.hero.position));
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
            && self.rng.below(4 + self.context.action.mysterious_force) == 0
        {
            match self.mysterious_force_moves_hero(was_in_tower) {
                Some(elsewhere) => new_level = elsewhere,
                None => return,
            }
            new_ledger = self.topology.ledger_no(new_level);
            at_stairs = false;
            self.context.loop_state.at_ladder = false;
        }
        // Prevent the player from going past the first quest level unless they
        // have been given the go-ahead by the leader.
        if self.topology.is_named(hero_level, "x-strt")
            && !new_dungeon
            && !self.hero.may_go_on_quest(&self.hero_extras)
        {
            self.print_message("A mysterious force prevents you from descending.");
            return;
        }
        if new_level == hero_level {
            return;
        }
        if !self.leave_level(new_level, falling, leaves_tutorial, new_dungeon) {
            return;
        }
        self.record_level_change(hero_level, new_level, at_stairs, falling, portal);

        let (new, familiar) = self.make_or_reload_level(new_ledger);
        self.reglyph_dark_room();
        self.set_underwater(false);
        // Before the level change messages.
        self.vision_reset();
        self.display.vision.full_recalc = false;
        self.flush_screen_postpone();

        let falls =
            self.place_hero_on_arrival(portal, at_stairs, falling, new_dungeon, up, was_in_tower);

        if self.hero_extras.worn.ball.is_some() {
            self.place_ball_and_chain();
        }
        self.deliver_objects(false);
        self.place_arriving_monsters();
        self.kill_genocided_monsters(); // For those wiped out while in limbo.
        // Timers that went off while the hero was away.
        self.run_timers();
        let at = self.hero.position;
        if let Some(monster) = self.level.monster_at_position(at.x, at.y) {
            self.hero_collides_with_monster(monster);
        }
        let hero_level = self.hero.level;
        // Initial movement of bubbles just before vision_recalc().
        self.drifting_things_move();

        // Reset the screen.
        self.vision_reset();
        self.reset_glyph_map(crate::display::GlyphMapTrigger::LevelChange);
        self.options.accessibility.notices_blocked += 1; // Not yet!
        self.redraw_screen();
        self.flush_screen_postpone();

        // Messages after the screen reset.
        self.report_level_arrival(hero_level, new, new_dungeon, familiar);
        self.temperature_change_message(prev_temperature);
        if new {
            self.chronicle_new_level(hero_level);
        }
        self.hero.previous_level = self.hero.level;
        self.save_current_state();
        self.options.accessibility.notices_blocked -= 1;
        self.notice_all_monsters(true);
        self.recall_annotation();
        self.check_special_room(false);
        self.deliver_objects(true);
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        self.level.in_out_region(hero_x, hero_y);
        if !new {
            self.catch_up_shop_repairs();
        }
        if falls {
            let levels = fall_depth;
            let damage = self.rng.dice(levels.max(1), 6);
            let damage = self.hero.maybe_half_physical_damage(damage);
            self.lose_hit_points(
                damage,
                crate::end_of_game::Killer::By("falling down a mine shaft"),
            );
        }
        self.pickup(1);
    }

    /// Leaves the current level: runs the level-leaving callbacks, drops what
    /// falls with the hero, frees the hero from traps and holds, gathers
    /// followers, and keeps the level, or discards it with those it leaves for
    /// good. False, with the hero still on the level, if its file cannot be
    /// made.
    /// C: do.c:goto_level()
    /// C: mon.c:set_ustuck()
    fn leave_level(
        &mut self,
        new_level: LevelAddress,
        falling: bool,
        leaves_tutorial: bool,
        new_dungeon: bool,
    ) -> bool {
        self.run_core_callbacks(crate::lua::core_state::NHCB_LVL_LEAVE, "goto_level");
        // Tethered movement makes level change while trapped feasible.
        if self.hero.trap_turns != 0
            && self.hero.trap_type == crate::dungeon::trap::HOLD_BURIED_BALL
        {
            self.buried_ball_to_punishment(); // Before we leave the old level.
        }
        if !self.create_current_level_file() {
            return false;
        }
        // Context that applies to the level being left; a carried container's
        // lock stays.
        self.context.abandon_lock_of(&self.objects, None);
        self.context.loop_state.trap_setting.object = None;
        self.options.instance_flags.travel_destination =
            nethack_data::support::coord::Coord { x: 0, y: 0 };
        self.context.action.polearm.hit_monster = None;
        if falling {
            // Only a trap door or hole.
            let hero = self.hero.position;
            self.impact_drop(None, hero.x, hero.y, Some(new_level.level));
        }
        self.check_special_room(true);
        if self.hero_extras.worn.ball.is_some() {
            self.lift_ball_and_chain();
        }
        self.free_hero_from_trap(false);
        let hero = self.hero.position;
        self.fill_pit(hero.x, hero.y);
        self.hero.set_stuck_to(&mut self.display, None);
        self.set_underwater(false);
        self.hero.undetected = false;
        if !self.options.instance_flags.no_followers {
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
            // The file was made above; C panics too if writing it fails.
            self.save_level_and_keep()
                .unwrap_or_else(|why| game_panic(why));
        }
        true
    }

    /// Makes (empty) the file of the level being left, before anything
    /// changes; false, saying why, if it cannot be made, as when the
    /// directory cannot be written.
    /// C: do.c:currentlevel_rewrite()
    fn create_current_level_file(&mut self) -> bool {
        // A level change may be slow: show what is pending first.
        self.window.mark_synch();
        let ledger = self.topology.ledger_no(self.hero.level);
        match self.write_level_file(ledger, &[]) {
            Ok(()) => true,
            Err(why) => {
                self.print_message(&why);
                false
            }
        }
    }

    /// Records the move from `hero_level` to `new_level`: the graphics for the
    /// Rogue level, a branch seen on the way, the hero's level and the deepest
    /// level reached.
    /// C: do.c:goto_level()
    /// C: botl.c:check_gold_symbol()
    fn record_level_change(
        &mut self,
        hero_level: LevelAddress,
        new_level: LevelAddress,
        at_stairs: bool,
        falling: bool,
        portal: bool,
    ) {
        let rogue = self.topology.is_named(new_level, "rogue");
        if rogue || self.topology.is_named(hero_level, "rogue") {
            use crate::display::symbols::GraphicsSet;
            self.display.symbols.assign_graphics(if rogue {
                GraphicsSet::Rogue
            } else {
                GraphicsSet::Primary
            });
            self.reset_glyph_map(crate::display::GlyphMapTrigger::SymChange);
        }
        // As C's `check_gold_symbol()`. Level teleports don't show the way.
        if at_stairs || falling || portal {
            self.dungeon_state
                .note_branch(&self.topology, hero_level, new_level);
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
        self.level_extras.up_destination = Default::default();
        self.level_extras.down_destination = Default::default();
    }

    /// Makes the hero's new level, the first time, or reloads it; returns
    /// whether it is new, and whether the player died there in an earlier
    /// game.
    /// C: do.c:goto_level()
    fn make_or_reload_level(&mut self, new_ledger: i32) -> (bool, bool) {
        let new = self.dungeon_state.level_info[new_ledger as usize]
            & crate::program::playground::HAS_FILE
            == 0;
        let mut familiar = false;
        if new {
            let data_dir = self.program.data_dir.clone();
            let strong_seed = self.program.strong_seed;
            self.make_level(&data_dir, strong_seed)
                .unwrap_or_else(|e| game_panic(format_args!("mklev: {e:?}")));
            familiar = self.level.died_here_before(&self.hero_extras);
        } else {
            // Returning to a level: C reseeds from a strong seed, then
            // reloads it.
            if let Some(seed) = self.program.strong_seed {
                self.rng
                    .reseed_random(nethack_data::rng::RngStream::Core, true, || seed);
                self.rng
                    .reseed_random(nethack_data::rng::RngStream::Display, true, || seed);
            }
            self.return_to_level(new_ledger);
            self.init_level_objects();
        }
        (new, familiar)
    }

    /// Places the hero on the new level: at its portal, on its stairs, or at a
    /// random spot; returns whether they fell down a shaft and are yet to be
    /// hurt.
    /// C: do.c:goto_level()
    fn place_hero_on_arrival(
        &mut self,
        portal: bool,
        at_stairs: bool,
        falling: bool,
        new_dungeon: bool,
        up: bool,
        was_in_tower: bool,
    ) -> bool {
        let at_ladder = self.context.loop_state.at_ladder;
        let mut falls = false;
        if portal && !self.topology.in_endgame(self.hero.level) {
            self.place_hero_at_portal();
        } else if at_stairs && !self.topology.in_endgame(self.hero.level) {
            self.place_hero_on_stairs(new_dungeon, up, at_ladder);
        } else {
            self.hero_on_random_spot(up, was_in_tower);
            if falling {
                if self
                    .hero_extras
                    .worn
                    .ball
                    .is_some_and(|ball| !self.welded(ball))
                {
                    self.ball_falls();
                }
                self.self_touch(); // "Falling, you"
                falls = true;
            }
        }
        falls
    }

    /// Places the hero on the portal of the new level, or at a random spot if
    /// it has none.
    /// C: do.c:goto_level()
    fn place_hero_at_portal(&mut self) {
        // Find the portal on the new level.
        let portal = self
            .level
            .traps
            .iter()
            .position(|t| i32::from(t.kind) == nethack_data::tables::ids::MAGIC_PORTAL);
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
    }

    /// Places the hero on the stairs or ladder they came by, and says how they
    /// climbed or came down, with what falling down costs.
    /// C: do.c:goto_level()
    fn place_hero_on_stairs(&mut self, new_dungeon: bool, up: bool, at_ladder: bool) {
        let previous_level = self.hero.previous_level;
        if let Some(s) = self.level.stairway_find_from(previous_level, at_ladder) {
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
            let great_effort = self.hero_extras.worn.ball.is_some() && !self.hero.levitation();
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
            || self.hero_extras.worn.ball.is_some()
            || self.hero.fumbling()
        {
            let what = if at_ladder { "ladder" } else { "stairs" };
            self.you(&format!("fall down the {what}."));
            if let Some(ball) = self.hero_extras.worn.ball {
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
                let damage_taken = self.hero.maybe_half_physical_damage(damage_taken);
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
    }

    /// Says what the hero finds on arriving at `hero_level`: materializing,
    /// the level's own message, Gehennom, deja vu, and what the special
    /// levels say.
    /// C: do.c:goto_level()
    /// C: do.c:maybe_lvltport_feedback()
    /// C: questpgr.c:deliver_splev_message()
    fn report_level_arrival(
        &mut self,
        hero_level: LevelAddress,
        new: bool,
        new_dungeon: bool,
        familiar: bool,
    ) {
        self.report_materializing();
        if let Some(msg) = self.level_extras.level_message.take() {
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
            self.record_achievement(ACHIEVEMENT_GEHENNOM);
        }
        // In case we've managed to bypass the Valley's stairway down.
        if in_hell && !in_valley {
            self.hero.events.gehennom_entered = true;
        }
        if familiar {
            self.feel_deja_vu();
        }
        self.report_special_level_arrival(hero_level, new, new_dungeon);
    }

    /// What arriving at a special level brings: the endgame's and the
    /// branches' achievements, the Astral Plane's angel, the Wizard's return,
    /// the quest, Fort Ludios' alarm, and the quest leader's call.
    /// C: do.c:goto_level()
    fn report_special_level_arrival(
        &mut self,
        hero_level: LevelAddress,
        new: bool,
        new_dungeon: bool,
    ) {
        if self.topology.in_endgame(hero_level) {
            if new_dungeon {
                self.record_achievement(ACHIEVEMENT_END_GAME);
            }
            if new && self.topology.is_named(hero_level, "astral") {
                self.reach_final_level(); // Guardian angel, &c.
                self.record_achievement(ACHIEVEMENT_ASTRAL_PLANE);
            } else if new_dungeon && self.hero.special_items.amulet {
                self.resurrect_wizard(); // Force confrontation with Wizard.
            }
        } else if self.topology.in_quest(hero_level) {
            self.hero_arrives_on_quest();
        } else if self.topology.is_named(hero_level, "knox") {
            // Alarm stops working once Croesus has died.
            if new
                || self.catalog.monster_vitals[nethack_data::tables::ids::PM_CROESUS.index()].died
                    == 0
            {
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
                self.record_achievement(ACHIEVEMENT_MINES);
            }
        } else if self.topology.in_sokoban(hero_level) {
            if new_dungeon {
                self.record_achievement(ACHIEVEMENT_SOKOBAN);
            }
        } else {
            if new && self.topology.is_named(hero_level, "rogue") {
                self.you("enter what seems to be an older, more primitive world.");
            } else if new && self.topology.is_named(hero_level, "bigrm") {
                self.record_achievement(ACHIEVEMENT_BIG_ROOM);
            }
            // The quest leader's call from the quest's entrance level.
            let events = &self.hero.events;
            if !self.topology.in_quest(self.hero.previous_level)
                && self.hero.at_quest_entrance(&self.topology)
                && !(events.quest_completed
                    || events.quest_expelled
                    || self.hero_extras.quest_status.leader_is_dead)
            {
                let text = if !events.quest_called {
                    "quest_portal" // Main "leader needs help" message.
                } else if self.hero_extras.role.species == PM_ROGUE {
                    "quest_portal_demand"
                } else {
                    "quest_portal_again"
                };
                self.hero.events.quest_called = true;
                self.show_common_text(text);
            }
        }
    }

    /// Logs the hero's first arrival at `hero_level`, and gives a tourist the
    /// experience of a new level.
    /// C: do.c:goto_level()
    fn chronicle_new_level(&mut self, hero_level: LevelAddress) {
        let major = self.topology.in_endgame(hero_level)
            && !self.topology.is_named(hero_level, "astral")
            || self.topology.in_quest(hero_level);
        let flags = if major {
            crate::command::chronicle::LOG_ACHIEVEMENT
        } else {
            crate::command::chronicle::LOG_DEBUG
        };
        let what = self.topology.level_description(hero_level, true);
        self.live_log(flags, &format!("entered {what}"));
        if self.hero_extras.role.species == nethack_data::tables::ids::PM_TOURIST {
            let difference = self.hero.level_difficulty(&self.topology);
            self.more_experienced(difference, 0);
            self.check_new_experience_level();
        }
    }

    /// Puts the hero at a random place on the level they come to, from below
    /// if `up`; a hero from the Wizard's Tower stays `in_tower`.
    /// C: dungeon.c:u_on_rndspot()
    pub(crate) fn hero_on_random_spot(&mut self, up: bool, in_tower: bool) {
        let (mut area, kind) =
            if up && !(in_tower && self.hero.is_wizards_tower_level(&self.topology)) {
                (
                    self.level_extras.up_destination,
                    crate::level_generation::special_level::LEVEL_REGION_UP_TELEPORT,
                )
            } else {
                (
                    self.level_extras.down_destination,
                    crate::level_generation::special_level::LEVEL_REGION_DOWN_TELEPORT,
                )
            };
        if in_tower && self.hero.is_wizards_tower_level(&self.topology) {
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
        .expect("placing the hero builds nothing that can fail");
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
        self.context.action.mysterious_force += self.rng.below(deeper + 2);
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
        self.level_generation.free_lua_themes(
            &self.topology,
            (!tutorial_only).then_some(astral),
            tutorial_only,
        );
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
        self.dungeon_state
            .forget_dungeons(tutorial_only.then_some(tutorial));
        self.discard_migrations();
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

    /// Tells of arriving on another level, if that has been put off.
    /// C: do.c:maybe_lvltport_feedback()
    pub(crate) fn report_materializing(&mut self) {
        if let Some(message) = self
            .context
            .loop_state
            .deferred_post_message
            .take_if(|m| m.starts_with("You materialize"))
        {
            self.print_message(&message);
        }
    }
}

impl Hero {
    /// Schedules a level change for the end of this turn.
    /// C: do.c:schedule_goto()
    pub fn schedule_level_change(
        &mut self,
        context: &mut Context,
        to_level: LevelAddress,
        arrival_flags: i32,
        early_message: Option<&str>,
        post_msg: Option<&str>,
    ) {
        self.level_change_flags = arrival_flags | UTOTYPE_DEFERRED;
        self.destination_level = to_level;
        if let Some(m) = early_message {
            context.loop_state.deferred_pre_message = Some(m.to_owned());
        }
        if let Some(m) = post_msg {
            context.loop_state.deferred_post_message = Some(m.to_owned());
        }
    }

    /// Whether this level has the quest's entrance.
    /// C: dungeon.c:at_dgn_entrance("The Quest")
    /// C: dungeon.c:at_dgn_entrance()
    pub(crate) fn at_quest_entrance(&self, topology: &DungeonTopology) -> bool {
        let quest = topology.special_dungeons.quest;
        topology
            .connections
            .iter()
            .any(|b| b.end1 == self.level && b.end2.dungeon == quest)
    }
}

impl Level {
    /// The stairway (or ladder, with `is_ladder`) leading to `from_level`.
    /// C: stairs.c:stairway_find_from()
    pub(super) fn stairway_find_from(
        &self,
        from_level: LevelAddress,
        is_ladder: bool,
    ) -> Option<usize> {
        self.stairs
            .iter()
            .position(|s| s.destination == from_level && s.is_ladder == is_ladder)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::dungeon::LevelAddress;
    use crate::interface::window::HeadlessWindowPort;
    use crate::program::playground::{FilePrefixes, HAS_FILE, Playground};
    use crate::program::startup::StartupOptions;

    /// C's goto_level() in do.c makes the file of the level being left
    /// before anything changes (currentlevel_rewrite()); when it cannot,
    /// the hero hears why and stays where they are, pet and all. A level
    /// change needs a started game, whose files then go to a directory that
    /// does not exist.
    #[test]
    fn a_level_file_that_cannot_be_made_keeps_the_hero_on_the_level() {
        let options = StartupOptions {
            seed: 1,
            role: "Val".to_owned(),
            player_name: "tester".to_owned(),
            ..StartupOptions::default()
        };
        let mut window = HeadlessWindowPort::new();
        window.scripted_prompts = true;
        let mut game = options.game_with_window(Box::new(window), None);
        game.init_windows();
        game.init_sound_display_windows();
        game.new_game(Path::new(crate::REFERENCE_DAT_DIR), false, Some(1))
            .expect("seed 1 makes a game");
        game.program.playground = Playground::Directory {
            root: std::env::temp_dir().join(format!("nethack-rs-missing-{}", std::process::id())),
            prefixes: FilePrefixes::default(),
        };
        let (level, position) = (game.hero.level, game.hero.position);
        let level_info = game.dungeon_state.level_info[1];
        let monsters = game.monsters.monster_chain(game.level.monsters);
        assert!(!monsters.is_empty(), "the Valkyrie's kitten is here");

        let below = LevelAddress {
            dungeon: 0,
            level: 2,
        };
        game.go_to_level(below, false, false, false);

        assert_eq!((game.hero.level, game.hero.position), (level, position));
        assert_eq!(game.monsters.monster_chain(game.level.monsters), monsters);
        // Level 1 of the Dungeons is ledger 1; ENOENT is errno 2.
        let message = &game.interface.message_state.previous_message;
        assert!(
            message.starts_with("Cannot create file \"")
                && message.ends_with(".1\" for level 1 (errno 2)."),
            "{message}"
        );
        // The start of the game made the file; failing to make it again
        // does not forget it.
        assert_eq!(game.dungeon_state.level_info[1], level_info);
        assert_ne!(level_info & HAS_FILE, 0);
    }
}

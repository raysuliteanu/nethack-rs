// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from hack.c, eat.c and shk.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Whether the hero may move to a spot: multi-turn actions, running, and
//! `test_move()`.
//! C: hack.c
//! C: eat.c
//! C: shk.c

use super::{DO_MOVE, TEST_TRAP, TEST_TRAV};
use crate::dungeon::level::Terrain;
use crate::dungeon::level::{D_BROKEN, D_NODOOR, Level};
use crate::game::Game;
use crate::game_loop::AfterMove;
use nethack_data::support::coord::Coord;
use nethack_data::tables::Species;

impl Game {
    /// Stops what the hero is doing over several moves, or makes the hero
    /// helpless for `-turns` turns.
    /// C: hack.c:nomul()
    pub(crate) fn set_multi_turn(&mut self, turns: i32) {
        if self.context.multi_turn < turns {
            // A bug fix by ab@unido.
            return;
        }
        self.display.state.update_status |= self.context.multi_turn >= 0;
        self.hero.invulnerable = false;
        self.hero.fell_asleep_at = 0;
        self.context.multi_turn = turns;
        if turns == 0 {
            self.context.loop_state.multi_reason = None;
        }
        self.end_running(true);
        self.context.loop_state.canned_queue.clear();
    }

    /// The hero can move again, with message `msg_override` or the
    /// pending one.
    /// C: hack.c:unmul()
    /// C: eat.c:Finish_digestion()
    pub(crate) fn end_multi_turn(&mut self, msg_override: Option<&str>) {
        self.display.state.update_status = true;
        self.context.multi_turn = 0;
        if let Some(msg) = msg_override {
            self.context.loop_state.can_move_message = Some(msg.to_owned());
        } else if self.context.loop_state.can_move_message.is_none() {
            self.context.loop_state.can_move_message = Some("You can move again.".to_owned());
        }
        if let Some(msg) = self.context.loop_state.can_move_message.clone()
            && !msg.is_empty()
        {
            self.print_message(&msg);
            // A reminder of the hero's form.
            if self.hero.is_polymorphed() && msg.starts_with("You survived that ") {
                let t = &self.catalog.monster_types[self.hero.current_species.index()];
                let form = crate::object::names::grammar::an(crate::monster::names::species_name(
                    t,
                    self.hero.own_form_is_female(&self.flags),
                ));
                self.you(&format!("are {form}."));
            }
        }
        self.context.loop_state.can_move_message = None;
        self.hero.fell_asleep_at = 0;
        self.context.loop_state.multi_reason = None;
        match self.context.loop_state.after_move.take() {
            None => {}
            Some(AfterMove::HearAgain) => self.hear_again(),
            Some(AfterMove::Unfaint) => self.unfaint(),
            Some(AfterMove::FinishPrayer) => self.finish_prayer(),
            Some(AfterMove::ArmorOn(slot)) => self.armor_on(slot),
            Some(AfterMove::ArmorOff(slot)) => self.armor_off(slot),
            Some(AfterMove::ArmorStolen) => self.finish_giving_armor(),
            Some(AfterMove::ArmorKept) => self.finish_keeping_armor(),
            Some(AfterMove::FinishDigestion(species)) => self.corpse_post_effects(species),
            Some(AfterMove::StopMimicking) => self.stop_mimicking(),
        }
    }

    /// Stops running, and with `and_travel` traveling.
    /// C: hack.c:end_running()
    pub(crate) fn end_running(&mut self, and_travel: bool) {
        if self.context.action.run_mode != 0 {
            self.context.action.run_mode = 0;
            if self.flags.time {
                self.display.state.update_status_time = true;
            }
            if self.flags.terrainstatus {
                // Changes while running did not update the status line.
                self.options.instance_flags.terrain_type =
                    crate::interface::status_line::UNKNOWN_TERRAIN;
                self.classify_terrain();
            }
        }
        if and_travel {
            self.context.action.travel = false;
            self.context.action.travel_first_step = false;
            self.context.action.multi_turn_move = false;
        }
        self.context.loop_state.travel_map = None;
        if self.context.multi_turn > 0 {
            self.context.multi_turn = 0;
        }
    }

    /// Slows the display while running or repeating, as `runmode` asks.
    /// C: hack.c:runmode_delay_output()
    pub(crate) fn run_mode_delay_output(&mut self) {
        use crate::game_loop::{RUN_CRAWL, RUN_LEAP, RUN_TPORT};
        if (self.context.action.run_mode != 0 || self.context.multi_turn != 0)
            && self.flags.runmode != RUN_TPORT
        {
            // Leap mode updates every 7th step; walk and crawl every step.
            if self.flags.runmode != RUN_LEAP || self.clock.moves % 7 == 0 {
                // moveloop() suppresses time_botl while running.
                self.display.state.update_status_time = self.flags.time;
                self.cursor_on_hero();
                self.window.delay_output();
                if self.flags.runmode == RUN_CRAWL {
                    for _ in 0..4 {
                        self.window.delay_output();
                    }
                }
            }
        }
    }

    /// Loses a hit point from overexertion, or passes out.
    /// C: hack.c:overexert_hp()
    pub(crate) fn overexert_hit_points(&mut self) {
        let hit_points = if self.hero.is_polymorphed() {
            &mut self.hero.polymorph_hit_points
        } else {
            &mut self.hero.hit_points
        };
        if *hit_points > 1 {
            *hit_points -= 1;
            self.display.state.update_status = true;
        } else {
            self.you("pass out from exertion!");
            self.exercise(nethack_data::tables::ids::A_CON, false);
            self.fall_asleep(-10, false);
        }
    }

    /// A doorway with no door or a broken one.
    /// C: hack.c:doorless_door()
    pub(crate) fn doorless_door(&self, x: i16, y: i16) -> bool {
        let Ok(cell) = self
            .level
            .cell(nethack_data::support::coord::Coord { x, y })
        else {
            return false;
        };
        if cell.terrain != Terrain::Door {
            return false;
        }
        // The Rogue level's doorways all act as doors.
        if self.topology.is_named(self.hero.level, "rogue") {
            return false;
        }
        cell.door_flags & !(D_NODOOR | D_BROKEN) == 0
    }

    /// Whether a shopkeeper blocks the hero entering diagonally from the
    /// broken shop door the hero stands on.
    /// C: shk.c:block_entry()
    fn block_entry(&mut self, x: i16, y: i16) -> bool {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let here = self.level.cell(nethack_data::support::coord::Coord {
            x: hero_x,
            y: hero_y,
        });
        if !here.is_ok_and(|c| c.terrain == Terrain::Door && c.door_flags == D_BROKEN) {
            return false;
        }
        self.shopkeeper_blocks_entry(x, y)
    }

    /// C: hack.c:bad_rock()
    pub(crate) fn bad_rock(&self, monster_kind: Species, x: i16, y: i16) -> bool {
        let monster_type = &self.catalog.monster_types[monster_kind.index()];
        (self.topology.in_sokoban(self.hero.level)
            && self
                .level
                .object_kind_at(&self.objects, nethack_data::tables::ids::BOULDER, x, y))
            || (self.level.terrain_at(x, y).is_obstructed()
                && (!monster_type.tunnels()
                    || monster_type.needs_pick()
                    || !self.level.may_dig(x, y))
                && !(monster_type.passes_walls() && self.level.may_pass_wall(x, y)))
    }

    /// Whether the hero may move from (`hero_x`, `hero_y`) by (`dx`, `dy`); with
    /// `DO_MOVE` it is the real move, which may say why not or open a
    /// door.
    /// C: hack.c:test_move()
    pub(crate) fn test_move(
        &mut self,
        hero_x: i16,
        hero_y: i16,
        dx: i16,
        dy: i16,
        mode: i32,
    ) -> bool {
        let x = hero_x + dx;
        let y = hero_y + dy;
        self.context.action.door_opened = false;
        if !crate::dungeon::level::is_on_map(x, y) {
            return false;
        }
        let location = *self
            .level
            .cell(nethack_data::support::coord::Coord { x, y })
            .expect("is_on_map() was checked above");
        if location.terrain.is_obstructed() || location.terrain == Terrain::IronBars {
            if !self.may_move_into_rock(&location, x, y, dx, dy, mode) {
                return false;
            }
        } else if location.terrain == Terrain::Door {
            let test_diagonal = if self.level.closed_door(x, y) {
                match self.approach_closed_door(x, y, hero_x, hero_y, mode) {
                    Some(test_diagonal) => test_diagonal,
                    None => return false,
                }
            } else {
                true
            };
            if test_diagonal
                && dx != 0
                && dy != 0
                && !self.hero.passes_walls()
                && (!self.doorless_door(x, y) || self.block_door(x, y))
            {
                // Diagonal moves into a door are not allowed.
                if mode == DO_MOVE {
                    if self.hero.blind() {
                        self.feel_location(x, y);
                    }
                    if self.underwater() || self.flags.mention_walls {
                        self.you_cant("move diagonally into an intact doorway.");
                    }
                }
                return false;
            }
        }
        let you = self.hero.current_species;
        if dx != 0 && dy != 0 && self.bad_rock(you, hero_x, y) && self.bad_rock(you, x, hero_y) {
            // A move at a diagonal.
            match self.hero_cant_squeeze_through() {
                3 => {
                    if mode == DO_MOVE {
                        self.you("cannot pass that way.");
                    }
                    return false;
                }
                2 => {
                    if mode == DO_MOVE {
                        self.you("are carrying too much to get through.");
                    }
                    return false;
                }
                1 => {
                    if mode == DO_MOVE {
                        self.your("body is too large to fit through.");
                    }
                    return false;
                }
                _ => {}
            }
        } else if dx != 0
            && dy != 0
            && self
                .level
                .worm_crosses(&self.monsters, hero_x, hero_y, x, y)
        {
            if mode == DO_MOVE {
                let worm = self
                    .level
                    .monster_at_position(hero_x, y)
                    .expect("worm_crosses() found a worm there");
                let name = self.monster_name_your_upper(worm);
                self.print_message(&format!("{name} is in your way."));
            }
            return false;
        }
        // A travel path that crosses no known trap and no water or lava.
        if self.context.action.run_mode == 8
            && mode != DO_MOVE
            && !self.hero.is_at(x, y)
            && self.travel_sees_danger_at(x, y)
        {
            return mode == TEST_TRAP;
        }
        if mode == TEST_TRAP {
            // Do not move through traps.
            return false;
        }
        // Now see if other things block the way.
        if dx != 0
            && dy != 0
            && !self.hero.passes_walls()
            && self.level.terrain_at(hero_x, hero_y) == Terrain::Door
            && (!self.doorless_door(hero_x, hero_y) || self.block_entry(x, y))
        {
            // Can't move at a diagonal out of a doorway with a door.
            if mode == DO_MOVE && self.flags.mention_walls {
                self.you_cant("move diagonally out of an intact doorway.");
            }
            return false;
        }
        let sokoban = self.topology.in_sokoban(self.hero.level);
        if self
            .level
            .object_kind_at(&self.objects, nethack_data::tables::ids::BOULDER, x, y)
            && (sokoban || !self.hero.passes_walls())
        {
            if mode != TEST_TRAV
                && self.context.action.run_mode >= 2
                && !(self.hero.blind() || self.hero.hallucination())
                && !self.could_move_onto_boulder(x, y)
            {
                if mode == DO_MOVE && self.flags.mention_walls {
                    let direction =
                        crate::command::direction_from_delta(i32::from(dx), i32::from(dy));
                    self.print_message_direction(
                        direction.unwrap_or(usize::MAX),
                        "A boulder blocks your path.",
                    );
                }
                return false;
            }
            if mode == DO_MOVE {
                // Tunneling monsters would chew before pushing.
                let chews = self.catalog.monster_types[you.index()].tunnels()
                    && !self.catalog.monster_types[you.index()].needs_pick()
                    && !sokoban;
                if chews {
                    if self.still_chewing(x, y) {
                        return false;
                    }
                } else if self.move_boulder() < 0 {
                    return false;
                }
            } else if mode == TEST_TRAV {
                // Never travel through boulders in Sokoban.
                if sokoban {
                    return false;
                }
                // Don't pick two boulders in a row, unless there's a way
                // through.
                if self.second_boulder_blocks_travel(hero_x, hero_y) {
                    return false;
                }
            }
            // Assume the hero can push it on arrival.
        }
        true
    }

    /// Whether the hero may move into the rock, wall or iron bars at (`x`, `y`):
    /// passing through, chewing, or digging with `autodig`; with `DO_MOVE` it
    /// says why not.
    /// C: hack.c:test_move()
    fn may_move_into_rock(
        &mut self,
        location: &crate::dungeon::level::Cell,
        x: i16,
        y: i16,
        dx: i16,
        dy: i16,
        mode: i32,
    ) -> bool {
        if self.hero.blind() && mode == DO_MOVE {
            self.feel_location(x, y);
        }
        let you = self.hero.current_species.index();
        if self.hero.passes_walls() && self.level.may_pass_wall(x, y) {
            // Do nothing.
        } else if self.underwater() {
            if mode == DO_MOVE {
                self.there("is an obstacle there.");
            }
            return false;
        } else if location.terrain == Terrain::IronBars {
            if mode == DO_MOVE
                && (self.catalog.monster_types[you]
                    .has_damage_type(nethack_data::tables::ids::AD_RUST)
                    || self.catalog.monster_types[you]
                        .has_damage_type(nethack_data::tables::ids::AD_CORR)
                    || self.catalog.monster_types[you].metallivorous())
                && self.still_chewing(x, y)
            {
                return false;
            }
            if !(self.hero.passes_walls() || self.catalog.monster_types[you].passes_bars()) {
                if mode == DO_MOVE && self.flags.mention_walls {
                    self.you("cannot pass through the bars.");
                }
                return false;
            }
        } else if self.catalog.monster_types[you].tunnels()
            && !self.catalog.monster_types[you].needs_pick()
        {
            if mode == DO_MOVE && self.still_chewing(x, y) {
                return false;
            }
        } else if self.flags.autodig
            && self.context.action.run_mode == 0
            && !self.context.action.no_pickup
            && self.hero_extras.worn.weapon.is_some_and(|w| {
                let object_type = self.objects.get(w).kind;
                object_type == nethack_data::tables::ids::PICK_AXE
                    || object_type == nethack_data::tables::ids::DWARVISH_MATTOCK
            })
        {
            if mode == DO_MOVE {
                let tool = self
                    .hero_extras
                    .worn
                    .weapon
                    .expect("the weapon was checked above");
                self.use_digging_tool(tool);
            }
            return false;
        } else {
            if mode == DO_MOVE {
                self.report_wall(location, x, y, dx, dy);
            }
            return false;
        }
        true
    }

    /// Says what stops the hero moving by (`dx`, `dy`) into the wall or rock
    /// at (`x`, `y`).
    /// C: hack.c:test_move()
    fn report_wall(
        &mut self,
        location: &crate::dungeon::level::Cell,
        x: i16,
        y: i16,
        dx: i16,
        dy: i16,
    ) {
        if location.terrain == Terrain::DrawbridgeWall {
            self.print_message("That drawbridge is up!");
        } else if self.hero.passes_walls()
            && !self.level.may_pass_wall(x, y)
            && self.topology.in_sokoban(self.hero.level)
        {
            self.print_message_the("Sokoban walls resist your ability.");
        } else if self.flags.mention_walls {
            let glyph = self.back_to_glyph(x, y);
            let symbol = if crate::display::glyph_is_map_symbol(glyph) {
                Some(crate::display::glyph_map_symbol(glyph))
            } else {
                None
            };
            let buf = match symbol {
                Some(s) if s == nethack_data::tables::ids::S_stone => "solid stone".to_owned(),
                Some(s) => crate::object::names::grammar::an(
                    nethack_data::tables::DEFSYMS[s as usize]
                        .explanation
                        .unwrap_or_default(),
                ),
                None => format!("impossible [background glyph={glyph}]"),
            };
            let direction = crate::command::direction_from_delta(i32::from(dx), i32::from(dy));
            self.print_message_direction(direction.unwrap_or(usize::MAX), &format!("It's {buf}."));
        }
    }

    /// What the hero does at the closed door at (`x`, `y`): passes through,
    /// oozes under, chews, opens it or bumps into it. `None` if they may not
    /// move there; otherwise whether the rule against moving diagonally into
    /// a doorway still applies.
    /// C: hack.c:test_move()
    fn approach_closed_door(
        &mut self,
        x: i16,
        y: i16,
        hero_x: i16,
        hero_y: i16,
        mode: i32,
    ) -> Option<bool> {
        let mut test_diagonal = false;
        if self.hero.blind() && mode == DO_MOVE {
            self.feel_location(x, y);
        }
        let you = self.hero.current_species.index();
        if self.hero.passes_walls() {
            // Do nothing.
        } else if self.can_ooze(crate::monster::traits::Creature::Hero) {
            if mode == DO_MOVE {
                self.you("ooze under the door.");
            }
        } else if self.underwater() {
            if mode == DO_MOVE {
                self.print_message("There is an obstacle there.");
            }
            return None;
        } else if self.catalog.monster_types[you].tunnels()
            && !self.catalog.monster_types[you].needs_pick()
        {
            if mode == DO_MOVE && self.still_chewing(x, y) {
                return None;
            }
        } else {
            if mode == DO_MOVE {
                if self.catalog.monster_types[you].amorphous() {
                    self.you(
                        "try to ooze under the door, but can't squeeze your possessions through.",
                    );
                }
                if self.flags.autoopen
                    && self.context.action.run_mode == 0
                    && !self.hero.confusion()
                    && !self.hero.stunned()
                    && !self.hero.fumbling()
                {
                    let result = self.open_door_in_direction(Coord { x, y });
                    // Option `autounlock` may have queued a kick at the
                    // door. That is the next command if the door counts
                    // as opened.
                    let will_kick = result == crate::command::CommandResult::OK
                        && self.context.is_command_queued("kick");
                    self.context.action.door_opened = will_kick || !self.level.closed_door(x, y);
                    self.context.action.hero_moved =
                        hero_x != self.hero.position.x || hero_y != self.hero.position.y;
                } else if x == hero_x || y == hero_y {
                    if self.hero.blind()
                        || self.hero.stunned()
                        || self.current_attribute(nethack_data::tables::ids::A_DEX) < 10
                        || self.hero.fumbling()
                    {
                        if let Some(steed) = self.hero.steed {
                            let name = self.monster_name_your(steed);
                            self.you_cant(&format!("lead {name} through that closed door."));
                        } else {
                            self.print_message("Ouch!  You bump into a door.");
                            self.exercise(nethack_data::tables::ids::A_DEX, false);
                        }
                        // Use this move; running stops by hand.
                        self.context.action.door_opened = true;
                        self.context.action.hero_moved = true;
                        self.set_multi_turn(0);
                    } else {
                        self.print_message("That door is closed.");
                    }
                }
            } else if mode == TEST_TRAV || mode == TEST_TRAP {
                test_diagonal = true;
            }
            if !test_diagonal {
                return None;
            }
        }
        Some(test_diagonal)
    }

    /// Whether travel sees at (`x`, `y`) a known trap, or known water or lava
    /// that the hero cannot cross.
    /// C: hack.c:test_move()
    fn travel_sees_danger_at(&mut self, x: i16, y: i16) -> bool {
        let at = nethack_data::support::coord::Coord { x, y };
        if let Some(t) = self.level.trap_at(at) {
            let trap = &self.level.traps[t];
            if trap.seen && i32::from(trap.kind) != nethack_data::tables::ids::VIBRATING_SQUARE {
                return true;
            }
        }
        self.level.seen_angles_at(at) != 0
            && (self.is_pool(x, y) || self.level.is_lava(x, y))
            && (self.level.is_water_wall(x, y)
                || self.level.terrain_at(x, y) == Terrain::LavaWall
                || !(self.hero.levitation()
                    || self.flying()
                    || (if self.is_pool(x, y) {
                        self.known_water_walking()
                    } else {
                        self.known_lava_walking()
                            && self
                                .level
                                .is_lava(self.hero.position.x, self.hero.position.y)
                    })))
    }

    /// Whether travel would push a second boulder in a row from the boulder at
    /// (`hero_x`, `hero_y`), with no way through it.
    /// C: hack.c:test_move()
    fn second_boulder_blocks_travel(&mut self, hero_x: i16, hero_y: i16) -> bool {
        let you = self.hero.current_species;
        self.level.object_kind_at(
            &self.objects,
            nethack_data::tables::ids::BOULDER,
            hero_x,
            hero_y,
        ) && !self.hero.passes_walls()
            && !self.could_move_onto_boulder(hero_x, hero_y)
            && !(self.catalog.monster_types[you.index()].tunnels()
                && !self.catalog.monster_types[you.index()].needs_pick())
            && self
                .hero_extras
                .carrying(&self.objects, nethack_data::tables::ids::PICK_AXE)
                .is_none()
            && self
                .hero_extras
                .carrying(&self.objects, nethack_data::tables::ids::DWARVISH_MATTOCK)
                .is_none()
            && !self
                .hero_extras
                .carrying(&self.objects, nethack_data::tables::ids::WAN_DIGGING)
                .is_some_and(|o| {
                    !self.catalog.object_types.types[self.objects.get(o).kind.index()].name_known
                })
    }
}

impl Level {
    /// C: hack.c:may_dig()
    pub(crate) fn may_dig(&self, x: i16, y: i16) -> bool {
        use crate::dungeon::level::W_NONDIGGABLE;
        let t = self.terrain_at(x, y);
        let flags = self
            .cell(nethack_data::support::coord::Coord { x, y })
            .map_or(0, |c| c.door_flags);
        !((t <= Terrain::DrawbridgeWall || t == Terrain::Tree) && flags & W_NONDIGGABLE != 0)
    }
}

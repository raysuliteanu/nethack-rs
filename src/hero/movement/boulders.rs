// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from hack.c and trap.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Pushing boulders, and what they do in traps.
//! C: hack.c
//! C: trap.c

use super::BoulderInTrap;
use crate::dungeon::DungeonTopology;
use crate::dungeon::level::Level;
use crate::dungeon::level::{RoomKind, Terrain};
use crate::game::Hero;
use crate::game::{Game, MonsterId};
use crate::object::ObjectStore;
use nethack_data::support::coord::Coord;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::NO_MM_FLAGS;

impl Game {
    /// Pushes the boulders in the hero's way; negative if the hero cannot
    /// move there.
    /// C: hack.c:moverock()
    /// C: hack.c:moverock_done()
    pub(super) fn move_boulder(&mut self) -> i32 {
        let boulder_x = self.hero.position.x + self.hero.dx as i16;
        let boulder_y = self.hero.position.y + self.hero.dy as i16;
        let result = self.move_boulder_core(boulder_x, boulder_y);
        // As C's `moverock_done()`: normal xname() for the boulders again.
        let head = self.level.objects_at
            [boulder_x as usize * crate::dungeon::level::ROWNO + boulder_y as usize];
        for o in self.objects.next_here_chain(head) {
            if self.objects.get(o).kind == nethack_data::tables::ids::BOULDER {
                // C `next_boulder`, which shares `corpse_species`.
                self.objects.get_mut(o).corpse_species = 0;
            }
        }
        result
    }

    /// C: hack.c:moverock_core()
    fn move_boulder_core(&mut self, boulder_x: i16, boulder_y: i16) -> i32 {
        use nethack_data::tables::ids::BOULDER;
        let mut first_boulder = true;
        while let Some(object) = self.level.boulder_at(&self.objects, boulder_x, boulder_y) {
            if self.hero.blind()
                && crate::command::look::glyph_object(self.glyph_at(boulder_x, boulder_y))
                    != BOULDER
            {
                self.print_message("That feels like a boulder.");
                self.map_object(object, true);
                self.set_multi_turn(0);
                return -1;
            }
            // "next boulder" in xname() for all but the first.
            self.objects.get_mut(object).corpse_species = i32::from(!first_boulder);
            first_boulder = false;
            // Make sure the boulder shows as the top object.
            if Some(object)
                != self.level.objects_at
                    [boulder_x as usize * crate::dungeon::level::ROWNO + boulder_y as usize]
            {
                self.move_object(
                    object,
                    Coord {
                        x: boulder_x,
                        y: boulder_y,
                    },
                );
            }
            let beyond_x = self.hero.position.x + 2 * self.hero.dx as i16;
            let beyond_y = self.hero.position.y + 2 * self.hero.dy as i16;
            self.set_multi_turn(0);
            if self.context.action.no_pickup {
                let old_glyph = self.glyph_at(boulder_x, boulder_y);
                self.feel_location(boulder_x, boulder_y);
                if self.catalog.monster_types[self.hero.current_species.index()].throws_rocks() {
                    let how = self.hero_locomotion("step");
                    self.you(&format!("{how} over a boulder here."));
                    self.hero.sokoban_guilt(&self.topology);
                    return 0;
                }
                if self.could_move_onto_boulder(boulder_x, boulder_y) {
                    let how = if self.flying() { "over" } else { "against" };
                    self.you(&format!("squeeze yourself {how} the boulder."));
                    self.hero.sokoban_guilt(&self.topology);
                    return 0;
                }
                self.print_message("There is a boulder in your way.");
                if self.glyph_at(boulder_x, boulder_y) != old_glyph {
                    // Learning something takes the move.
                    self.context.action.door_opened = true;
                    self.context.action.hero_moved = true;
                }
                return -1;
            }
            if self.hero.levitation() || self.topology.is_named(self.hero.level, "air") {
                if self.hero.blind() {
                    self.feel_location(boulder_x, boulder_y);
                }
                let what = self.object_name(object);
                let what = self.catalog.the(&mut self.program, &what);
                self.you(&format!("don't have enough leverage to push {what}."));
                return -1;
            }
            if self.catalog.monster_types[self.hero.current_species.index()].is_very_small()
                && self.hero.steed.is_none()
            {
                if self.hero.blind() {
                    self.feel_location(boulder_x, boulder_y);
                }
                let what = self.object_name(object);
                self.print_message(&format!("You're too small to push that {what}."));
                return self.cannot_push(object, boulder_x, boulder_y);
            }
            let (dx, dy) = (self.hero.dx, self.hero.dy);
            if crate::dungeon::level::is_on_map(beyond_x, beyond_y)
                && !self.level.terrain_at(beyond_x, beyond_y).is_obstructed()
                && self.level.terrain_at(beyond_x, beyond_y) != Terrain::IronBars
                && (self.level.terrain_at(beyond_x, beyond_y) != Terrain::Door
                    || !(dx != 0 && dy != 0)
                    || self.doorless_door(beyond_x, beyond_y))
                && !self
                    .level
                    .object_kind_at(&self.objects, BOULDER, beyond_x, beyond_y)
            {
                let beyond_trap = self.level.trap_at(nethack_data::support::coord::Coord {
                    x: beyond_x,
                    y: beyond_y,
                });
                let monster = self.level.monster_at_position(beyond_x, beyond_y);
                let costly = self.is_costly_spot(boulder_x, boulder_y);
                // Sokoban boulders don't roll diagonally.
                if self.topology.in_sokoban(self.hero.level) && dx != 0 && dy != 0 {
                    if self.hero.blind() {
                        self.feel_location(boulder_x, boulder_y);
                    }
                    let what = self.object_name(object);
                    let what = self.catalog.the_upper(&mut self.program, &what);
                    let floor = self.surface(boulder_x, boulder_y);
                    self.print_message(&format!("{what} won't roll diagonally on this {floor}."));
                    return self.cannot_push(object, boulder_x, boulder_y);
                }
                let message = "You sense movement on the other side.";
                if self.revive_nasty(beyond_x, beyond_y, Some(message)) {
                    return -1;
                }
                if let Some(monster) = monster
                    && self.monster_blocks_boulder(monster, beyond_trap)
                {
                    self.report_monster_behind_boulder(
                        monster, object, boulder_x, boulder_y, beyond_x, beyond_y,
                    );
                    return self.cannot_push(object, boulder_x, boulder_y);
                }
                if self.level.closed_door(beyond_x, beyond_y) {
                    self.cannot_push_message(object, boulder_x, boulder_y);
                    return self.cannot_push(object, boulder_x, boulder_y);
                }
                // The boulder can move. Rumbling disturbs buried zombies.
                self.disturb_buried_zombies(boulder_x, boulder_y);
                if let Some(trap) = beyond_trap {
                    match self.boulder_enters_trap(object, trap, (boulder_x, boulder_y), costly) {
                        BoulderInTrap::Unaffected => {}
                        BoulderInTrap::Pushed => continue,
                        BoulderInTrap::Stopped => {
                            let more = self.level.object_kind_at(
                                &self.objects,
                                BOULDER,
                                boulder_x,
                                boulder_y,
                            );
                            return if more { -1 } else { 0 };
                        }
                    }
                }
                if self.boulder_hits_pool(object, beyond_x, beyond_y, true) {
                    continue;
                }
                // Relink at the top of the floor list so that the pile
                // order is kept when the level is restored.
                if Some(object) != self.level.floor_objects {
                    self.remove_object(object);
                    let (object_x, object_y) = (
                        self.objects.get(object).position.x,
                        self.objects.get(object).position.y,
                    );
                    self.place_object(object, object_x, object_y);
                }
                self.push_command(boulder_x, boulder_y, beyond_x, beyond_y, object, costly);
            } else {
                self.cannot_push_message(object, boulder_x, boulder_y);
                return self.cannot_push(object, boulder_x, boulder_y);
            }
        }
        0
    }

    /// Whether `monster` is in the way of a boulder pushed onto trap `trap`.
    /// C: hack.c:moverock_core()
    fn monster_blocks_boulder(&self, monster: MonsterId, trap: Option<usize>) -> bool {
        let in_pit = self.monsters.get(monster).trapped
            && trap
                .is_some_and(|t| crate::dungeon::trap::is_pit(i32::from(self.level.traps[t].kind)));
        !self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .noncorporeal()
            && !in_pit
    }

    /// C: hack.c:moverock_core()
    fn report_monster_behind_boulder(
        &mut self,
        monster: MonsterId,
        boulder: crate::game::ObjectId,
        boulder_x: i16,
        boulder_y: i16,
        beyond_x: i16,
        beyond_y: i16,
    ) {
        if self.hero.blind() {
            self.feel_location(boulder_x, boulder_y);
        }
        let what = self.object_name(boulder);
        let what = self.catalog.the(&mut self.program, &what);
        let mut told = true;
        if self.can_spot_monster(monster) {
            let who = self.a_monster_name(monster);
            self.print_message(&format!("There's {who} on the other side."));
        } else {
            self.you_hear(&format!("a monster behind {what}."));
            told = !self.hero.deaf();
            self.map_invisible(beyond_x, beyond_y);
        }
        if self.flags.verbose {
            let who = match self.hero.steed {
                Some(steed) => self.monster_name_your(steed),
                None => "you".to_owned(),
            };
            self.print_message(&if told {
                format!("Perhaps that's why {who} cannot move it.")
            } else {
                format!(
                    "{} cannot move {what}.",
                    crate::object::names::grammar::capitalized(who)
                )
            });
        }
    }

    /// Boulder `boulder`, pushed from `from`, enters trap `trap`; `costly` if
    /// it leaves a shop's floor.
    /// C: hack.c:moverock_core()
    /// C: hack.c:rock_disappear_msg()
    fn boulder_enters_trap(
        &mut self,
        boulder: crate::game::ObjectId,
        trap: usize,
        from: (i16, i16),
        costly: bool,
    ) -> BoulderInTrap {
        use crate::dungeon::trap::Launch;
        use nethack_data::tables::ids::*;
        let nethack_data::support::coord::Coord { x, y } = self.level.traps[trap].position;
        match i32::from(self.level.traps[trap].kind) {
            LANDMINE => {
                if self.rng.below(10) == 0 {
                    return BoulderInTrap::Unaffected;
                }
                self.extract_object(boulder);
                self.place_object(boulder, x, y);
                self.update_location(from.0, from.1);
                let bang = if !self.hero.deaf() || !self.hero.blind() {
                    "KAABLAMM!!"
                } else {
                    "Gadzooks"
                };
                let what = self.the_object_with_verb(boulder, Some("trigger"));
                let whose = if self.level.traps[trap].made_by_hero {
                    "your"
                } else {
                    "a"
                };
                self.print_message(&format!("{bang}!  {what} {whose} land mine."));
                self.blow_up_mine(trap);
                // If the boulder remains, it should fill the pit.
                let hero = self.hero.position;
                self.fill_pit(hero.x, hero.y);
                if self.display.vision.can_see_location(x, y) {
                    self.update_location(x, y);
                }
            }
            SPIKED_PIT | PIT => {
                self.extract_object(boulder);
                // To get the messages right, the pit is seen for now.
                if !self.hero.blind() {
                    let seen = self.display.vision.could_see_bits_at(x, y)
                        | crate::display::vision::IN_SIGHT;
                    self.display.vision.set_could_see_bits_at(x, y, seen);
                }
                if !self.floor_effects_with(boulder, x, y, "fall") {
                    self.place_object(boulder, x, y);
                }
                if self.level.monster_at_position(x, y).is_some() && !self.hero.blind() {
                    self.update_location(x, y);
                }
            }
            kind @ (HOLE | TRAPDOOR) => {
                if self.hero.blind() {
                    let what = self.object_name(boulder);
                    let what = self.catalog.the(&mut self.program, &what);
                    self.print_message(&format!("Kerplunk!  You no longer feel {what}."));
                } else {
                    let (verb, into, hole) = if kind == TRAPDOOR {
                        ("trigger", "", "trap door")
                    } else {
                        ("fall", " into", "hole")
                    };
                    let what = self.the_object_with_verb(boulder, Some(verb));
                    let plugs = self.objects.object_tense(&self.catalog, boulder, "plug");
                    let surface = self.surface(x, y);
                    self.print_message(&format!(
                        "{what}{into} and {plugs} a {hole} in the {surface}!"
                    ));
                }
                self.delete_trap(trap);
                self.use_up_count(boulder, 1);
                self.bury_objects(x, y);
                let cell = self
                    .level
                    .cell_mut(nethack_data::support::coord::Coord { x, y })
                    .expect("the boulder's trap is on the map");
                cell.door_flags &= !crate::dungeon::level::W_NONDIGGABLE;
                cell.can_dig = true;
                if self.display.vision.can_see_location(x, y) {
                    self.update_location(x, y);
                }
            }
            kind @ (LEVEL_TELEP | TELEP_TRAP) => {
                let here = self.hero.level;
                let mut depth = None;
                if kind == LEVEL_TELEP {
                    // If the trap doesn't work, skip the "disappears" message.
                    let to = self
                        .hero
                        .random_teleport_level(&self.topology, &mut self.rng);
                    if to == self.topology.depth(here) {
                        self.push_command(from.0, from.1, x, y, boulder, costly);
                        return BoulderInTrap::Pushed;
                    }
                    depth = Some(to);
                }
                let what = self.object_name(boulder);
                let what = self.catalog.the(&mut self.program, &what);
                if let Some(steed) = self.hero.steed {
                    let name = self.monster_name_your_upper(steed);
                    self.print_message(&format!(
                        "{name} pushes {what} and suddenly it disappears!"
                    ));
                } else {
                    self.you(&format!("push {what} and suddenly it disappears!"));
                }
                // C `next_boulder`, reset before moving it.
                self.objects.get_mut(boulder).corpse_species = 0;
                if let Some(depth) = depth {
                    if costly {
                        let peaceful = !self.level.traps[trap].seen;
                        self.steal_from_shop(boulder, x, y, peaceful, false);
                    }
                    self.extract_object(boulder);
                    self.add_to_migration(boulder);
                    let to = self.topology.get_level(here, depth);
                    let o = self.objects.get_mut(boulder);
                    o.position = Coord {
                        x: to.dungeon,
                        y: to.level,
                    };
                    o.worn_mask =
                        WornSlots::from_bits_retain(i64::from(crate::monster::items::MIGR_RANDOM));
                } else {
                    self.relocate_object(boulder);
                }
                self.see_trap(trap);
            }
            ROLLING_BOULDER_TRAP => {
                // The boulder continues until it reaches one of the trap's
                // launch spots or the edge of the map.
                let t = &self.level.traps[trap];
                let first = (t.launch.x, t.launch.y);
                let info = t.launch_info;
                let second = (
                    i16::from_le_bytes([info[0], info[1]]),
                    i16::from_le_bytes([info[2], info[3]]),
                );
                let (dx, dy) = (self.hero.dx as i16, self.hero.dy as i16);
                let mut to = (x, y);
                while crate::dungeon::level::is_on_map(to.0 + dx, to.1 + dy) {
                    to = (to.0 + dx, to.1 + dy);
                    if to == first || to == second {
                        break;
                    }
                }
                let what = self.the_object_with_verb(boulder, Some("suddenly roll"));
                self.print_message(&format!("{what} away from you!"));
                self.feel_trap(trap);
                let at = |(x, y)| nethack_data::support::coord::Coord { x, y };
                self.roll_boulder(at(from), at(to), Launch::Known);
            }
            _ => return BoulderInTrap::Unaffected,
        }
        BoulderInTrap::Stopped
    }

    /// Moves the boulder `object` from (`boulder_x`, `boulder_y`) to (`beyond_x`, `beyond_y`).
    /// C: hack.c:dopush()
    fn push_command(
        &mut self,
        boulder_x: i16,
        boulder_y: i16,
        beyond_x: i16,
        beyond_y: i16,
        object: crate::game::ObjectId,
        costly: bool,
    ) {
        let o_id = self.objects.get(object).id;
        if o_id != self.context.loop_state.pushed_boulder_id {
            self.context.loop_state.boulder_push_time = self.clock.moves + 1;
            self.context.loop_state.pushed_boulder_id = o_id;
        }
        let give_message = self.clock.moves > self.context.loop_state.boulder_push_time + 2
            || self.clock.moves < self.context.loop_state.boulder_push_time;
        let what = if give_message {
            let x = self.object_name(object);
            self.catalog.the(&mut self.program, &x)
        } else {
            String::new()
        };
        let easy_push = self.catalog.monster_types[self.hero.current_species.index()]
            .throws_rocks()
            || self.hero.steed.is_some();
        if let Some(steed) = self.hero.steed {
            if give_message {
                let name = self.monster_name_your_upper(steed);
                self.print_message(&format!("{name} moves {what}."));
            }
        } else if give_message {
            self.print_message(&format!(
                "With {} effort you move {what}.",
                if easy_push { "little" } else { "great" }
            ));
        }
        if !easy_push {
            self.exercise(nethack_data::tables::ids::A_STR, true);
        }
        self.context.loop_state.boulder_push_time = self.clock.moves;
        // Move the boulder after the message.
        if crate::display::glyph_is_invisible(
            self.level.memory[crate::dungeon::level::cell_index(beyond_x, beyond_y)].glyph,
        ) {
            self.unmap_object(beyond_x, beyond_y);
        }
        self.objects.get_mut(object).corpse_species = 0;
        self.move_object(
            object,
            Coord {
                x: beyond_x,
                y: beyond_y,
            },
        );
        if self.hero.blind() {
            self.feel_location(beyond_x, beyond_y);
            self.feel_location(boulder_x, boulder_y);
        } else {
            self.update_location(boulder_x, boulder_y);
        }
        // Maybe adjust bill if boulder was pushed across shop boundary.
        let unpaid = self.objects.get(object).unpaid;
        let now_costly = self.is_costly_spot(beyond_x, beyond_y);
        if costly && !now_costly {
            // Pushing from inside shop to its boundary (or free spot).
            self.add_to_bill(object, false, false, false);
        } else if !unpaid {
            // Nobody's business.
        } else if !costly
            && now_costly
            && let Some(shopkeeper) =
                self.shopkeeper_of(self.level.shop_room_at(beyond_x, beyond_y))
            && self.monsters.bill_index(object, shopkeeper).is_some()
        {
            self.take_off_bill(object, shopkeeper);
        } else if let Some(shopkeeper) = self.owner_of(object, boulder_x, boulder_y)
            && !self
                .level
                .in_rooms(beyond_x, beyond_y, Some(RoomKind::Shop))
                .contains(&(self.monsters.shop_of(shopkeeper).shop_room as u8))
        {
            // Once the boulder is fully out of the shop, switch it to
            // stolen.
            self.steal_from_shop(object, boulder_x, boulder_y, true, false);
        }
    }

    /// C: hack.c:cannot_push_msg()
    fn cannot_push_message(
        &mut self,
        object: crate::game::ObjectId,
        boulder_x: i16,
        boulder_y: i16,
    ) {
        let x = self.object_name(object);
        let what = self.catalog.the(&mut self.program, &x);
        if let Some(steed) = self.hero.steed {
            let name = self.monster_name_your_upper(steed);
            self.print_message(&format!("{name} tries to move {what}, but cannot."));
        } else {
            self.you(&format!("try to move {what}, but in vain."));
        }
        if self.hero.blind() {
            self.feel_location(boulder_x, boulder_y);
        }
    }

    /// The boulder won't move: maybe the hero can get past it anyway.
    /// C: hack.c:cannot_push()
    fn cannot_push(
        &mut self,
        object: crate::game::ObjectId,
        boulder_x: i16,
        boulder_y: i16,
    ) -> i32 {
        if self.catalog.monster_types[self.hero.current_species.index()].throws_rocks() {
            // Similar exception as when lifting one.
            let can_pick_up = !self.topology.in_sokoban(self.hero.level)
                && (self.hero_extras.inventory_count(&self.objects, false) < 52
                    || self
                        .hero_extras
                        .carrying(&self.objects, nethack_data::tables::ids::BOULDER)
                        .is_none());
            let will_pick_up = can_pick_up
                && self.flags.autopickup
                && !self.context.action.no_pickup
                && self.autopickup_test_object(object);
            if let Some(steed) = self.hero.steed
                && self.hero.weapon_skills[nethack_data::tables::ids::P_RIDING.index()].skill
                    < nethack_data::tables::ids::P_BASIC.into()
            {
                let verb = if will_pick_up {
                    "pick up"
                } else {
                    "push aside"
                };
                let boulder = self.object_name(object);
                let boulder = self.catalog.the(&mut self.program, &boulder);
                let steed = self.monster_name_your(steed);
                self.you(&format!(
                    "aren't skilled enough to {verb} {boulder} from {steed}."
                ));
                return 0;
            }
            let how = if will_pick_up {
                "easily pick it up"
            } else {
                "maneuver over it"
            };
            let could = if can_pick_up && !will_pick_up {
                " and could pick it up"
            } else {
                ""
            };
            self.print_message(&format!("However, you {how}{could}."));
            self.hero.sokoban_guilt(&self.topology);
            return 0;
        }
        if self.could_move_onto_boulder(boulder_x, boulder_y) {
            self.print_message("However, you can squeeze yourself into a small opening.");
            self.hero.sokoban_guilt(&self.topology);
            0
        } else {
            -1
        }
    }

    /// Revives Riders' corpses at (`x`, `y`) when a boulder would land on them,
    /// with `message`: whether any were.
    /// C: hack.c:revive_nasty()
    pub(crate) fn revive_nasty(&mut self, x: i16, y: i16, message: Option<&str>) -> bool {
        use nethack_data::tables::ids::{CORPSE, PM_WIZARD_OF_YENDOR};
        let mut revived = false;
        let head = self.level.objects_at[x as usize * crate::dungeon::level::ROWNO + y as usize];
        for corpse in self.objects.next_here_chain(head) {
            let object = self.objects.get(corpse);
            let species = object.corpse_species;
            if object.kind != CORPSE
                || !(self.catalog.monster_types[species as usize].is_rider()
                    || species == i32::from(PM_WIZARD_OF_YENDOR.0))
            {
                continue;
            }
            // Move any living monster already at that location.
            if let Some(monster) = self.level.monster_at_position(x, y) {
                self.move_monster_aside(monster, Coord { x, y });
            }
            if let Some(message) = message {
                self.message_no_repeat(message);
            }
            revived = self.revive_corpse(corpse);
        }
        // This location might not be safe; if not, move revived monster.
        if revived
            && let Some(monster) = self.level.monster_at_position(x, y)
            && {
                let m = self.monsters.get(monster).clone();
                !self.good_position(x, y, Some(&m), NO_MM_FLAGS)
            }
        {
            self.move_monster_aside(monster, Coord { x, y });
        }
        revived
    }

    /// `monster` goes from `at` to a place near it.
    fn move_monster_aside(&mut self, monster: MonsterId, at: Coord) {
        let species = self.monsters.get(monster).species;
        if let Some(at) = self.nearby_position(at, species) {
            self.relocate_monster_to(monster, at);
        }
    }

    /// Moves object `object` on the floor to `old_position`.
    /// C: hack.c:movobj()
    pub(crate) fn move_object(&mut self, object: crate::game::ObjectId, old_position: Coord) {
        let Coord { x: old_x, y: old_y } = old_position;
        self.remove_object(object);
        let (x, y) = (
            self.objects.get(object).position.x,
            self.objects.get(object).position.y,
        );
        self.maybe_unhide_at(x, y);
        self.update_location(x, y);
        self.place_object(object, old_x, old_y);
        self.update_location(old_x, old_y);
    }
}

impl Hero {
    /// Breaking Sokoban's rules costs luck.
    /// C: trap.c:sokoban_guilt()
    pub(crate) fn sokoban_guilt(&mut self, topology: &DungeonTopology) {
        if topology.in_sokoban(self.level) {
            self.conduct.sokoban_cheats += 1;
            self.change_luck(-1);
        }
    }
}

impl Level {
    /// The first boulder at (`boulder_x`, `boulder_y`).
    pub(crate) fn boulder_at(
        &self,
        objects: &ObjectStore,
        boulder_x: i16,
        boulder_y: i16,
    ) -> Option<crate::game::ObjectId> {
        let head =
            self.objects_at[boulder_x as usize * crate::dungeon::level::ROWNO + boulder_y as usize];
        objects
            .next_here_chain(head)
            .into_iter()
            .find(|&o| objects.get(o).kind == nethack_data::tables::ids::BOULDER)
    }
}

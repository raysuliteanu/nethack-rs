// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from spell.c, mklev.c, hack.c, apply.c and
// mkroom.c. The Git history records each change and its date.
//
// Copyright (c) M. Stephenson 1988
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Alex Smith, 2017.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! The invocation that opens the way to Moloch's Sanctum, and the Bell of
//! Opening and the Book of the Dead, which it needs.
//!
//! C: spell.c
//! C: mklev.c

use crate::display::vision::{COULD_SEE, IN_SIGHT};
use crate::dungeon::level::{Level, Terrain};
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::body_parts::{FOOT, SPINE};
use crate::object::ObjectStore;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ids::*;

/// C: ACH_INVK
const ACHIEVEMENT_INVOCATION: i8 = 5;

impl Game {
    /// Whether `at` is where the invocation is to be performed.
    /// C: hack.c:invocation_pos()
    pub(super) fn is_invocation_spot(&self, at: Coord) -> bool {
        self.topology.is_invocation_level(self.hero.level)
            && self.level.invocation_position == Some(at)
    }

    /// Whether the hero is where the invocation is still to be performed.
    fn hero_can_invoke(&self) -> bool {
        let Coord { x, y } = self.hero.position;
        self.is_invocation_spot(Coord { x, y }) && self.level.stairway_at(x, y).is_none()
    }

    /// A clue when the hero is on the vibrating square.
    /// C: hack.c:invocation_message()
    pub(crate) fn invocation_message(&mut self) {
        if !self.hero_can_invoke() {
            return;
        }
        let candelabrum = self
            .hero_extras
            .carrying(&self.objects, CANDELABRUM_OF_INVOCATION);
        self.set_multi_turn(0); // Stop running or travelling.
        let place = if let Some(steed) = self.hero.steed {
            format!("beneath {}", self.monster_name_your(steed))
        } else if self.hero.levitation() || self.flying() {
            "beneath you".to_owned()
        } else {
            let feet =
                crate::object::names::grammar::plural(self.hero.body_part(&self.catalog, FOOT));
            format!("under your {feet}")
        };
        self.you_feel(&format!("a strange vibration {place}."));
        self.hero.events.felt_vibration = true;
        if let Some(candelabrum) =
            candelabrum.filter(|&o| self.objects.is_lit_with_seven_candles(o))
        {
            let what = self.object_name(candelabrum);
            let what = self.catalog.the_upper(&mut self.program, &what);
            let how = if self.hero.blind() {
                "throbs palpably"
            } else {
                "glows with a strange light"
            };
            self.print_message(&format!("{what} {how}!"));
        }
    }

    /// The hero rings `bell`, a Bell of Opening with charges left.
    /// C: apply.c:use_bell()
    pub(super) fn ring_bell_of_opening(&mut self, bell: ObjectId) {
        let (mut learned, mut wakes) = (false, false);
        self.consume_object_charge(bell);
        let o = self.objects.get(bell);
        let (cursed, blessed) = (o.cursed, o.blessed);
        if self.hero.swallowed {
            if cursed {
                self.print_message("Nothing happens.");
            } else {
                self.open_everything_near();
            }
        } else if cursed {
            self.make_undead(false);
            wakes = true;
        } else if self.hero_can_invoke() {
            let issues = self.the_object_with_verb(bell, Some("issue"));
            self.print_message(&format!("{issues} an unsettling shrill sound..."));
            self.objects.get_mut(bell).age = self.clock.moves;
            (learned, wakes) = (true, true);
        } else if blessed {
            let mut opened = 0;
            if self.hero_extras.worn.chain.is_some() {
                self.unpunish();
                opened = 1;
            } else if self.hero.trap_turns != 0
                && self.hero.trap_type == crate::dungeon::trap::HOLD_BURIED_BALL
            {
                self.buried_ball_to_freedom();
                opened = 1;
            }
            opened += self.open_everything_near();
            learned = opened != 0;
            self.print_message(match opened {
                0 => "Nothing happens.",
                1 => "Something opens...",
                _ => "Things open around you...",
            });
        } else if self.find_hidden() != 0 {
            learned = true;
        } else {
            self.print_message("Nothing happens.");
        }
        if learned {
            self.learn_bell_of_opening(bell);
        }
        if wakes {
            self.wake_nearby_monsters(true);
        }
    }

    /// The hero finds out what `bell` is.
    /// C: apply.c:use_bell()
    pub(super) fn learn_bell_of_opening(&mut self, bell: ObjectId) {
        self.make_known(BELL_OF_OPENING);
        self.objects.get_mut(bell).known = true;
    }

    /// Makes undead around the hero, from corpses there if `from_corpses`.
    /// C: mkroom.c:mkundead()
    fn make_undead(&mut self, from_corpses: bool) {
        let Coord { x, y } = self.hero.position;
        let difficulty = (self.hero.level_difficulty(&self.topology) + 1) / 10;
        for _ in 0..difficulty + self.rng.roll(5) {
            let Some(species) = self.morgue_monster() else {
                continue;
            };
            let Some(at) = self.nearby_position(Coord { x, y }, species) else {
                continue;
            };
            if from_corpses
                && let Some(corpse) =
                    self.level
                        .first_object_of_kind_at(&self.objects, CORPSE, at.x, at.y)
                && self.revive(corpse, false).is_some()
            {
                continue;
            }
            self.make_monster(Some(species), at, NO_MINVENT);
        }
        self.level.graveyard = true; // Reduced chance for undead corpse.
    }

    /// The hero has read `book`, the Book of the Dead.
    /// C: spell.c:deadbook()
    pub(crate) fn read_book_of_the_dead(&mut self, book: ObjectId) {
        self.you("turn the pages of the Book of the Dead...");
        self.make_known(SPE_BOOK_OF_THE_DEAD);
        self.observe_object(book); // In case blind now and hasn't been seen yet.
        // Need `known` to avoid "_a_ Book of the Dead".
        self.objects.get_mut(book).known = true;
        let (cursed, blessed) = {
            let o = self.objects.get(book);
            (o.cursed, o.blessed)
        };
        if self.hero_can_invoke() {
            if cursed {
                self.print_message_the(if self.hero.blind() {
                    "Book seems to be ignoring you!"
                } else {
                    "runes appear scrambled.  You can't read them!"
                });
                return;
            }
            let held = self.hero.special_items;
            if !held.bell || !held.menorah {
                let spine = self.hero.body_part(&self.catalog, SPINE);
                self.print_message(&format!("A chill runs down your {spine}."));
                if !held.bell {
                    self.you_hear("a faint chime...");
                }
                if !held.menorah {
                    self.print_message("Vlad's doppelganger is amused.");
                }
                return;
            }
            let (mut candles_burn, mut bell_rung, mut any_cursed) = (false, false, false);
            for object in self.objects.object_chain(self.hero_extras.inventory) {
                let o = self.objects.get(object);
                let ready = match o.kind {
                    CANDELABRUM_OF_INVOCATION if self.objects.is_lit_with_seven_candles(object) => {
                        &mut candles_burn
                    }
                    // The hero rang it recently.
                    BELL_OF_OPENING if self.clock.moves - o.age < 5 => &mut bell_rung,
                    _ => continue,
                };
                if o.cursed {
                    any_cursed = true;
                } else {
                    *ready = true;
                }
            }
            if any_cursed {
                self.print_message_the("invocation fails!");
                self.print_message("At least one of your relics is cursed...");
                return;
            }
            if candles_burn && bell_rung {
                // Time until the Wizard next intervenes.
                let soon = self.rng.dice(2, 6) as u32;
                self.open_way_to_sanctum();
                self.hero.events.invoked = true;
                self.record_achievement(ACHIEVEMENT_INVOCATION);
                // As if the Wizard were dead.
                self.hero.events.demigod = true;
                let countdown = &mut self.hero.intervention_countdown;
                if *countdown == 0 || *countdown > soon {
                    *countdown = soon;
                }
                return;
            }
            // At least one relic not prepared properly.
            self.you("have a feeling that something is amiss...");
            self.raise_dead();
        } else if cursed {
            self.raise_dead();
        } else if blessed {
            for monster in self.monsters.monster_chain(self.level.monsters) {
                self.book_pacifies_undead(monster);
            }
        } else {
            match self.rng.below(3) {
                0 => self.your("ancestors are annoyed with you!"),
                1 => self.print_message_the("headstones in the cemetery begin to move!"),
                _ => self.print_message("Oh my!  Your name appears in the book!"),
            }
        }
    }

    /// The Book of the Dead raises the dead.
    /// C: spell.c:deadbook()
    fn raise_dead(&mut self) {
        self.you("raised the dead!");
        let Coord { x, y } = self.hero.position;
        // First maybe place a dangerous adversary.
        if self.rng.below(3) == 0 {
            let adversary = self
                .make_monster(Some(PM_MASTER_LICH), Coord { x, y }, NO_MINVENT)
                .or_else(|| self.make_monster(Some(PM_NALFESHNEE), Coord { x, y }, NO_MINVENT));
            if let Some(adversary) = adversary {
                self.monsters.get_mut(adversary).peaceful = false;
                self.set_malign(adversary);
            }
        }
        // Next handle the effect on things the hero is carrying.
        self.unturn_dead(None);
        // Last place some monsters around the hero.
        self.make_undead(true);
    }

    /// The blessed Book of the Dead calms or tames `monster`, if undead.
    /// C: spell.c:deadbook_pacify_undead()
    fn book_pacifies_undead(&mut self, monster: MonsterId) {
        if self.monsters.get(monster).is_dead() {
            return;
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let (x, y) = {
            let m = self.monsters.get(monster);
            (m.position.x, m.position.y)
        };
        if !(t.is_undead() || self.monsters.get(monster).is_vampire_shapeshifter())
            || !self.display.vision.can_see_location(x, y)
        {
            return;
        }
        self.monsters.get_mut(monster).peaceful = true;
        let same_side =
            i32::from(t.alignment).signum() == i32::from(self.hero.alignment.kind).signum();
        if same_side && self.hero.distance_to(x, y) < 4 {
            let tameness = self.monsters.get(monster).tameness;
            if tameness == 0 {
                self.tame_monster(monster, None, true);
            } else if tameness < 20 {
                self.monsters.get_mut(monster).tameness += 1;
            }
        } else {
            self.monster_flees(monster, 0, false, true);
        }
    }

    /// The invocation succeeds: makes a stairway down, with fire and a moat
    /// around it.
    /// C: mklev.c:mkinvokearea()
    fn open_way_to_sanctum(&mut self) {
        // Slightly odd if levitating, but not wrong.
        self.print_message_the("floor shakes violently under you!");
        let center = self
            .level
            .invocation_position
            .expect("invoke() checked that the hero is on the invocation position");
        let breaks = |g: &Game, places: &[Coord]| {
            places.iter().any(|at| g.level.invocation_breaks_wall(*at))
        };
        let near_walls = breaks(self, &[center])
            || (1..7).any(|distance| {
                let (rows, columns) = invocation_ring(center, distance);
                breaks(self, &rows) || breaks(self, &columns)
            });
        if near_walls {
            self.print_message_the("walls around you begin to bend and crumble!");
        }
        let messages = self.interface.windows.message;
        self.window.display_window(messages, true);

        // Any trap hero is stuck in will be going away now.
        if self.hero.trap_turns != 0 {
            if self.hero.trap_type == crate::dungeon::trap::HOLD_BURIED_BALL {
                self.buried_ball_to_punishment();
            }
            self.free_hero_from_trap(false);
        }

        self.change_invocation_place(center, 0); // Middle, before placing stairs.
        for distance in 1..7 {
            let (rows, columns) = invocation_ring(center, distance);
            for at in rows.into_iter().chain(columns) {
                self.change_invocation_place(at, distance);
            }
            self.flush_screen(true); // Make sure the new glyphs show up.
            self.window.delay_output();
        }

        self.you("are standing at the top of a stairwell leading down!");
        let Coord { x, y } = self.hero.position;
        self.place_stairs(Coord { x, y }, false, false);
        self.update_location(x, y);
        self.display.vision.full_recalc = true; // Everything changed.
    }

    /// Changes the terrain at `at`, `distance` steps from the new stairs.
    /// C: mklev.c:mkinvpos()
    fn change_invocation_place(&mut self, at: Coord, distance: i16) {
        let Coord { x, y } = at;
        // Clip at existing map borders if necessary.
        if !(2..=self.level_generation.maze_max_x).contains(&x)
            || !(2..=self.level_generation.maze_max_y).contains(&y)
        {
            // Outermost 2 columns and/or rows may be truncated due to edge.
            if distance < 7 - 2 {
                let text = format!("mkinvpos: <{x},{y}> ({distance}) off map edge!");
                // Off the map, as from a damaged file's invocation position.
                if !crate::dungeon::level::is_on_map(x, y) {
                    crate::end_of_game::game_panic(text);
                }
                self.impossible(&text);
            }
            return;
        }
        if let Some(trap) = self.level.trap_at(at) {
            self.delete_trap(trap);
        }
        // Clear boulders; leave some rocks for non-{moat|trap} locations.
        let mut makes_rocks = !matches!(distance, 1 | 4 | 5);
        while let Some(boulder) = self
            .level
            .first_object_of_kind_at(&self.objects, BOULDER, x, y)
        {
            if makes_rocks {
                self.fracture_rock(boulder);
                makes_rocks = false; // Don't bother with more rocks.
            } else {
                self.extract_object(boulder);
                self.delete_object(boulder, None);
            }
        }

        // Fake out saved state.
        let memory = &mut self.level.memory[crate::dungeon::level::cell_index(x, y)];
        memory.seen_angles = 0;
        memory.was_lit = true;
        let cell = self
            .level
            .cell_mut(at)
            .expect("the invocation area around the vibrating square lies on the map");
        cell.door_flags = 0;
        if distance < 6 {
            cell.lit = true;
        }
        cell.horizontal = false;
        // Short-circuit vision recalc.
        let sight = if distance < 6 {
            IN_SIGHT | COULD_SEE
        } else {
            COULD_SEE
        };
        self.display.vision.set_could_see_bits_at(x, y, sight);

        match distance {
            // Fire traps.
            1 => {
                if !self.is_pool(x, y) {
                    self.level
                        .cell_mut(at)
                        .expect("the invocation area around the vibrating square lies on the map")
                        .terrain = Terrain::Room;
                    if let Some(trap) = self.make_trap(at, FIRE_TRAP) {
                        self.level.traps[trap].seen = true;
                    }
                }
            }
            // Pools (aka a wide moat). No kelp!
            4 | 5 => {
                self.level
                    .cell_mut(at)
                    .expect("the invocation area around the vibrating square lies on the map")
                    .terrain = Terrain::Moat
            }
            // Room locations, lit but for the outermost.
            _ => {
                self.level
                    .cell_mut(at)
                    .expect("the invocation area around the vibrating square lies on the map")
                    .terrain = Terrain::Room
            }
        }

        if let Some(monster) = self.level.monster_at_position(x, y) {
            // Wake up mimics, don't want to deal with them blocking vision.
            if self.monsters.get(monster).appearance_type != 0 {
                self.reveal_mimic(monster);
            }
            if self.level.trap_at(at).is_some() {
                self.trigger_monster_trap(monster, 0);
            } else {
                self.monster_in_liquid(monster);
            }
        }
        if self.does_block(x, y) == 0 {
            self.display.unblock_point(x, y); // Make sure vision knows location is open.
        }
        // Display new value of position; could have a monster/object on it.
        self.update_location(x, y);
    }
}

/// The places `distance` steps out from `center`, in the order in which
/// the invocation changes them. The area is wider than it is high.
/// C: mklev.c:mkinvokearea()
fn invocation_ring(center: Coord, distance: i16) -> (Vec<Coord>, Vec<Coord>) {
    let half_width = distance;
    let half_height = if distance >= 3 {
        distance - 1
    } else {
        distance
    };
    // Saturating: a damaged file's center can be anywhere, and every place
    // past i16 is as far off the map as C's wrapped coordinates.
    let (left, right) = (
        center.x.saturating_sub(half_width),
        center.x.saturating_add(half_width),
    );
    let (top, bottom) = (
        center.y.saturating_sub(half_height),
        center.y.saturating_add(half_height),
    );
    let rows = if distance == 3 {
        Vec::new()
    } else {
        (left + 1..right)
            .flat_map(|x| [Coord { x, y: top }, Coord { x, y: bottom }])
            .collect()
    };
    let columns = (top..=bottom)
        .flat_map(|y| [Coord { x: left, y }, Coord { x: right, y }])
        .collect();
    (rows, columns)
}

impl ObjectStore {
    fn is_lit_with_seven_candles(&self, candelabrum: ObjectId) -> bool {
        let o = self.get(candelabrum);
        o.special == 7 && o.lit
    }
}

impl Level {
    /// Whether `at` is a wall that the invocation would bring down.
    /// C: mklev.c:mkinvk_check_wall()
    fn invocation_breaks_wall(&self, at: Coord) -> bool {
        let Coord { x, y } = at;
        crate::dungeon::level::is_on_map(x, y) && {
            let terrain = self.terrain_at(x, y);
            terrain <= Terrain::DrawbridgeWall || terrain == Terrain::IronBars
        }
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::path::Path;

    use crate::interface::window::HeadlessWindowPort;
    use crate::program::startup::StartupOptions;
    use nethack_data::support::coord::Coord;

    /// What the invocation panics with around `center`, which only a damaged
    /// save file puts near or past the edge of the map.
    fn invocation_panic(center: Coord) -> Option<String> {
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
        game.level.invocation_position = Some(center);
        let failure = catch_unwind(AssertUnwindSafe(|| game.open_way_to_sanctum())).err()?;
        failure.downcast_ref::<String>().cloned()
    }

    /// C panics where the area leaves the map, close enough to the stairs.
    #[test]
    fn an_invocation_off_the_map_panics_as_c_does() {
        let at = |x, y| Coord { x, y };
        assert_eq!(
            invocation_panic(at(1, 1)).as_deref(),
            Some("mkinvpos: <0,0> (1) off map edge!")
        );
        assert_eq!(
            invocation_panic(at(i16::MAX, 5)).as_deref(),
            Some("mkinvpos: <32767,5> (0) off map edge!")
        );
    }
}

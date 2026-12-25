// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from do.c, mklev.c, stairs.c and dungeon.c.
// The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Alex Smith, 2017.
// Copyright (c) 2024 by Pasi Kallinen
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Changing levels without play: making each level as `go_to_level()` does,
//! so that a whole dungeon can be built in one game. The hero's arrival
//! is in `action/stairs.rs`.
//! C: do.c

use std::path::Path;

use crate::dungeon::LevelAddress;
use crate::end_of_game::game_panic;
use crate::game::Game;
use crate::level_generation::LevelGenerationError;
use nethack_data::rng::{GamePhase, RngStream};

impl Game {
    /// Makes a new level for the hero's level: C reseeds both RNG streams
    /// before and after, when it has a strong seed, given here as
    /// `strong_seed`.
    /// C: mklev.c:mklev()
    pub fn make_level(
        &mut self,
        data_dir: &Path,
        strong_seed: Option<u64>,
    ) -> Result<(), LevelGenerationError> {
        let reseed = |game: &mut Game| {
            if let Some(seed) = strong_seed {
                game.rng.reseed_random(RngStream::Core, true, || seed);
                game.rng.reseed_random(RngStream::Display, true, || seed);
            }
        };
        reseed(self);
        self.rng.report_phase(GamePhase::LevelCreationBegins);
        self.dungeon_state.seen_level(self.hero.level);
        if self.find_bones() {
            return Ok(());
        }
        self.level_generation.making_level = true;
        self.generate_level(data_dir)?;
        self.level_finalize_topology();
        self.rng.report_phase(GamePhase::LevelCreationEnds);
        reseed(self);
        Ok(())
    }

    /// Leaves the current level for a new one at `new_level` and makes it,
    /// as `go_to_level()` does before the hero arrives. The level left is
    /// freed rather than saved, and C's checks on the way (the Amulet for
    /// the endgame, the quest leader's leave, the tutorial's start) and the
    /// pets that follow belong to play.
    /// C: do.c:goto_level(), up to mklev().
    pub fn go_to_new_level(
        &mut self,
        data_dir: &Path,
        new_level: LevelAddress,
        strong_seed: Option<u64>,
    ) -> Result<(), LevelGenerationError> {
        // Entering the endgame or leaving the tutorial, there is no way
        // back: the other dungeons' themed rooms and migrations go.
        let hero_level = self.hero.level;
        let tutorial = self.topology.special_dungeons.tutorial;
        let new_dungeon = hero_level.dungeon != new_level.dungeon;
        let leaving_tutorial = new_dungeon
            && !self.topology.in_endgame(new_level)
            && new_level.dungeon != tutorial
            && hero_level.dungeon == tutorial;
        let cant_go_back = (new_dungeon && self.topology.in_endgame(new_level)) || leaving_tutorial;
        if cant_go_back {
            if leaving_tutorial {
                self.level_generation
                    .free_lua_themes(&self.topology, None, true);
            } else {
                let astral = self.topology.named_levels["astral"].dungeon as usize;
                self.level_generation
                    .free_lua_themes(&self.topology, Some(astral), false);
            }
        }
        self.save_level_and_free();
        if cant_go_back {
            // C also deletes the level files and forgets their overview.
            self.discard_migrations();
        }
        self.hero.level = new_level;
        // How deep the hero has been in this dungeon.
        let builds_up = self.topology.builds_up(new_level);
        let reached = &mut self.topology.dungeons[new_level.dungeon as usize].deepest_reached;
        if !builds_up {
            if new_level.level > *reached {
                *reached = new_level.level;
            }
        } else if *reached == 0 || new_level.level < *reached {
            *reached = new_level.level;
        }
        // The stairs went with the old level; the arrival areas reset.
        self.level_extras.up_destination = Default::default();
        self.level_extras.down_destination = Default::default();
        self.make_level(data_dir, strong_seed)
    }

    /// Puts the hero on the up stairs, as on starting a game. Falls
    /// back on special stairs or a random spot.
    /// C: stairs.c:u_on_upstairs()
    pub fn hero_on_up_stairs(&mut self) {
        let stairs = self.level.stairs.iter().find(|s| s.up).map(|s| s.position);
        match stairs {
            Some(at) => self.hero_on_new_position(at.x, at.y),
            None => self.hero_on_special_stairs(false),
        }
    }

    /// Puts the hero at (`x`, `y`): on a new level the hero remembers the
    /// spot, on the same level nearby objects may be recognized.
    /// C: dungeon.c:u_on_newpos()
    pub(crate) fn hero_on_new_position(&mut self, x: i16, y: i16) {
        if !crate::dungeon::level::is_on_map(x, y) {
            use crate::dungeon::level::{COLNO, ROWNO};
            let text = format!("u_on_newpos: trying to place hero off map <{x},{y}>");
            if x < 0 || y < 0 || x > COLNO as i16 - 1 || y > ROWNO as i16 - 1 {
                game_panic(&text);
            }
            self.impossible(&text);
        }
        self.hero.position = nethack_data::support::coord::Coord { x, y };
        self.bring_into_view(x, y);
        self.hero.undetected = false;
        self.monsters.steed_shares_position(&self.hero);
        if self.hero.level != self.hero.previous_level {
            self.hero.previous_position.x = x;
            self.hero.previous_position.y = y;
            self.map_location(x, y, false);
            // No terrain type.
            self.options.instance_flags.terrain_type = 37;
        } else if !self.hero.blind() && !self.hero.hallucination() && !self.hero.swallowed {
            // Close enough to generic objects to see what they are.
            self.see_nearby_objects();
        }
        self.earth_sense();
    }

    /// A dwarf senses buried objects underfoot.
    /// C: dungeon.c:earth_sense()
    fn earth_sense(&mut self) {
        if self.hero_extras.race.species != nethack_data::tables::ids::PM_DWARF
            || self.hero.is_polymorphed()
        {
            return;
        }
        let level = self.hero.properties[nethack_data::tables::ids::LEVITATION];
        let flying_property = self.hero.properties[nethack_data::tables::ids::FLYING];
        let levitating =
            (level.intrinsic != 0 || !level.extrinsic.is_empty()) && level.blocked.is_empty();
        let flying = (flying_property.intrinsic != 0 || !flying_property.extrinsic.is_empty())
            && flying_property.blocked.is_empty();
        if levitating || flying || self.hero.steed.is_some() {
            return;
        }
        let position = self.hero.position;
        let terrain = self
            .level
            .cell(position)
            .expect("the hero is on the map: the save codec checks the hero's position")
            .terrain;
        if terrain != crate::dungeon::level::Terrain::Corridor
            && terrain != crate::dungeon::level::Terrain::Room
        {
            return;
        }
        let buried_here = self
            .objects
            .object_chain(self.level.buried_objects)
            .into_iter()
            .any(|o| {
                let item = self.objects.get(o);
                item.position.x == position.x && item.position.y == position.y
            });
        if buried_here {
            let feet = crate::object::names::grammar::plural(
                self.hero
                    .body_part(&self.catalog, crate::monster::body_parts::FOOT),
            );
            self.you(&format!("sense something below your {feet}."));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::path::Path;

    use crate::interface::window::HeadlessWindowPort;
    use crate::program::startup::StartupOptions;

    /// Column 0 is in C's map arrays but not on its map: C reports it and
    /// goes on, as a damaged file can make it do.
    #[test]
    fn a_hero_put_in_column_0_is_reported_as_c_does() {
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
        let placed = catch_unwind(AssertUnwindSafe(|| game.hero_on_new_position(0, 5)));
        assert!(placed.is_ok(), "C goes on after impossible()");
        assert_eq!((game.hero.position.x, game.hero.position.y), (0, 5));
        let ended = catch_unwind(AssertUnwindSafe(|| game.hero_on_new_position(-1, 5)));
        assert!(ended.is_err(), "C panics for a place past its arrays");
    }
}

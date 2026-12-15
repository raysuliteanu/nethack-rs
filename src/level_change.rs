//! Changing levels without play: making each level as `go_to_level()` does,
//! so that a whole dungeon can be built in one game. The hero's arrival
//! is in `stairs_and_dropping.rs`.

use std::path::Path;

use crate::dungeon::LevelAddress;
use crate::game::Game;
use crate::level_generation::LevelGenerationError;
use crate::rng::RngStream;

impl Game {
    /// Makes a new level for the hero's level: C reseeds both RNG streams
    /// before and after, when it has a strong seed, given here as
    /// `strong_seed`. C also starts the level's overview entry, which the
    /// port does not keep yet.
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
        self.rng.trace_mark("begin mklev");
        if self.getbones_from_empty_playground() {
            return Ok(());
        }
        self.making_level = true;
        self.generate_level(data_dir)?;
        self.level_finalize_topology();
        self.rng.trace_mark("end mklev");
        reseed(self);
        Ok(())
    }

    /// Leaves the current level for a new one at `newlevel` and makes it,
    /// as `go_to_level()` does before the hero arrives. The level left is
    /// freed rather than saved, and C's checks on the way (the Amulet for
    /// the endgame, the quest leader's leave, the tutorial's start) and the
    /// pets that follow belong to play.
    /// C: do.c:goto_level(), up to mklev().
    pub fn goto_new_level(
        &mut self,
        data_dir: &Path,
        newlevel: LevelAddress,
        strong_seed: Option<u64>,
    ) -> Result<(), LevelGenerationError> {
        // Entering the endgame or leaving the tutorial, there is no way
        // back: the other dungeons' themed rooms and migrations go.
        let uz = self.hero.level;
        let tutorial = self.topology.special_dungeons.tutorial;
        let newdungeon = uz.dungeon != newlevel.dungeon;
        let leaving_tutorial = newdungeon
            && !self.topology.in_endgame(newlevel)
            && newlevel.dungeon != tutorial
            && uz.dungeon == tutorial;
        let cant_go_back = (newdungeon && self.topology.in_endgame(newlevel)) || leaving_tutorial;
        if cant_go_back {
            if leaving_tutorial {
                self.free_lua_themes(None, true);
            } else {
                let astral = self.topology.named_levels["astral"].dungeon as usize;
                self.free_lua_themes(Some(astral), false);
            }
        }
        self.save_level_and_free();
        if cant_go_back {
            // C also deletes the level files and forgets their overview.
            self.discard_migrations();
        }
        self.hero.level = newlevel;
        // How deep the hero has been in this dungeon.
        let builds_up = self.topology.builds_up(newlevel);
        let reached = &mut self.topology.dungeons[newlevel.dungeon as usize].deepest_reached;
        if !builds_up {
            if newlevel.level > *reached {
                *reached = newlevel.level;
            }
        } else if *reached == 0 || newlevel.level < *reached {
            *reached = newlevel.level;
        }
        // The stairs went with the old level; the arrival areas reset.
        self.up_destination = Default::default();
        self.down_destination = Default::default();
        self.make_level(data_dir, strong_seed)
    }

    /// Puts the hero on the up stairs, as on starting a game. C falls back
    /// on special stairs or a random spot, which level 1 never needs.
    /// C: stairs.c:u_on_upstairs()
    pub fn hero_on_up_stairs(&mut self) {
        let stairs = self
            .level
            .stairs
            .iter()
            .find(|s| s.up)
            .expect("u_on_sstairs() is not ported yet")
            .position;
        self.hero_on_new_position(stairs.x, stairs.y);
    }

    /// Puts the hero at (`x`, `y`): on a new level the hero remembers the
    /// spot, on the same level nearby objects may be recognized. The hero
    /// has no steed and cannot hide yet.
    /// C: dungeon.c:u_on_newpos()
    pub fn hero_on_new_position(&mut self, x: i16, y: i16) {
        assert!(
            crate::teleport::is_on_map(x, y),
            "u_on_newpos: trying to place hero off map <{x},{y}>"
        );
        self.hero.position = crate::level::Coord { x, y };
        self.window.clip_around(x, y);
        self.hero.undetected = false;
        // A ridden steed shares the hero's spot.
        assert!(self.hero.steed.is_none(), "riding is Phase 9.2");
        if self.hero.level != self.hero.previous_level {
            self.hero.previous_x = x;
            self.hero.previous_y = y;
            self.map_location(x, y, false);
            // C: iflags.terrain_typ = MAX_TYPE ("none of the above")
            self.instance_flags.terrain_type = 37;
        } else if !self.blind() && !self.hallucination() && !self.hero.swallowed {
            // Close enough to generic objects to see what they are.
            self.see_nearby_objects();
        }
        self.earth_sense();
    }

    /// A dwarf senses buried objects underfoot.
    /// C: dungeon.c:earth_sense()
    fn earth_sense(&mut self) {
        if self.race.species != crate::tables::ids::PM_DWARF || self.hero_polymorphed() {
            return;
        }
        let level = self.hero.properties[crate::tables::ids::LEVITATION];
        let fly = self.hero.properties[crate::tables::ids::FLYING];
        let levitating = (level.intrinsic != 0 || level.extrinsic != 0) && level.blocked == 0;
        let flying = (fly.intrinsic != 0 || fly.extrinsic != 0) && fly.blocked == 0;
        if levitating || flying {
            return;
        }
        let pos = self.hero.position;
        let terrain = self.level.cell(pos).expect("on the map").terrain;
        if terrain != crate::level::Terrain::Corridor && terrain != crate::level::Terrain::Room {
            return;
        }
        let buried_here = self
            .objects
            .object_chain(self.level.buried_objects)
            .into_iter()
            .any(|o| {
                let ob = self.objects.get(o);
                ob.x == pos.x && ob.y == pos.y
            });
        if buried_here {
            let feet = crate::item_actions::plural(self.body_part(crate::object_names::FOOT));
            self.you(&format!("sense something below your {feet}."));
        }
    }
}

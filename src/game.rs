//! The game context: the engine state that C keeps in globals
//! ([ADR 0004](../docs/adr/0004-game-state-model.md)).
//!
//! Ported functions take `&mut Game` and must not hold a borrow of one field
//! across a call into another subsystem. Leaf helpers that only need a few
//! fields, such as level generation, take those fields directly.

use std::path::Path;

use crate::dungeon::{DungeonError, DungeonTopology, LevelAddress};
use crate::level::{Coord, Level, LevelError};
use crate::lua::LuaEngine;
use crate::rng::GameRng;

/// An object's identity: C `o_id`. Objects refer to each other by id
/// rather than by pointer ([ADR 0004](../docs/adr/0004-game-state-model.md)).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ObjectId(pub u32);

/// A monster's identity: C `m_id` (ADR 0004).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MonsterId(pub u32);

/// The hero; the original C type is `struct you`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Hero {
    /// C `u.uz`: the level the hero is on.
    pub level: LevelAddress,
    /// C `u.ux`, `u.uy`.
    pub position: Coord,
}

/// All engine state. Fields are added as the C state they hold is ported.
pub struct Game {
    /// The core and display streams of C `rnd.c`.
    pub rng: GameRng,
    /// C `svd.dungeons`, `svb.branches`, `svs.sp_levchn` and the tune.
    pub topology: DungeonTopology,
    /// C `svl.level`: the active level.
    pub level: Level,
    /// C `u`.
    pub hero: Hero,
    /// C `flags`: the options saved with the game.
    pub flags: crate::flags::Flags,
    /// C `iflags`: the options of this session only.
    pub iflags: crate::flags::InstanceFlags,
    /// C `svc.context`.
    pub context: crate::context::ContextInfo,
    /// C `svm.moves`: the turn counter.
    pub moves: i64,
}

impl Game {
    /// Creates the state before `newgame()`: seeded RNG streams, the
    /// built-in option defaults and otherwise empty globals.
    pub fn new(core_seed: u64, display_seed: u64) -> Self {
        Self {
            rng: GameRng::new(core_seed, display_seed),
            topology: DungeonTopology::default(),
            level: Level::default(),
            hero: Hero::default(),
            flags: crate::state_defaults::flags(),
            iflags: crate::state_defaults::iflags(),
            context: crate::state_defaults::context(),
            moves: crate::state_defaults::moves(),
        }
    }

    /// Returns the next object or monster id and advances the counter by 1
    /// or 2, so that a player cannot predict the low bit of the next id.
    /// Id 1 is reserved, so a counter that wraps to 0 restarts at 2 or 3.
    /// C: mkobj.c:next_ident()
    pub fn next_ident(&mut self) -> u32 {
        let id = self.context.ident;
        self.context.ident = id.wrapping_add(self.rng.rnd(2) as u32);
        if self.context.ident == 0 {
            self.context.ident = self.rng.rnd(2) as u32 + 1;
        }
        id
    }

    /// Loads `dungeon.lua` from `data_dir` in a temporary Lua state, as C
    /// does, and builds the dungeon topology from the game RNG.
    /// C: dungeon.c:init_dungeons()
    pub fn init_dungeons(
        &mut self,
        data_dir: &Path,
        wizard: bool,
        role_filecode: &str,
    ) -> Result<(), DungeonError> {
        let topology = {
            let mut engine = LuaEngine::new(self)?;
            engine.load_baseline_data(data_dir)?;
            DungeonTopology::from_lua(&mut engine, wizard, role_filecode)?
        };
        self.topology = topology;
        Ok(())
    }

    /// Makes `level` level 1 of the Dungeons of Doom, generates its stairs and
    /// puts the hero on the up stairs, continuing the game RNG stream as
    /// C `newgame()` does after `mklev()` has made the rooms.
    pub fn enter_first_level(&mut self, level: Level) -> Result<(), LevelError> {
        let address = LevelAddress {
            dungeon: 0,
            level: 1,
        };
        let mut level = level;
        level.generate_stairs(address, self.topology.dungeons[0].num_levels, &mut self.rng)?;
        self.hero = Hero {
            level: address,
            position: level.place_hero_upstairs(address, &mut self.rng)?,
        };
        self.level = level;
        Ok(())
    }
}

// These tests call into Lua (C), which Miri cannot run.
#[cfg(all(test, not(miri)))]
mod tests {
    use super::*;
    use crate::level::{Room, Terrain};

    #[test]
    fn first_level_continues_the_rng_stream_after_dungeon_init() {
        let mut game = Game::new(1, 1);
        game.rng.start_trace();
        game.init_dungeons(Path::new(crate::REFERENCE_DAT_DIR), false, "Arc")
            .expect("initialize dungeons");
        let mut level = Level::default();
        level.add_room(Room::ordinary(2, 7, 2, 7));
        level.add_room(Room::ordinary(10, 15, 3, 8));
        game.enter_first_level(level).expect("enter level 1");
        let trace = game.rng.take_trace();

        // Seed 1 makes 100 draws during dungeon init (see the oracle
        // comparison); stairs and hero placement draw after them.
        assert!(trace.len() > 100);
        assert!(
            trace[..100]
                .iter()
                .all(|draw| draw.caller.file() != "src/level.rs")
        );
        assert!(
            trace[100..]
                .iter()
                .all(|draw| draw.caller.file() == "src/level.rs")
        );

        assert_eq!(
            game.hero.level,
            LevelAddress {
                dungeon: 0,
                level: 1
            }
        );
        assert_eq!(game.level.stairs.len(), 1, "level 1 has no up stairs");
        assert!(!game.level.stairs[0].up);
        let hero_cell = game.level.cell(game.hero.position).expect("hero in bounds");
        assert_eq!(hero_cell.terrain, Terrain::Room);
    }
}

// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mklev.c, decl.c, o_init.c, sp_lev.c and
// mkmaze.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Alex Smith, 2017.
// Copyright (c) Michael Allison, 2009.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) 1989 by Jean-Christophe Collet
// Copyright (c) Pasi Kallinen, 2018.
// NetHack may be freely redistributed.  See license for details.

//! Level generation for ordinary levels (`mklev.c`): `generate_level()` and the
//! steps it runs, plus the coder state it shares with `sp_lev.c`.
//!
//! C: mklev.c

pub mod caves;
mod corridor;
mod mazes;
mod rogue_level;
pub mod rooms;
pub mod special_level;
pub(crate) mod special_rooms;

use std::path::Path;

use crate::dungeon::DungeonTopology;
use crate::dungeon::level::{Level, LevelError};
use crate::game::Hero;
use crate::game::{Game, MonsterId, ObjectId};
use crate::lua::LuaEngine;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::GenerationFlags;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;

#[derive(Debug, thiserror::Error)]
pub enum LevelGenerationError {
    #[error(transparent)]
    Lua(#[from] crate::lua::LuaError),
    #[error(transparent)]
    Level(#[from] LevelError),
    #[error("level generation path is not ported yet: {0}")]
    Unsupported(&'static str),
}

/// The state of a level being made: whether one is, the maze's bounds, the
/// map part a level script is placing and its origin, the room being filled,
/// what Lua scripts refer to, and the kept themed-room states.
pub struct LevelGeneration {
    /// Each dungeon's themed-room Lua state, kept
    /// from the first level that loads it.
    /// C: gl.luathemes[]
    pub(crate) lua_themes: Vec<Option<crate::lua::LuaThemes>>,
    /// A level is being made.
    /// C: gi.in_mklev
    pub making_level: bool,
    /// The level's shops are ready: the level has been made, or read, up to
    /// its shopkeepers.
    /// C: level_status.shkready
    pub(crate) shops_ready: bool,
    /// C: gi.in_mk_themerooms
    pub(crate) making_themed_rooms: bool,
    /// C: gt.themeroom_failed
    pub(crate) themed_room_failed: bool,
    /// The room whose contents callback is running.
    /// C: gc.coder->croom
    pub(crate) current_room: Option<crate::dungeon::level::RoomHandle>,
    /// The objects Lua scripts refer to: each `obj` userdata holds an index
    /// here. `Some(id)` names a live object; `None` one freed while the
    /// script held it or no object.
    /// C: OBJ_LUAFREE
    pub(crate) lua_object_slots: Vec<Option<Option<ObjectId>>>,
    /// Selection userdata holds an index here, like `object` holds object ids.
    pub(crate) lua_selection_slots: Vec<Option<crate::lua::selection::Selection>>,
    /// The containers that `des.object` contents functions are filling,
    /// innermost last; `None` is one that was freed. The length is C's
    /// `container_idx`.
    /// C: container_obj
    pub(crate) filling_containers: Vec<Option<ObjectId>>,
    /// The monster whose custom inventory `des.object` is filling.
    /// C: invent_carrying_monster
    pub(crate) inventory_carrying_monster: Option<MonsterId>,
    /// The state of the level script that is running, if any.
    /// C: gc.coder
    pub(crate) level_script: Option<crate::level_generation::special_level::LevelScriptState>,
    /// The level regions a level script asked for.
    /// C: gl.lregions
    pub(crate) level_regions: Vec<crate::level_generation::special_level::LevelRegion>,
    /// The origin of the map part a level script is placing, which script
    /// coordinates are relative to.
    /// C: gx.xstart
    pub(crate) map_origin_x: i16,
    /// C: gy.ystart
    pub(crate) map_origin_y: i16,
    /// Dimensions of the map part being placed.
    /// C: gx.xsize
    pub(crate) map_width: i16,
    /// C: gy.ysize
    pub(crate) map_height: i16,
    /// A teleport trap destination a level script gave,
    /// relative to the map being placed.
    /// C: gl.launchplace
    pub(crate) launch_place: nethack_data::support::coord::Coord,
    /// The maze area's far corner.
    /// C: gx.x_maze_max
    pub(crate) maze_max_x: i16,
    /// C: gy.y_maze_max
    pub(crate) maze_max_y: i16,
}

impl Default for LevelGeneration {
    fn default() -> Self {
        Self {
            lua_themes: Vec::new(),
            making_level: false,
            shops_ready: false,
            making_themed_rooms: false,
            themed_room_failed: false,
            current_room: None,
            lua_object_slots: Vec::new(),
            lua_selection_slots: Vec::new(),
            filling_containers: Vec::new(),
            inventory_carrying_monster: None,
            level_script: None,
            level_regions: Vec::new(),
            map_origin_x: 0,
            map_origin_y: 0,
            map_width: 0,
            map_height: 0,
            launch_place: nethack_data::support::coord::Coord { x: 0, y: 0 },
            maze_max_x: (crate::dungeon::level::COLNO as i16 - 1) & !1,
            maze_max_y: (crate::dungeon::level::ROWNO as i16 - 1) & !1,
        }
    }
}

impl Game {
    /// Generates the rooms of an ordinary level, including the Lua-driven
    /// themed-room selection used by the Dungeons of Doom. The caller performs
    /// `generate_level()`'s subsequent sort, stairs and corridor steps.
    ///
    /// Only top-level `des.room` calls without contents callbacks are supported
    /// so far; other themes fail explicitly rather than silently diverging.
    /// C: mklev.c:makerooms()
    fn make_rooms(&mut self, data_dir: &Path) -> Result<(), LevelGenerationError> {
        let theme_file = self.topology.dungeons[self.hero.level.dungeon as usize]
            .definition
            .theme_rooms
            .clone();
        let Some(theme_file) = theme_file else {
            let depth = self.topology.depth(self.hero.level);
            while self.level.rooms.len() < crate::dungeon::level::MAX_ROOMS - 1 {
                if self.level.rects.random(&mut self.rng).is_none() {
                    break;
                }
                if !self
                    .level
                    .create_room_at_depth(&mut self.rng, depth)
                    .expect("room creation keeps coordinates in bounds")
                {
                    break;
                }
                let index = self.level.rooms.len() - 1;
                self.level
                    .topologize_by_reference(crate::dungeon::level::RoomHandle::Room(index));
            }
            return Ok(());
        };

        // The dungeon's themed-room state is made once and kept.
        let dungeon_number = self.hero.level.dungeon as usize;
        let mut engine = match self
            .level_generation
            .lua_themes
            .get_mut(dungeon_number)
            .and_then(Option::take)
        {
            Some(themes) => LuaEngine::resume(themes, self),
            None => {
                let mut engine = LuaEngine::new(self)?;
                engine.load_nethack_library(data_dir)?;
                engine.load_file(&data_dir.join(theme_file))?;
                engine
            }
        };
        // C clears des.coder's state here; the port's coder is made by
        // each des.* call.
        engine
            .game_mut()
            .level_generation
            .reset_map_origin_and_size();
        engine.game_mut().level_generation.making_themed_rooms = true;
        engine.game_mut().level_generation.themed_room_failed = false;
        engine.call_global("pre_themerooms_generate")?;
        engine.game_mut().level_generation.making_themed_rooms = false;

        let mut tried_vault = false;
        let mut themed_room_tries = 0;
        loop {
            let game = engine.game_mut();
            if game.level.rooms.len() >= crate::dungeon::level::MAX_ROOMS - 1
                || game.level.rects.random(&mut game.rng).is_none()
            {
                break;
            }
            let depth = game.topology.depth(game.hero.level);
            if game.level.rooms.len() >= crate::dungeon::level::MAX_ROOMS / 6
                && game.rng.below(2) != 0
                && !tried_vault
            {
                tried_vault = true;
                if let Some(position) = game
                    .level
                    .create_vault(&mut game.rng, depth)
                    .expect("vault reservation keeps coordinates in bounds")
                {
                    game.level.vault_position = Some(position);
                }
                continue;
            }

            game.level_generation.making_themed_rooms = true;
            game.level_generation.themed_room_failed = false;
            engine.call_global("themerooms_generate")?;
            let game = engine.game_mut();
            game.level_generation.making_themed_rooms = false;
            if game.level_generation.themed_room_failed {
                let previous_tries = themed_room_tries;
                themed_room_tries += 1;
                if previous_tries > 10
                    || game.level.rooms.len() >= crate::dungeon::level::MAX_ROOMS / 6
                {
                    break;
                }
            }
        }

        let game = engine.game_mut();
        game.level_generation.reset_map_origin_and_size();
        game.level_generation.making_themed_rooms = true;
        game.level_generation.themed_room_failed = false;
        engine.call_global("post_themerooms_generate")?;
        engine.game_mut().level_generation.making_themed_rooms = false;
        let themes = engine.into_themes();
        self.level_generation
            .store_lua_themes(dungeon_number, themes);
        Ok(())
    }

    /// C: mklev.c:join()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn join(&mut self, a: usize, b: usize, may_dead_end: bool) -> bool {
        let mut level = std::mem::take(&mut self.level);
        let mut rng = std::mem::replace(&mut self.rng, nethack_data::rng::GameRng::new(0, 0));
        let result = level.join_with(a, b, may_dead_end, &mut rng, self);
        self.level = level;
        self.rng = rng;
        result
    }

    /// Runs `f` with `level` and `rng`, which corridor generation has taken
    /// out of the game, back in place.
    fn with_level_and_rng<R>(
        &mut self,
        level: &mut Level,
        rng: &mut nethack_data::rng::GameRng,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        std::mem::swap(&mut self.level, level);
        std::mem::swap(&mut self.rng, rng);
        let result = f(self);
        std::mem::swap(&mut self.level, level);
        std::mem::swap(&mut self.rng, rng);
        result
    }

    /// Generates corridors and creates their boulders and door mimics
    /// through the real object and monster models, at the same point in the
    /// RNG stream as C.
    /// C: mklev.c:makecorridors()
    pub(crate) fn make_level_corridors(&mut self) {
        let mut level = std::mem::take(&mut self.level);
        let mut rng = std::mem::replace(&mut self.rng, nethack_data::rng::GameRng::new(0, 0));
        level.make_corridors_with(&mut rng, self);
        self.level = level;
        self.rng = rng;
    }

    /// Selects and generates an ordinary level through corridor creation.
    /// Special levels, mazes and the post-corridor steps remain separate
    /// Phase 4 items.
    /// C: mklev.c:makelevel()
    /// C: decl.c:level_status_init()
    pub fn generate_level(&mut self, data_dir: &Path) -> Result<(), LevelGenerationError> {
        self.level_generation.shops_ready = false;
        self.generate_level_by_kind(data_dir)?;
        self.level_generation.shops_ready = true;
        // Every kind of level ends with the dungeon's themed-room hook, if
        // its state is loaded, then any level-entry callbacks Lua code
        // registered in the core state.
        self.themed_rooms_post_level_generate()?;
        self.run_core_callbacks(crate::lua::core_state::NHCB_LVL_ENTER, "makelevel");
        Ok(())
    }

    /// The level-kind-specific part of `generate_level()`, up to filling the
    /// special rooms.
    /// C: mklev.c:makelevel()
    fn generate_level_by_kind(&mut self, data_dir: &Path) -> Result<(), LevelGenerationError> {
        let address = self.hero.level;
        self.init_level_objects();
        self.clear_level_structures();
        let rogue_level = self.topology.is_named(address, "rogue");
        if let Some(special) = self.topology.is_special(address)
            && !rogue_level
        {
            let name = special.definition.name.clone();
            return self.make_maze(data_dir, &name);
        }
        let definition = &self.topology.dungeons[address.dungeon as usize].definition;
        if definition.proto_file.is_some() {
            return self.make_maze(data_dir, "");
        }
        if let Some(fill) = definition.fill_level.clone() {
            return self.make_maze(data_dir, &fill);
        }
        if self.topology.in_quest(address) {
            let file_code = self
                .hero_extras
                .role
                .file_code
                .expect("every role has a file code, and role_init() chose one");
            let loca = self.topology.named_levels["x-loca"];
            let half = if address.level < loca.level { "a" } else { "b" };
            return self.make_maze(data_dir, &format!("{file_code}-fil{half}"));
        }
        let medusa = self
            .topology
            .named_levels
            .get("medusa")
            .expect("a game's dungeon names the Medusa level");
        let below_medusa = address.dungeon == medusa.dungeon
            && self.topology.depth(address) > self.topology.depth(*medusa);
        if self.topology.in_hell(address) {
            return Err(LevelGenerationError::Unsupported("Gehennom mazes"));
        }
        if self.rng.below(5) != 0 && below_medusa {
            self.level_generation.making_level = true;
            self.make_random_maze();
            // A maze has no rooms to fill.
            return Ok(());
        }
        self.level_generation.making_level = true;
        if rogue_level {
            self.make_rogue_rooms();
            self.make_rogue_ghost();
            return self.generate_rooms_level_rest(address, true);
        }
        self.make_rooms(data_dir)?;
        self.generate_rooms_level_rest(address, false)
    }

    /// The rest of a level of rooms once they are made: stairs, corridors
    /// and niches (none on the Rogue level), a vault, a special room, the
    /// dungeon branch, and the rooms' contents.
    /// C: mklev.c:makelevel()
    fn generate_rooms_level_rest(
        &mut self,
        address: crate::dungeon::LevelAddress,
        rogue_level: bool,
    ) -> Result<(), LevelGenerationError> {
        let game = self;
        game.level.sort_rooms();
        game.level.generate_stairs(
            address,
            game.topology.dungeons[address.dungeon as usize].level_count,
            &mut game.rng,
        )?;
        // A branch level needs one more room before it gets a special one.
        let branch = game.topology.is_branch_level(address);
        let mut room_threshold = if branch.is_some() { 4 } else { 3 };
        if !rogue_level {
            game.make_level_corridors();
            game.make_niches();
            // C's mklev_sanity_check() only reports problems, and only
            // with sanity checking or the fuzzer on.
            if game.make_vault() {
                room_threshold += 1;
            }
            game.make_special_room(room_threshold);
        }

        // skip0: the dungeon branch, if this level has one.
        let previous_stairs = game.level.stairs.len();
        game.place_branch(branch, 0, 0);
        // Level 1's up stairs are branch stairs; mark them traversed, as if
        // the hero had just come down them.
        if address.dungeon == 0 && address.level == 1 && game.level.stairs.len() != previous_stairs
        {
            game.level.stairs[0].traversed = true;
        }
        game.fill_rooms()
    }

    /// Fills the ordinary rooms, one of them with the level's bonus items,
    /// then every special room.
    /// C: mklev.c:makelevel()
    fn fill_rooms(&mut self) -> Result<(), LevelGenerationError> {
        use crate::dungeon::level::RoomKind;
        let fillable = |room: &crate::dungeon::level::Room| {
            matches!(room.kind, RoomKind::Ordinary | RoomKind::Themed) && room.fill == FILL_NORMAL
        };
        let fillable_room_count = self.level.rooms.iter().filter(|r| fillable(r)).count() as i32;
        // The room for the bonus items, if there are any.
        let mut bonus_item_room_countdown = if fillable_room_count > 0 {
            self.rng.below(fillable_room_count)
        } else {
            -1
        };
        for index in 0..self.level.rooms.len() {
            let is_fillable = fillable(&self.level.rooms[index]);
            self.fill_ordinary_room(
                crate::dungeon::level::RoomHandle::Room(index),
                is_fillable && bonus_item_room_countdown == 0,
            );
            if is_fillable {
                bonus_item_room_countdown -= 1;
            }
        }
        // Then every special room, whatever kind of level this is.
        for index in 0..self.level.rooms.len() {
            // Upstream bug UB-014 (docs/upstream-bugs.md): bug-compatible
            // with C, which fills a vault here a second time.
            self.fill_special_room(crate::dungeon::level::RoomHandle::Room(index))
                .map_err(LevelGenerationError::Unsupported)?;
        }
        Ok(())
    }

    /// Makes up to one special room, of a type that depends on depth. Only
    /// the room's type is set; it is stocked at the end of `generate_level()`.
    /// C: mklev.c:makelevel()
    fn make_special_room(&mut self, room_threshold: i32) {
        use crate::dungeon::level::RoomKind;
        use nethack_data::tables::ids::{
            G_GONE, PM_COCKATRICE, PM_KILLER_BEE, PM_LEPRECHAUN, PM_SOLDIER,
        };
        let u_depth = self.topology.depth(self.hero.level);
        let medusa = self.topology.named_levels["medusa"];
        let gone = |game: &Game, species: Species| {
            game.catalog.monster_vitals[species.index()]
                .flags
                .intersects(G_GONE)
        };
        let room_count = self.level.rooms.len() as i32;
        let kind = if (self.options.wizard_mode && std::env::var_os("SHOPTYPE").is_some())
            || (u_depth > 1
                && u_depth < self.topology.depth(medusa)
                && room_count >= room_threshold
                && self.rng.below(u_depth) < 3)
        {
            Some(RoomKind::Shop)
        } else if u_depth > 4 && self.rng.below(6) == 0 {
            Some(RoomKind::Court)
        } else if u_depth > 5 && self.rng.below(8) == 0 && !gone(self, PM_LEPRECHAUN) {
            Some(RoomKind::Leprehall)
        } else if u_depth > 6 && self.rng.below(7) == 0 {
            Some(RoomKind::Zoo)
        } else if u_depth > 8 && self.rng.below(5) == 0 {
            Some(RoomKind::Temple)
        } else if u_depth > 9 && self.rng.below(5) == 0 && !gone(self, PM_KILLER_BEE) {
            Some(RoomKind::Beehive)
        } else if u_depth > 11 && self.rng.below(6) == 0 {
            Some(RoomKind::Morgue)
        } else if u_depth > 12 && self.rng.below(8) == 0 && self.anthole_monster().is_some() {
            Some(RoomKind::Anthole)
        } else if u_depth > 14 && self.rng.below(4) == 0 && !gone(self, PM_SOLDIER) {
            Some(RoomKind::Barracks)
        } else if u_depth > 15 && self.rng.below(6) == 0 {
            Some(RoomKind::Swamp)
        } else if u_depth > 16 && self.rng.below(8) == 0 && !gone(self, PM_COCKATRICE) {
            Some(RoomKind::Cocknest)
        } else {
            None
        };
        if let Some(kind) = kind {
            self.make_special_room_of_kind(kind);
        }
    }

    /// C: o_init.c:oinit()
    pub(crate) fn init_level_objects(&mut self) {
        let level = self
            .topology
            .ledger_no(self.hero.level)
            .min(self.topology.max_ledger_number());
        self.catalog.object_types.set_gem_probabilities(level);
    }

    /// Starts a new, empty level. The level's object and monster records
    /// are dropped with it; C leaves freeing them to whoever saved or
    /// discarded the previous level.
    /// C: mklev.c:clear_level_structures()
    pub fn clear_level_structures(&mut self) {
        self.level = Level::default();
        self.level.hero_memory = true;
        self.level.random_monster_generation = true;
        self.level.death_drops = true;
        self.level.temperature = i8::from(self.topology.in_hell(self.hero.level));
        self.level_extras.made_branch = false;
        self.level_extras.level_message = None;
        self.level_generation.reset_map_origin_and_size();
    }
}

impl LevelGeneration {
    /// Closes the kept themed-room states of a group of dungeons:
    /// `Some(d)` all but dungeon `d` (C `most_themes`, all but the
    /// endgame's), or the tutorial's alone (C `tut_themes`) with
    /// `tutorial_only`; `None` all (C `all_themes`).
    /// C: mklev.c:free_luathemes()
    pub(crate) fn free_lua_themes(
        &mut self,
        topology: &DungeonTopology,
        keep: Option<usize>,
        tutorial_only: bool,
    ) {
        let tutorial = topology.special_dungeons.tutorial as usize;
        for (i, themes) in self.lua_themes.iter_mut().enumerate() {
            if (tutorial_only && i != tutorial) || keep == Some(i) {
                continue;
            }
            *themes = None;
        }
    }

    /// C: sp_lev.c:reset_xystart_size()
    pub(crate) fn reset_map_origin_and_size(&mut self) {
        self.map_origin_x = 1;
        self.map_origin_y = 0;
        self.map_width = crate::dungeon::level::COLNO as i16 - 1;
        self.map_height = crate::dungeon::level::ROWNO as i16;
    }

    /// Keeps dungeon `dungeon_number`'s themed-room state for its next level.
    fn store_lua_themes(&mut self, dungeon_number: usize, themes: crate::lua::LuaThemes) {
        if self.lua_themes.len() <= dungeon_number {
            self.lua_themes.resize_with(dungeon_number + 1, || None);
        }
        self.lua_themes[dungeon_number] = Some(themes);
    }
}

/// Runs the themed rooms' end-of-level hook (their postprocessing: garden
/// walls, teleportation hub traps and the like), then wallifies the map.
/// C: mklev.c:themerooms_post_level_generate()
impl Game {
    fn themed_rooms_post_level_generate(&mut self) -> Result<(), LevelGenerationError> {
        let dungeon_number = self.hero.level.dungeon as usize;
        // Only once makerooms() has loaded the dungeon's state.
        let Some(state) = self
            .level_generation
            .lua_themes
            .get_mut(dungeon_number)
            .and_then(Option::take)
        else {
            return Ok(());
        };
        let mut themes = LuaEngine::resume(state, self);
        let game = themes.game_mut();
        game.level_generation.reset_map_origin_and_size();
        game.level_generation.making_themed_rooms = true;
        game.level_generation.themed_room_failed = false;
        themes.call_global("post_level_generate")?;
        let game = themes.game_mut();
        game.level_generation.making_themed_rooms = false;
        game.level_generation.level_script = None;
        game.level.wallify(
            1,
            0,
            crate::dungeon::level::COLNO as i16 - 1,
            crate::dungeon::level::ROWNO as i16 - 1,
        );
        themes.collect_garbage();
        let state = themes.into_themes();
        self.level_generation
            .store_lua_themes(dungeon_number, state);
        Ok(())
    }
}

/// C `FILL_NONE` and `FILL_NORMAL`: whether a room gets its contents.
const FILL_NONE: i8 = 0;
const FILL_NORMAL: i8 = 1;

impl Game {
    /// The vault step of `generate_level()`: turns the spot `makerooms()`
    /// reserved, or a new one, into a gold-filled vault, perhaps with the
    /// portal to Fort Ludios and a teleporter niche leading into it. True if
    /// it made one.
    /// C: mklev.c:makelevel()
    fn make_vault(&mut self) -> bool {
        let Some(reserved) = self.level.vault_position else {
            return false;
        };
        let depth = self.topology.depth(self.hero.level);
        let (mut vault_x, mut vault_y, mut w, mut h) = (reserved.x, reserved.y, 1, 1);
        let mut fill = self.level.check_room(
            &mut vault_x,
            &mut w,
            &mut vault_y,
            &mut h,
            &mut self.rng,
            true,
            false,
        );
        if !fill
            && self.level.rects.random(&mut self.rng).is_some()
            && let Some(position) = self
                .level
                .create_vault(&mut self.rng, depth)
                .expect("vault reservation keeps coordinates in bounds")
        {
            (vault_x, vault_y) = (position.x, position.y);
            fill = self.level.check_room(
                &mut vault_x,
                &mut w,
                &mut vault_y,
                &mut h,
                &mut self.rng,
                true,
                false,
            );
        }
        self.level.vault_position = Some(Coord {
            x: vault_x,
            y: vault_y,
        });
        if !fill {
            return false;
        }
        self.level.add_generated_room_of_kind(
            vault_x,
            vault_y,
            vault_x + w,
            vault_y + h,
            true,
            crate::dungeon::level::RoomKind::Vault,
        );
        self.level.has_vault = true;
        let vault = self.level.rooms.len() - 1;
        self.level.rooms[vault].fill = FILL_NORMAL;
        self.fill_special_room(crate::dungeon::level::RoomHandle::Room(vault))
            .expect("vaults are ported");
        self.make_knox_portal(vault_x + w, vault_y + h);
        if !self.level.no_teleport && self.rng.below(3) == 0 {
            self.make_vault_teleporter();
        }
        true
    }

    /// Stocks a special room whose contents are due. Errors name room types
    /// whose stocking is not ported yet.
    /// C: sp_lev.c:fill_special_room()
    fn fill_special_room(
        &mut self,
        reference: crate::dungeon::level::RoomHandle,
    ) -> Result<(), &'static str> {
        use crate::dungeon::level::RoomKind;
        // Subrooms first, so neither an ordinary outer room nor an unfilled
        // one keeps a special subroom from being filled.
        for subroom in self.level.room(reference).subrooms.clone() {
            self.fill_special_room(crate::dungeon::level::RoomHandle::Subroom(subroom))?;
        }
        let room = self.level.room(reference).clone();
        if matches!(room.kind, RoomKind::Ordinary | RoomKind::Themed) || room.fill == FILL_NONE {
            return Ok(());
        }
        if room.fill == FILL_NORMAL {
            if room.kind >= RoomKind::Shop {
                self.stock_room(
                    usize::from(room.kind as u8 - RoomKind::Shop as u8),
                    reference,
                );
                self.level.has_shop = true;
                return Ok(());
            }
            match room.kind {
                RoomKind::Vault => {
                    let depth = self.topology.depth(self.hero.level);
                    for x in room.low_x..=room.high_x {
                        for y in room.low_y..=room.high_y {
                            let amount = self.rng.range(depth.abs() * 100, 51);
                            self.make_gold(i64::from(amount), x, y);
                        }
                    }
                }
                RoomKind::Court
                | RoomKind::Zoo
                | RoomKind::Beehive
                | RoomKind::Anthole
                | RoomKind::Cocknest
                | RoomKind::Leprehall
                | RoomKind::Morgue
                | RoomKind::Barracks => self.fill_zoo(reference),
                _ => {}
            }
        }
        match room.kind {
            RoomKind::Vault => self.level.has_vault = true,
            RoomKind::Zoo => self.level.has_zoo = true,
            RoomKind::Court => self.level.has_court = true,
            RoomKind::Morgue => self.level.has_morgue = true,
            RoomKind::Beehive => self.level.has_beehive = true,
            RoomKind::Barracks => self.level.has_barracks = true,
            RoomKind::Temple => self.level.has_temple = true,
            RoomKind::Swamp => self.level.has_swamp = true,
            _ => {}
        }
        Ok(())
    }

    /// Perhaps makes this the level with the portal to Fort Ludios, at
    /// (`x`, `y`) in the vault.
    /// C: mklev.c:mk_knox_portal()
    fn make_knox_portal(&mut self, x: i16, y: i16) {
        let address = self.hero.level;
        let index = self.topology.dungeon_branch("Fort Ludios");
        let br = self.topology.connections[index].clone();
        let fort_ludios = self.topology.named_levels.get("knox").copied();
        let source_is_end2 = fort_ludios == Some(br.end1);
        if !source_is_end2 && self.topology.is_branch_level(address).is_some() {
            // No Knox branch on a level that already has one.
            return;
        }
        let source = if source_is_end2 { br.end2 } else { br.end1 };
        // Already set, or a 2/3 chance of deferring to a later level.
        if (source.dungeon as usize) < self.topology.dungeons.len()
            || (self.rng.below(3) != 0 && !self.options.wizard_mode)
        {
            return;
        }
        let oracle = self.topology.named_levels["oracle"];
        let medusa = self.topology.named_levels["medusa"];
        let quest = &self.topology.connections[self.topology.dungeon_branch("The Quest")];
        let u_depth = self.topology.depth(address);
        if !(address.dungeon == oracle.dungeon
            && quest.end1 != address
            && u_depth > 10
            && u_depth < self.topology.depth(medusa))
        {
            return;
        }
        let index = self
            .topology
            .source_branch_here(&self.hero, index, source_is_end2);
        self.place_branch(Some(index), x, y);
    }

    /// Joins `fort_ludios` to the hero's level, as a vault's portal would, with
    /// the portal at `portal`: for a game that is to start there.
    pub fn connect_fort_ludios(
        &mut self,
        fort_ludios: crate::dungeon::LevelAddress,
        portal: Coord,
    ) {
        let index = self.topology.dungeon_branch("Fort Ludios");
        let br = &self.topology.connections[index];
        let source_is_end2 = br.end1 == fort_ludios;
        let source = if source_is_end2 { br.end2 } else { br.end1 };
        if (source.dungeon as usize) < self.topology.dungeons.len() {
            return;
        }
        self.topology
            .source_branch_here(&self.hero, index, source_is_end2);
        self.make_portal(portal, fort_ludios);
    }

    /// Makes the stairs or portal of branch `br` (an index into the
    /// topology's connections) at (`x`, `y`), or somewhere in a room for 0.
    /// C: mklev.c:place_branch()
    /// C: mklev.c:find_branch_room()
    /// C: mklev.c:pos_to_room(), whose result C discards
    fn place_branch(&mut self, br: Option<usize>, mut x: i16, mut y: i16) {
        use crate::dungeon::init::BranchType;
        let Some(br) = br else {
            return;
        };
        if self.level_extras.made_branch {
            return;
        }
        if x == 0 && self.level.rooms.is_empty() {
            let m = self
                .level
                .random_maze_position(&self.level_generation, &mut self.rng);
            (x, y) = (m.x, m.y);
        } else if x == 0 {
            let room = self
                .level
                .find_stairs_room(&mut self.rng)
                .expect("a level with rooms has a stairs room");
            let m = self
                .level
                .random_room_free_spot_by_index(room, &mut self.rng)
                .expect("Can't place branch!");
            (x, y) = (m.x, m.y);
        }
        let address = self.hero.level;
        let branch = self.topology.connections[br].clone();
        let (make_stairs, destination) = if branch.end1 == address {
            (branch.kind != BranchType::NoEnd1, branch.end2)
        } else {
            (branch.kind != BranchType::NoEnd2, branch.end1)
        };
        if branch.kind == BranchType::Portal {
            self.make_portal(Coord { x, y }, destination);
        } else if make_stairs {
            let goes_up = if branch.end1 == address {
                branch.end1_up
            } else {
                !branch.end1_up
            };
            self.level
                .stairway_add(Coord { x, y }, goes_up, false, destination);
            self.set_terrain_if_allowed(x, y, crate::dungeon::level::Terrain::Stairs as i8);
            self.level
                .cell_mut(Coord { x, y })
                .expect("the branch's spot was picked on the map above")
                .door_flags = if goes_up {
                crate::dungeon::level::LA_UP
            } else {
                crate::dungeon::level::LA_DOWN
            };
        }
        // Set even without stairs: one branch per level, so a failure now
        // would fail again.
        self.level_extras.made_branch = true;
    }

    /// A magic portal at `at` to `destination`.
    /// C: mkmaze.c:mkportal()
    fn make_portal(&mut self, at: Coord, destination: crate::dungeon::LevelAddress) {
        // C reports a portal on a portal with impossible().
        if let Some(index) = self.make_trap(at, nethack_data::tables::ids::MAGIC_PORTAL) {
            self.level.traps[index].destination = destination;
        }
    }
}

impl DungeonTopology {
    /// Makes the hero's level the source of branch `index`, which may move it:
    /// its new index.
    /// C: mklev.c:mk_knox_portal()
    fn source_branch_here(&mut self, hero: &Hero, index: usize, source_is_end2: bool) -> usize {
        let mut br = self.connections.remove(index);
        if source_is_end2 {
            br.end2 = hero.level;
        } else {
            br.end1 = hero.level;
        }
        let id = br.id;
        self.insert_connection(br);
        self.connections
            .iter()
            .position(|branch| branch.id == id)
            .expect("insert_connection() just added the branch with this id")
    }
}

impl Game {
    /// C: mklev.c:mkfount()
    fn make_fountain(&mut self, room: crate::dungeon::level::RoomHandle) {
        let Some(m) = self.level.find_ok_room_position(&mut self.rng, room) else {
            return;
        };
        if !self.set_terrain_if_allowed(m.x, m.y, crate::dungeon::level::Terrain::Fountain as i8) {
            return;
        }
        // A "blessed" fountain, which affects drinking from it (C
        // `blessedftn`, which shares `horizontal`).
        if self.rng.below(7) == 0 {
            self.level
                .cell_mut(m)
                .expect("find_ok_room_position() picked a spot in the room")
                .horizontal = true;
        }
        self.level.fountain_count = self.level.fountain_count.wrapping_add(1);
    }

    /// C: mklev.c:mksink()
    fn make_sink(&mut self, room: crate::dungeon::level::RoomHandle) {
        let Some(m) = self.level.find_ok_room_position(&mut self.rng, room) else {
            return;
        };
        if !self.set_terrain_if_allowed(m.x, m.y, crate::dungeon::level::Terrain::Sink as i8) {
            return;
        }
        self.level.sink_count = self.level.sink_count.wrapping_add(1);
    }

    /// C: mklev.c:mkaltar()
    fn make_altar(&mut self, room: crate::dungeon::level::RoomHandle) {
        if self.level.room(room).kind != crate::dungeon::level::RoomKind::Ordinary {
            return;
        }
        let Some(m) = self.level.find_ok_room_position(&mut self.rng, room) else {
            return;
        };
        if !self.set_terrain_if_allowed(m.x, m.y, crate::dungeon::level::Terrain::Altar as i8) {
            return;
        }
        // -1 chaotic, 0 neutral, 1 lawful (C Align2amask()).
        let alignment = self.rng.below(3) - 1;
        let altar_mask: u8 = match alignment {
            -1 => 1,
            0 => 2,
            _ => 4,
        };
        self.level
            .cell_mut(m)
            .expect("find_ok_room_position() picked a spot in the room")
            .door_flags = altar_mask;
    }

    /// A grave with an epitaph, perhaps with buried treasure and a bell.
    /// C: mklev.c:mkgrave()
    fn make_grave(&mut self, room: crate::dungeon::level::RoomHandle) {
        use nethack_data::tables::ids::{BELL, GOLD_PIECE, RANDOM_CLASS};
        let make_bell = self.rng.below(10) == 0;
        if self.level.room(room).kind != crate::dungeon::level::RoomKind::Ordinary {
            return;
        }
        let Some(m) = self.level.find_ok_room_position(&mut self.rng, room) else {
            return;
        };
        self.make_grave_at(m, make_bell.then_some("Saved by the bell!"));
        // Possibly fill it with objects.
        if self.rng.below(3) == 0 {
            // A loose stack, easily buried, not mkgold()'s amount.
            let gold = self.make_object(GOLD_PIECE, true, false);
            let quantity =
                self.rng.roll(20) + self.hero.level_difficulty(&self.topology) * self.rng.roll(5);
            self.objects.get_mut(gold).quantity = i64::from(quantity);
            let weight = self.objects.weight(&self.catalog, gold) as u32;
            let o = self.objects.get_mut(gold);
            o.weight = weight;
            o.position = Coord { x: m.x, y: m.y };
            self.objects.add_to_buried(&mut self.level, gold);
        }
        for _ in 0..self.rng.below(5) {
            let object = self.make_random_object(RANDOM_CLASS, true);
            self.curse(object);
            let o = self.objects.get_mut(object);
            o.position = Coord { x: m.x, y: m.y };
            self.objects.add_to_buried(&mut self.level, object);
        }
        // A bell, in case someone was buried alive.
        if make_bell {
            self.make_object_at(BELL, m.x, m.y, true, false);
        }
    }

    /// Puts monsters, traps, gold, features and objects in an ordinary or
    /// themed room (and its subrooms) that is due its contents.
    /// `bonus_items` makes it the level's room for bonus items.
    /// C: mklev.c:fill_ordinary_room()
    fn fill_ordinary_room(
        &mut self,
        current_room: crate::dungeon::level::RoomHandle,
        bonus_items: bool,
    ) {
        use crate::dungeon::level::RoomKind;
        use nethack_data::tables::ids::{
            CHEST, LARGE_BOX, MM_NOGRP, PM_GIANT_SPIDER, RANDOM_CLASS, STATUE, WEB,
        };
        let room = self.level.room(current_room).clone();
        if !matches!(room.kind, RoomKind::Ordinary | RoomKind::Themed) {
            return;
        }
        // Subrooms first, so an unfilled outer room cannot block a filled
        // inner one.
        for subroom in room.subrooms.clone() {
            self.fill_ordinary_room(crate::dungeon::level::RoomHandle::Subroom(subroom), false);
        }
        if room.fill != FILL_NORMAL {
            return;
        }
        // A sleeping monster, which may be on the stairs.
        if self.hero.special_items.amulet || self.rng.below(3) == 0 {
            let (found, spot) = self
                .level
                .random_room_free_spot(current_room, &mut self.rng);
            if found
                && let Some(sleeper) = self.make_monster(None, spot, MM_NOGRP)
                && self.monsters.get(sleeper).species == PM_GIANT_SPIDER
                && !self.level.occupied(spot)
            {
                // Always put a web with a spider.
                self.make_trap(spot, WEB);
            }
        }
        // Traps and mimics.
        let x = (8 - self.hero.level_difficulty(&self.topology) / 6).max(2);
        let mut tries = 0;
        while self.rng.below(x) == 0 {
            tries += 1;
            if tries >= 1000 {
                break;
            }
            self.make_random_trap(
                0,
                crate::dungeon::trap::MKTRAP_NOFLAGS,
                Some(current_room),
                None,
            );
        }
        if self.rng.below(3) == 0 {
            let (found, spot) = self
                .level
                .random_room_free_spot(current_room, &mut self.rng);
            if found {
                self.make_gold(0, spot.x, spot.y);
            }
        }
        let rogue = self.topology.is_named(self.hero.level, "rogue");
        if !rogue {
            if self.rng.below(10) == 0 {
                self.make_fountain(current_room);
            }
            if self.rng.below(60) == 0 {
                self.make_sink(current_room);
            }
            if self.rng.below(60) == 0 {
                self.make_altar(current_room);
            }
            let x = (80 - self.topology.depth(self.hero.level) * 2).max(2);
            if self.rng.below(x) == 0 {
                self.make_grave(current_room);
            }
            // Statues.
            if self.rng.below(20) == 0 {
                let (found, spot) = self
                    .level
                    .random_room_free_spot(current_room, &mut self.rng);
                if found {
                    self.make_corpse_or_statue(
                        STATUE,
                        None,
                        spot.x,
                        spot.y,
                        nethack_data::tables::ids::CORPSTAT_INIT,
                    );
                }
            }
            let mut skip_chests = false;
            if bonus_items {
                let (found, spot) = self
                    .level
                    .random_room_free_spot(current_room, &mut self.rng);
                if found {
                    skip_chests = self.make_bonus_items(spot);
                }
            }
            // A box or chest: at least one in 40% of levels, two in 5 to
            // 7.5%, more almost never.
            let room_count = self.level.rooms.len() as i32;
            if !skip_chests && self.rng.below(room_count * 5 / 2) == 0 {
                let (found, spot) = self
                    .level
                    .random_room_free_spot(current_room, &mut self.rng);
                if found {
                    let box_ = if self.rng.below(3) != 0 {
                        LARGE_BOX
                    } else {
                        CHEST
                    };
                    self.make_object_at(box_, spot.x, spot.y, true, false);
                }
            }
            // Maybe some graffiti.
            if self
                .rng
                .below(27 + 3 * self.topology.depth(self.hero.level).abs())
                == 0
            {
                let (message, pristine) = self.random_engraving();
                if !message.is_empty() {
                    let mut spot;
                    loop {
                        (_, spot) = self
                            .level
                            .random_room_free_spot(current_room, &mut self.rng);
                        let terrain = self
                            .level
                            .cell(spot)
                            .expect("random_room_free_spot() picks a spot in the room")
                            .terrain;
                        if !(terrain != crate::dungeon::level::Terrain::Room
                            && self.rng.below(40) == 0)
                        {
                            break;
                        }
                    }
                    if self
                        .level
                        .cell(spot)
                        .expect("random_room_free_spot() picks a spot in the room")
                        .terrain
                        == crate::dungeon::level::Terrain::Room
                    {
                        self.make_engraving_at(
                            spot.x,
                            spot.y,
                            &message,
                            Some(&pristine),
                            0,
                            crate::action::engrave::MARK,
                        );
                    }
                }
            }
        }
        // skip_nonrogue:
        if self.rng.below(3) == 0 {
            let (found, spot) = self
                .level
                .random_room_free_spot(current_room, &mut self.rng);
            if found {
                self.make_random_object_at(RANDOM_CLASS, spot.x, spot.y, true);
                let mut tries = 0;
                while self.rng.below(5) == 0 {
                    tries += 1;
                    if tries > 100 {
                        // C reports this with impossible().
                        break;
                    }
                    let (found, spot) = self
                        .level
                        .random_room_free_spot(current_room, &mut self.rng);
                    if found {
                        self.make_random_object_at(RANDOM_CLASS, spot.x, spot.y, true);
                    }
                }
            }
        }
    }

    /// The level's bonus items at `position`: food on the level with the Mines
    /// branch, or above the Oracle a supply chest; true for a chest.
    /// C: mklev.c:fill_ordinary_room()
    fn make_bonus_items(&mut self, spot: Coord) -> bool {
        use crate::object::creation::SPBOOK_NO_NOVEL;
        use nethack_data::tables::ids::{
            ARMOR_CLASS, CHEST, CRAM_RATION, FOOD_CLASS, FOOD_RATION, GEM_CLASS, LARGE_BOX,
            LEMBAS_WAFER, POT_EXTRA_HEALING, POT_GAIN_ENERGY, POT_HEALING, POT_SPEED, POTION_CLASS,
            RING_CLASS, SCR_CONFUSE_MONSTER, SCR_ENCHANT_ARMOR, SCR_ENCHANT_WEAPON,
            SCR_SCARE_MONSTER, SCROLL_CLASS, SPE_HEALING, WAN_DIGGING, WEAPON_CLASS,
        };
        let address = self.hero.level;
        let mines = self.topology.special_dungeons.mines;
        let oracle = self.topology.named_levels["oracle"];
        let branch_here = self
            .topology
            .is_branch_level(address)
            .map(|i| &self.topology.connections[i]);
        if let Some(branch) = branch_here
            && address.dungeon != mines
            && (branch.end1.dungeon == mines || branch.end2.dungeon == mines)
        {
            let object_type = if self.rng.below(5) < 3 {
                FOOD_RATION
            } else if self.rng.below(2) != 0 {
                CRAM_RATION
            } else {
                LEMBAS_WAFER
            };
            self.make_object_at(object_type, spot.x, spot.y, true, false);
            return false;
        }
        if !(address.dungeon == oracle.dungeon
            && address.level < oracle.level
            && self.rng.below(3) != 0)
        {
            return false;
        }
        // Twice as likely to be chests as large boxes, unlike other boxes.
        let box_ = if self.rng.below(3) != 0 {
            CHEST
        } else {
            LARGE_BOX
        };
        let supply_chest = self.make_object_at(box_, spot.x, spot.y, false, false);
        let locked = self.rng.below(6) != 0;
        self.objects.get_mut(supply_chest).locked = locked;
        const SUPPLY_ITEMS: [ObjectTypeId; 9] = [
            POT_EXTRA_HEALING,
            POT_SPEED,
            POT_GAIN_ENERGY,
            SCR_ENCHANT_WEAPON,
            SCR_ENCHANT_ARMOR,
            SCR_CONFUSE_MONSTER,
            SCR_SCARE_MONSTER,
            WAN_DIGGING,
            SPE_HEALING,
        ];
        let mut tries = 0;
        loop {
            // Half the time a potion of healing.
            let object_type = if self.rng.below(2) != 0 {
                POT_HEALING
            } else {
                SUPPLY_ITEMS[self.rng.below(SUPPLY_ITEMS.len() as i32) as usize]
            };
            let object = self.make_object(object_type, true, false);
            if object_type == POT_HEALING && self.rng.below(2) != 0 {
                self.objects.get_mut(object).quantity = 2;
                self.objects.get_mut(object).weight =
                    self.objects.weight(&self.catalog, object) as u32;
            }
            let cursed = self.objects.get(object).cursed;
            self.add_to_container(supply_chest, object);
            tries += 1;
            if tries == 50 {
                // C reports this with impossible().
                break;
            }
            // At least one noncursed item, sometimes more.
            if !(cursed || self.rng.below(5) == 0) {
                break;
            }
        }
        // Maybe a random item too, leaning to low-level spellbooks; no
        // tools, since chests don't fit in chests.
        if self.rng.below(3) != 0 {
            const EXTRA_CLASSES: [i8; 10] = [
                FOOD_CLASS,
                WEAPON_CLASS,
                ARMOR_CLASS,
                GEM_CLASS,
                SCROLL_CLASS,
                POTION_CLASS,
                RING_CLASS,
                SPBOOK_NO_NOVEL,
                SPBOOK_NO_NOVEL,
                SPBOOK_NO_NOVEL,
            ];
            let class = EXTRA_CLASSES[self.rng.below(EXTRA_CLASSES.len() as i32) as usize];
            let mut object = self.make_random_object(class, false);
            if class == SPBOOK_NO_NOVEL {
                // Keep the lower-level of several books.
                let passes = if self.topology.depth(address) > 2 {
                    2
                } else {
                    3
                };
                for _ in 0..passes {
                    let second_object = self.make_random_object(class, false);
                    let level = |game: &Game, o| {
                        game.catalog.object_types.types[game.objects.get(o).kind.index()]
                            .spell_level()
                    };
                    if level(self, object) <= level(self, second_object) {
                        self.free_object(second_object);
                    } else {
                        self.free_object(object);
                        object = second_object;
                    }
                }
            }
            self.add_to_container(supply_chest, object);
        }
        // add_to_container() leaves the container's weight alone.
        self.objects.get_mut(supply_chest).weight =
            self.objects.weight(&self.catalog, supply_chest) as u32;
        // No second chest in this room.
        true
    }
}

impl Level {
    /// A free spot in `room` away from doors and features, if one turns up
    /// in 200 tries.
    /// C: mklev.c:find_okay_roompos()
    fn find_ok_room_position(
        &self,
        rng: &mut GameRng,
        room: crate::dungeon::level::RoomHandle,
    ) -> Option<Coord> {
        for _ in 0..200 {
            let (found, coordinate) = self.random_room_free_spot(room, rng);
            if !found {
                return None;
            }
            if !self.occupied(coordinate) && !self.next_to_door(coordinate) {
                return Some(coordinate);
            }
        }
        None
    }
}

impl Game {
    /// The last steps of making a level: undiggable edges, buried gold and
    /// gems, room numbers and wall display modes.
    /// C: mklev.c:level_finalize_topology()
    pub fn level_finalize_topology(&mut self) {
        self.bound_digging();
        self.mineralize(-1, -1, -1, -1, false);
        self.level_generation.making_level = false;
        // xstart and ystart aren't saved with the level.
        self.level_generation.map_origin_x = 0;
        self.level_generation.map_origin_y = 0;
        // has_morgue is cleared once the morgue is entered; graveyard stays.
        if self.level.has_morgue {
            self.level.graveyard = true;
        }
        if !self.level.is_maze {
            for index in 0..self.level.rooms.len() {
                self.level
                    .topologize_by_reference(crate::dungeon::level::RoomHandle::Room(index));
            }
        }
        self.level.set_wall_state();
        // Entering many kinds of room clears their kind; orig_kind keeps it.
        // C's rooms array holds the subrooms too.
        for room in self.level.rooms.iter_mut().chain(&mut self.level.subrooms) {
            room.original_kind = room.kind;
        }
    }

    /// Makes a level from level file `s` (or, for an empty `s`, from the
    /// dungeon's proto file), picking one of a special level's variants,
    /// then fills its special rooms as `generate_level()` does for every level.
    /// C's SPLEVTYPE override applies only in wizard mode. C makes a random
    /// maze when a level file fails to load; the port reports the error.
    /// C: mkmaze.c:makemaz()
    /// C: mkmaze.c:check_ransacked()
    /// C: mklev.c:makelevel()
    fn make_maze(&mut self, data_dir: &Path, s: &str) -> Result<(), LevelGenerationError> {
        let address = self.hero.level;
        let variant_count = self
            .topology
            .is_special(address)
            .map_or(0, |special| special.definition.random_variants);
        let level_file = if !s.is_empty() {
            if variant_count > 0 {
                format!("{s}-{}", self.rng.roll(variant_count))
            } else {
                s.to_owned()
            }
        } else {
            let dungeon = &self.topology.dungeons[address.dungeon as usize];
            let proto = dungeon
                .definition
                .proto_file
                .clone()
                .expect("a level with no name of its own is in a dungeon with a proto file");
            if dungeon.level_count > 1 {
                if variant_count > 0 {
                    format!("{proto}{}-{}", address.level, self.rng.roll(variant_count))
                } else {
                    format!("{proto}{}", address.level)
                }
            } else if variant_count > 0 {
                format!("{proto}-{}", self.rng.roll(variant_count))
            } else {
                proto
            }
        };
        // This kludge only works as long as Orcish Town is minetn-1.
        self.level_extras.ransacked = self.hero.level.dungeon
            == self.topology.special_dungeons.mines
            && level_file == "minetn-1";
        self.level_generation.making_themed_rooms = false;
        self.level_generation.making_level = true;
        self.load_special(data_dir, &format!("{level_file}.lua"))?;
        // Some levels can end up with dead monsters.
        self.free_dead_monsters();
        // As C's `makelevel()`, after makemaz().
        for index in 0..self.level.rooms.len() {
            self.fill_special_room(crate::dungeon::level::RoomHandle::Room(index))
                .map_err(LevelGenerationError::Unsupported)?;
        }
        Ok(())
    }

    /// Makes up (`up`) or down stairs at `at`, unless the level is at
    /// that end of its dungeon; `force` makes the spot floor first.
    /// C: mklev.c:mkstairs()
    pub(crate) fn place_stairs(&mut self, at: Coord, up: bool, force: bool) {
        let Coord { x, y } = at;
        use crate::dungeon::level::Terrain;
        assert!(
            x != 0 && crate::dungeon::level::is_on_map(x, y),
            "mkstairs: bogus stair attempt at <{x},{y}>"
        );
        if force {
            self.level
                .cell_mut(Coord { x, y })
                .expect("the assert above checked that the spot is on the map")
                .terrain = Terrain::Room;
        }
        // C reports stairs on anything but floor, corridor or ice with
        // impossible().
        let address = self.hero.level;
        let num_levels = self.topology.dungeons[address.dungeon as usize].level_count;
        // No regular stairs off an end of the dungeon.
        if address.level == if up { 1 } else { num_levels } {
            return;
        }
        let destination = crate::dungeon::LevelAddress {
            dungeon: address.dungeon,
            level: address.level + if up { -1 } else { 1 },
        };
        self.level
            .stairway_add(Coord { x, y }, up, false, destination);
        self.set_terrain_if_allowed(x, y, Terrain::Stairs as i8);
        self.level
            .cell_mut(Coord { x, y })
            .expect("the assert above checked that the spot is on the map")
            .door_flags = if up {
            crate::dungeon::level::LA_UP
        } else {
            crate::dungeon::level::LA_DOWN
        };
    }

    /// Makes the walls at the level's edges undiggable, and those past them
    /// impossible to phase through.
    /// C: mkmaze.c:bound_digging()
    fn bound_digging(&mut self) {
        use crate::dungeon::level::{W_NONDIGGABLE, W_NONPASSWALL};
        if self.topology.is_named(self.hero.level, "earth") {
            return; // everything diggable here
        }
        let (min_x, min_y, max_x, max_y) = self.level.extents();
        for x in 0..crate::dungeon::level::COLNO as i16 {
            for y in 0..crate::dungeon::level::ROWNO as i16 {
                let cell = self
                    .level
                    .cell_mut(Coord { x, y })
                    .expect("x and y run over the map's columns and rows");
                if cell.terrain <= crate::dungeon::level::Terrain::DrawbridgeWall {
                    if y <= min_y || y >= max_y || x <= min_x || x >= max_x {
                        cell.door_flags |= W_NONDIGGABLE;
                    }
                    if y < min_y || y > max_y || x < min_x || x > max_x {
                        cell.door_flags |= W_NONPASSWALL;
                    }
                }
            }
        }
    }

    /// Kelp in water, and gold and gems buried in or lying on solid rock.
    /// C: mklev.c:mineralize()
    /// C: mklev.c:water_has_kelp()
    pub(crate) fn mineralize(
        &mut self,
        kelp_pool: i32,
        kelp_moat: i32,
        gold_percent: i32,
        gem_percent: i32,
        skip_level_checks: bool,
    ) {
        use crate::dungeon::level::Terrain;
        use nethack_data::tables::ids::{GEM_CLASS, GOLD_PIECE, KELP_FROND, ROCK};
        let kelp_pool = if kelp_pool < 0 { 10 } else { kelp_pool };
        let kelp_moat = if kelp_moat < 0 { 30 } else { kelp_moat };
        let address = self.hero.level;
        // Kelp, except on the Plane of Water.
        if !skip_level_checks && self.topology.in_endgame(address) {
            return;
        }
        let water_level = self.topology.is_named(address, "water");
        let terrain = |game: &Game, x: i16, y: i16| {
            game.level
                .cell(Coord { x, y })
                .expect("the loops below keep x and y and their neighbours on the map")
                .terrain
        };
        for x in 2..crate::dungeon::level::COLNO as i16 - 2 {
            for y in 1..crate::dungeon::level::ROWNO as i16 - 1 {
                let t = terrain(self, x, y);
                let has_kelp = (kelp_pool != 0
                    && (t == Terrain::Pool || (t == Terrain::Water && !water_level))
                    && self.rng.below(kelp_pool) == 0)
                    || (kelp_moat != 0 && t == Terrain::Moat && self.rng.below(kelp_moat) == 0);
                if has_kelp {
                    self.make_object_at(KELP_FROND, x, y, true, false);
                }
            }
        }
        // Almost all special levels are excluded.
        if !skip_level_checks {
            let special = self
                .topology
                .is_special(address)
                .map(|level| level.flags.town);
            let excluded = self.topology.in_hell(address)
                || self.topology.in_v_tower(address)
                || self.topology.is_named(address, "rogue")
                || self.level.arboreal
                || (special.is_some()
                    && !self.topology.is_named(address, "oracle")
                    && (!self.topology.in_mines(address) || special == Some(true)));
            if excluded {
                return;
            }
        }
        let depth = self.topology.depth(address);
        let mut gold_percent = if gold_percent < 0 {
            20 + depth / 3
        } else {
            gold_percent
        };
        let mut gem_percent = if gem_percent < 0 {
            gold_percent / 4
        } else {
            gem_percent
        };
        // The Mines have more goodies; otherwise why mine?
        if !skip_level_checks {
            if self.topology.in_mines(address) {
                gold_percent *= 2;
                gem_percent *= 3;
            } else if self.topology.in_quest(address) {
                gold_percent /= 4;
                gem_percent /= 6;
            }
        }
        // Seed rock with gold and gems.
        for x in 2..crate::dungeon::level::COLNO as i16 - 2 {
            let mut y = 1;
            while y < crate::dungeon::level::ROWNO as i16 - 1 {
                if terrain(self, x, y + 1) != Terrain::Stone {
                    // Nor are the next two spots eligible.
                    y += 2;
                } else if terrain(self, x, y) != Terrain::Stone {
                    // Nor is the next spot.
                    y += 1;
                } else if self
                    .level
                    .cell(Coord { x, y })
                    .expect("the loops keep x and y and their neighbours on the map")
                    .door_flags
                    & crate::dungeon::level::W_NONDIGGABLE
                    == 0
                    && [
                        (x, y - 1),
                        (x + 1, y - 1),
                        (x - 1, y - 1),
                        (x + 1, y),
                        (x - 1, y),
                        (x + 1, y + 1),
                        (x - 1, y + 1),
                    ]
                    .into_iter()
                    .all(|(x, y)| terrain(self, x, y) == Terrain::Stone)
                {
                    if self.rng.below(1000) < gold_percent {
                        let object = self.make_object(GOLD_PIECE, false, false);
                        let quantity = 1 + self.rng.roll(gold_percent * 3);
                        let o = self.objects.get_mut(object);
                        o.position = Coord { x, y };
                        o.quantity = i64::from(quantity);
                        let weight = self.objects.weight(&self.catalog, object) as u32;
                        self.objects.get_mut(object).weight = weight;
                        if self.rng.below(3) == 0 {
                            self.objects.add_to_buried(&mut self.level, object);
                        } else {
                            self.place_object(object, x, y);
                        }
                    }
                    if self.rng.below(1000) < gem_percent {
                        for _ in 0..self.rng.roll(2 + i32::from(address.level) / 3) {
                            let object = self.make_random_object(GEM_CLASS, false);
                            if self.objects.get(object).kind == ROCK {
                                // Discard it.
                                self.free_object(object);
                            } else {
                                let o = self.objects.get_mut(object);
                                o.position = Coord { x, y };
                                if self.rng.below(3) == 0 {
                                    self.objects.add_to_buried(&mut self.level, object);
                                } else {
                                    self.place_object(object, x, y);
                                }
                            }
                        }
                    }
                }
                y += 1;
            }
        }
    }
}

impl crate::level_generation::corridor::CorridorHooks for Game {
    fn boulder(
        &mut self,
        level: &mut Level,
        rng: &mut nethack_data::rng::GameRng,
        position: Coord,
    ) {
        std::mem::swap(&mut self.rng, rng);
        let boulder = self.make_object(nethack_data::tables::ids::BOULDER, true, false);
        std::mem::swap(&mut self.rng, rng);
        self.place_corridor_boulder(level, boulder, position);
    }

    fn door_context(&self) -> crate::level_generation::corridor::DoorContext {
        use nethack_data::tables::ids::{G_GONE, PM_GIANT_MIMIC, PM_LARGE_MIMIC, PM_SMALL_MIMIC};
        let gone = |species: Species| {
            self.catalog.monster_vitals[species.index()]
                .flags
                .intersects(G_GONE)
        };
        crate::level_generation::corridor::DoorContext {
            depth: self.topology.depth(self.hero.level),
            difficulty: self.hero.level_difficulty(&self.topology),
            rogue_level: self.topology.is_named(self.hero.level, "rogue"),
            mimics_gone: gone(PM_SMALL_MIMIC) && gone(PM_LARGE_MIMIC) && gone(PM_GIANT_MIMIC),
        }
    }

    fn door_mimic(
        &mut self,
        level: &mut Level,
        rng: &mut nethack_data::rng::GameRng,
        position: Coord,
    ) {
        self.with_level_and_rng(level, rng, |game| {
            let monster_type = game.random_species_of_class(
                nethack_data::tables::ids::S_MIMIC,
                GenerationFlags::empty(),
            );
            let mimic = game.make_monster(
                monster_type,
                position,
                nethack_data::tables::ids::NO_MM_FLAGS,
            );
            if let Some(mimic) = mimic {
                game.set_mimic_appearance(mimic);
            }
        });
    }
}

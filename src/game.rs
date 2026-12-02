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
use crate::monst::MonsterStore;
use crate::obj::ObjectStore;
use crate::objects::ObjectTypes;
use crate::rng::GameRng;
use crate::role::{NUM_ROLES, QuestStatus, RoleFilter};
use crate::tables::ids::G_NOCORPSE;
use crate::tables::{MONSTERS, MonsterType, RACES, ROLES, Race, Role};

/// An object's identity: C `o_id`. Objects refer to each other by id
/// rather than by pointer ([ADR 0004](../docs/adr/0004-game-state-model.md)).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ObjectId(pub u32);

/// A monster's identity: C `m_id` (ADR 0004).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MonsterId(pub u32);

/// The hero; the original C type is `struct you`. Fields are added as the
/// code that reads them is ported. The default is C's zeroed `u`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Hero {
    /// C `u.uz`: the level the hero is on.
    pub level: LevelAddress,
    /// C `u.ux`, `u.uy`.
    pub position: Coord,
    /// C `u.ulevel`: the experience level.
    pub ulevel: i32,
    /// C `u.ualign`.
    pub ualign: UAlign,
    /// C `u.uhave`.
    pub uhave: UHave,
}

/// The hero's alignment; the original C type is `struct align`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct UAlign {
    /// C `type`: `A_CHAOTIC` (-1), `A_NEUTRAL` (0) or `A_LAWFUL` (1).
    pub type_: i8,
    /// C `record`: the alignment record.
    pub record: i32,
    /// C `abuse`: how often the hero has abused the alignment.
    pub abuse: u32,
}

/// The special items the hero carries; the original C type is
/// `struct u_have`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct UHave {
    pub amulet: bool,
    pub bell: bool,
    pub book: bool,
    pub menorah: bool,
    pub questart: bool,
}

/// C `sizeof(struct tribute_info)`, which C saves in the context as
/// `tributesz` so that later versions can skip the tribute data.
pub const TRIBUTE_INFO_C_SIZE: usize = 16;

/// What the game has recorded about one monster type; the original C type
/// is `struct mvitals`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MonsterVitals {
    /// C `born`, `died`: how many were created and killed (at most 255).
    pub born: u8,
    pub died: u8,
    /// C `mvflags`: `G_GENOD`, `G_EXTINCT` and `G_NOCORPSE` (`G_*`).
    pub mvflags: u8,
    pub seen_close: bool,
    pub photographed: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum LevelGenerationError {
    #[error(transparent)]
    Lua(#[from] crate::lua::LuaError),
    #[error(transparent)]
    Level(#[from] LevelError),
    #[error("level generation path is not ported yet: {0}")]
    Unsupported(&'static str),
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
    /// C `objects[]` with `svb.bases` and `go.oclass_prob_totals`.
    pub objects: ObjectTypes,
    /// C `mons[]`: the monster types; `role_init()` changes the quest
    /// monsters for each game.
    pub monsters: Vec<MonsterType>,
    /// C `svm.mvitals`, one per monster type.
    pub mvitals: Vec<MonsterVitals>,
    /// C `gu.urole`, `gu.urace`: the hero's role and race, which
    /// `role_init()` copies from the tables and adjusts.
    pub urole: Role,
    pub urace: Race,
    /// C `svq.quest_status`.
    pub quest_status: QuestStatus,
    /// C `svp.plname`: the player's name.
    pub plname: String,
    /// C `svp.pl_character`: the role name, or what the player gave for it.
    pub pl_character: String,
    /// C `gr.rfilter`.
    pub rfilter: RoleFilter,
    /// Every object and monster, by id; the lists below and in `Level`
    /// link them.
    pub objs: ObjectStore,
    pub monsts: MonsterStore,
    /// C `gi.invent`: the hero's inventory.
    pub invent: Option<ObjectId>,
    /// C `gm.migrating_objs`, `gb.billobjs`: objects moving to another
    /// level, and used-up objects on a shop bill.
    pub migrating_objs: Option<ObjectId>,
    pub billobjs: Option<ObjectId>,
    /// C `gm.migrating_mons`, `gm.mydogs`: monsters moving to another level,
    /// and those following the hero there.
    pub migrating_mons: Option<MonsterId>,
    pub mydogs: Option<MonsterId>,
    /// C `gt.timer_base` (in timeout order) and `svt.timer_id`, the next
    /// timer's id.
    pub timers: Vec<crate::timeout::Timer>,
    pub timer_id: u64,
    /// The artifacts of this game.
    pub artifacts: crate::artifact::Artifacts,
    /// C `gi.in_mklev`: a level is being made.
    pub in_mklev: bool,
    /// C `gi.in_mk_themerooms` and `gt.themeroom_failed`.
    pub in_mk_themerooms: bool,
    pub themeroom_failed: bool,
    /// C's global `wizard` mode flag.
    pub wizard: bool,
    /// C `gc.coder->croom`: the room whose contents callback is running.
    pub current_room: Option<crate::level::RoomRef>,
    /// C `gz.zombify`: a corpse being made may rise as a zombie.
    pub zombify: bool,
    /// C `gm.mkcorpstat_norevive`: corpses made now never revive.
    pub mkcorpstat_norevive: bool,
    /// C `gl.light_base`: the light sources, first first.
    pub lights: Vec<crate::light::LightSource>,
    /// The objects Lua scripts refer to: each `obj` userdata holds an index
    /// here. `Some(id)` names a live object; `None` one freed while the
    /// script held it (C's `OBJ_LUAFREE`) or no object.
    pub lua_obj_slots: Vec<Option<Option<ObjectId>>>,
    /// Selection userdata holds an index here, like `obj` holds object ids.
    pub lua_selection_slots: Vec<Option<crate::lua::selection::Selection>>,
    /// C `gx.xstart`, `gy.ystart`: the origin of the map part a level
    /// script is placing, which script coordinates are relative to.
    pub xstart: i16,
    pub ystart: i16,
    /// C `gx.xsize`, `gy.ysize`: dimensions of the map part being placed.
    pub xsize: i16,
    pub ysize: i16,
    /// C `gl.launchplace`: a teleport trap destination a level script gave,
    /// relative to the map being placed.
    pub launchplace: crate::level::Coord,
    /// C `gx.x_maze_max`, `gy.y_maze_max`: the maze area's far corner.
    pub x_maze_max: i16,
    pub y_maze_max: i16,
    /// C `align_shift()`'s statics: the turn it last looked up whether the
    /// hero's level is special, and the special level it found. Like C, it
    /// is not refreshed when the hero changes level within a turn.
    pub align_shift_cache: Option<(i64, Option<LevelAddress>)>,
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
            objects: ObjectTypes::default(),
            monsters: MONSTERS.to_vec(),
            mvitals: vec![MonsterVitals::default(); MONSTERS.len() - 1],
            // C's zeroed globals; the tables' terminators are all zero.
            urole: ROLES[NUM_ROLES],
            urace: RACES[RACES.len() - 1],
            quest_status: QuestStatus::default(),
            plname: String::new(),
            pl_character: String::new(),
            rfilter: RoleFilter::default(),
            objs: ObjectStore::default(),
            monsts: MonsterStore::default(),
            invent: None,
            migrating_objs: None,
            billobjs: None,
            migrating_mons: None,
            mydogs: None,
            timers: Vec::new(),
            timer_id: 1,
            artifacts: crate::artifact::Artifacts::default(),
            in_mklev: false,
            in_mk_themerooms: false,
            themeroom_failed: false,
            wizard: false,
            current_room: None,
            zombify: false,
            mkcorpstat_norevive: false,
            lights: Vec::new(),
            lua_obj_slots: Vec::new(),
            lua_selection_slots: Vec::new(),
            xstart: 0,
            ystart: 0,
            xsize: 0,
            ysize: 0,
            launchplace: crate::level::Coord { x: 0, y: 0 },
            x_maze_max: (crate::level::COLNO as i16 - 1) & !1,
            y_maze_max: (crate::level::ROWNO as i16 - 1) & !1,
            align_shift_cache: None,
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

    /// Starts a new game, up to the first level: resets the counters and
    /// monster records, shuffles the object descriptions, settles the
    /// hero's role and builds the dungeon. C goes on to the artifacts, the
    /// hero's inventory and level 1, which are not ported yet.
    ///
    /// C also turns off monster noticing and redraws the status line
    /// (display, not ported yet), and reads the game's UUID, which the
    /// oracle build leaves empty (see the compatibility baseline).
    /// C: allmain.c:newgame()
    pub fn newgame(&mut self, data_dir: &Path, wizard: bool) -> Result<(), DungeonError> {
        self.wizard = wizard;
        self.context.ident = 2; // id 1 is the hero's (C gy.youmonst)
        self.context.warnlevel = 1;
        self.context.next_attrib_check = 600;
        self.context.tribute.enabled = true;
        self.context.tribute.tributesz = TRIBUTE_INFO_C_SIZE;

        for (vitals, monster) in self.mvitals.iter_mut().zip(&self.monsters) {
            vitals.mvflags = (monster.geno & G_NOCORPSE) as u8;
        }
        self.objects.init_objects(&mut self.rng);
        self.flags.pantheon = -1; // role_init() sets it
        self.role_init();

        let filecode = self.urole.filecode.expect("role_init() chose a role");
        self.init_dungeons(data_dir, wizard, filecode)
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

    /// C: sp_lev.c:reset_xystart_size()
    pub fn reset_xystart_size(&mut self) {
        self.xstart = 1;
        self.ystart = 0;
        self.xsize = crate::level::COLNO as i16 - 1;
        self.ysize = crate::level::ROWNO as i16;
    }

    /// Generates the rooms of an ordinary level, including the Lua-driven
    /// themed-room selection used by the Dungeons of Doom. The caller performs
    /// `makelevel()`'s subsequent sort, stairs and corridor steps.
    ///
    /// Only top-level `des.room` calls without contents callbacks are supported
    /// so far; other themes fail explicitly rather than silently diverging.
    /// C: mklev.c:makerooms()
    pub fn make_rooms<'g>(
        &'g mut self,
        data_dir: &Path,
    ) -> Result<LuaEngine<'g>, LevelGenerationError> {
        let theme_file = self.topology.dungeons[self.hero.level.dungeon as usize]
            .definition
            .theme_rooms
            .clone();
        let Some(theme_file) = theme_file else {
            let depth = self.topology.depth(self.hero.level);
            while self.level.rooms.len() < crate::level::MAX_ROOMS - 1 {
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
            }
            return Ok(LuaEngine::new(self)?);
        };

        let mut engine = LuaEngine::new(self)?;
        engine.load_nhlib(data_dir)?;
        engine.load_file(&data_dir.join(theme_file))?;
        engine.game_mut().reset_xystart_size();
        engine.game_mut().in_mk_themerooms = true;
        engine.game_mut().themeroom_failed = false;
        engine.call_global("pre_themerooms_generate")?;
        engine.game_mut().in_mk_themerooms = false;

        let mut tried_vault = false;
        let mut themeroom_tries = 0;
        loop {
            let game = engine.game_mut();
            if game.level.rooms.len() >= crate::level::MAX_ROOMS - 1
                || game.level.rects.random(&mut game.rng).is_none()
            {
                break;
            }
            let depth = game.topology.depth(game.hero.level);
            if game.level.rooms.len() >= crate::level::MAX_ROOMS / 6
                && game.rng.rn2(2) != 0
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

            game.in_mk_themerooms = true;
            game.themeroom_failed = false;
            engine.call_global("themerooms_generate")?;
            let game = engine.game_mut();
            game.in_mk_themerooms = false;
            if game.themeroom_failed {
                let previous_tries = themeroom_tries;
                themeroom_tries += 1;
                if previous_tries > 10 || game.level.rooms.len() >= crate::level::MAX_ROOMS / 6 {
                    break;
                }
            }
        }

        let game = engine.game_mut();
        game.reset_xystart_size();
        game.in_mk_themerooms = true;
        game.themeroom_failed = false;
        engine.call_global("post_themerooms_generate")?;
        engine.game_mut().in_mk_themerooms = false;
        Ok(engine)
    }

    /// C: mklev.c:join()
    pub fn join(&mut self, a: usize, b: usize, nxcor: bool) -> bool {
        let mut level = std::mem::take(&mut self.level);
        let mut rng = std::mem::replace(&mut self.rng, crate::rng::GameRng::new(0, 0));
        let result = level.join_with(a, b, nxcor, &mut rng, self);
        self.level = level;
        self.rng = rng;
        result
    }

    /// Runs `f` with `level` and `rng`, which corridor generation has taken
    /// out of the game, back in place.
    fn with_level_and_rng<R>(
        &mut self,
        level: &mut Level,
        rng: &mut crate::rng::GameRng,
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
    pub fn makecorridors(&mut self) {
        let mut level = std::mem::take(&mut self.level);
        let mut rng = std::mem::replace(&mut self.rng, crate::rng::GameRng::new(0, 0));
        level.makecorridors_with(&mut rng, self);
        self.level = level;
        self.rng = rng;
    }

    /// Selects and generates an ordinary level through corridor creation.
    /// Special levels, mazes and the post-corridor steps remain separate
    /// Phase 4 items.
    /// C: mklev.c:makelevel()
    pub fn makelevel(&mut self, data_dir: &Path) -> Result<(), LevelGenerationError> {
        let address = self.hero.level;
        self.oinit();
        self.clear_level_structures();
        let rogue_level = self.topology.is_named(address, "rogue");
        if self.topology.is_special(address).is_some() && !rogue_level {
            return Err(LevelGenerationError::Unsupported("special levels"));
        }
        let definition = &self.topology.dungeons[address.dungeon as usize].definition;
        if definition.proto_file.is_some() || definition.fill_level.is_some() {
            return Err(LevelGenerationError::Unsupported("dungeon maze levels"));
        }
        if self.topology.in_quest(address) {
            return Err(LevelGenerationError::Unsupported("quest filler levels"));
        }
        let medusa = self
            .topology
            .named_levels
            .get("medusa")
            .expect("init_dungeons() places Medusa");
        let below_medusa = address.dungeon == medusa.dungeon
            && self.topology.depth(address) > self.topology.depth(*medusa);
        if self.topology.in_hell(address) || (self.rng.rn2(5) != 0 && below_medusa) {
            return Err(LevelGenerationError::Unsupported("random mazes"));
        }
        if rogue_level {
            return Err(LevelGenerationError::Unsupported("Rogue level"));
        }

        self.in_mklev = true;
        let mut themes = self.make_rooms(data_dir)?;
        let game = themes.game_mut();
        game.level.sort_rooms();
        game.level.generate_stairs(
            address,
            game.topology.dungeons[address.dungeon as usize].num_levels,
            &mut game.rng,
        )?;
        game.makecorridors();
        Ok(())
    }

    /// C: o_init.c:oinit()
    pub fn oinit(&mut self) {
        let lev = self
            .topology
            .ledger_no(self.hero.level)
            .min(self.topology.maxledgerno());
        self.objects.setgemprobs(lev);
    }

    /// Starts a new, empty level. The level's object and monster records
    /// are dropped with it; C leaves freeing them to whoever saved or
    /// discarded the previous level.
    /// C: mklev.c:clear_level_structures()
    pub fn clear_level_structures(&mut self) {
        self.level = Level::default();
        self.level.rndmongen = true;
        self.level.temperature = i8::from(self.topology.in_hell(self.hero.level));
        self.reset_xystart_size();
    }

    /// Checks for bones in an empty playground. Reading an existing bones
    /// file belongs to Phase 10.
    /// C: bones.c:getbones()
    pub fn getbones_from_empty_playground(&mut self) -> bool {
        if !self.flags.bones {
            return false;
        }
        if self.rng.rn2(3) != 0 && !self.wizard {
            return false;
        }
        false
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
        self.hero.level = address;
        self.hero.position = level.place_hero_upstairs(address, &mut self.rng)?;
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

impl crate::corridor::CorridorHooks for Game {
    fn boulder(&mut self, level: &mut Level, rng: &mut crate::rng::GameRng, position: Coord) {
        std::mem::swap(&mut self.rng, rng);
        let boulder = self.mksobj(crate::tables::ids::BOULDER, true, false);
        std::mem::swap(&mut self.rng, rng);
        self.place_corridor_boulder(level, boulder, position.x, position.y);
    }

    fn door_context(&self) -> crate::corridor::DoorContext {
        use crate::tables::ids::{G_GONE, PM_GIANT_MIMIC, PM_LARGE_MIMIC, PM_SMALL_MIMIC};
        let gone = |pm: i16| u16::from(self.mvitals[pm as usize].mvflags) & G_GONE != 0;
        crate::corridor::DoorContext {
            depth: self.topology.depth(self.hero.level),
            difficulty: self.level_difficulty(),
            rogue_level: self.topology.is_named(self.hero.level, "rogue"),
            mimics_gone: gone(PM_SMALL_MIMIC) && gone(PM_LARGE_MIMIC) && gone(PM_GIANT_MIMIC),
        }
    }

    fn door_mimic(&mut self, level: &mut Level, rng: &mut crate::rng::GameRng, position: Coord) {
        self.with_level_and_rng(level, rng, |game| {
            let ptr = game.mkclass(crate::tables::ids::S_MIMIC, 0);
            let mimic = game.makemon(ptr, position.x, position.y, crate::tables::ids::NO_MM_FLAGS);
            if let Some(mimic) = mimic {
                game.set_mimic_sym(mimic);
            }
        });
    }
}

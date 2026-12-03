//! Level generation for ordinary levels (`mklev.c`): `makelevel()` and the
//! steps it runs, plus the coder state it shares with `sp_lev.c`.

use std::path::Path;

use crate::game::Game;
use crate::level::{Coord, Level, LevelError};
use crate::lua::LuaEngine;

#[derive(Debug, thiserror::Error)]
pub enum LevelGenerationError {
    #[error(transparent)]
    Lua(#[from] crate::lua::LuaError),
    #[error(transparent)]
    Level(#[from] LevelError),
    #[error("level generation path is not ported yet: {0}")]
    Unsupported(&'static str),
}

impl Game {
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
        // A branch level needs one more room before it gets a special one.
        let branchp = game.topology.is_branchlev(address);
        let mut room_threshold = if branchp.is_some() { 4 } else { 3 };
        game.makecorridors();
        game.make_niches();
        // C's mklev_sanity_check() only reports problems, and only with
        // sanity checking or the fuzzer on.
        game.make_vault(&mut room_threshold);
        game.make_special_room(room_threshold);

        // skip0: the dungeon branch, if this level has one.
        let prevstairs = game.level.stairs.len();
        game.place_branch(branchp, 0, 0);
        // Level 1's up stairs are branch stairs; mark them traversed, as if
        // the hero had just come down them.
        if address.dungeon == 0 && address.level == 1 && game.level.stairs.len() != prevstairs {
            game.level.stairs[0].traversed = true;
        }
        Ok(())
    }

    /// Makes up to one special room, of a type that depends on depth. Only
    /// the room's type is set; it is stocked at the end of `makelevel()`.
    /// C: mklev.c:makelevel()
    pub fn make_special_room(&mut self, room_threshold: i32) {
        use crate::level::RoomKind;
        use crate::tables::ids::{G_GONE, PM_COCKATRICE, PM_KILLER_BEE, PM_LEPRECHAUN, PM_SOLDIER};
        let u_depth = self.topology.depth(self.hero.level);
        let medusa = self.topology.named_levels["medusa"];
        let gone =
            |game: &Game, pm: i16| u16::from(game.mvitals[pm as usize].mvflags) & G_GONE != 0;
        let nroom = self.level.rooms.len() as i32;
        let kind = if (self.wizard && std::env::var_os("SHOPTYPE").is_some())
            || (u_depth > 1
                && u_depth < self.topology.depth(medusa)
                && nroom >= room_threshold
                && self.rng.rn2(u_depth) < 3)
        {
            Some(RoomKind::Shop)
        } else if u_depth > 4 && self.rng.rn2(6) == 0 {
            Some(RoomKind::Court)
        } else if u_depth > 5 && self.rng.rn2(8) == 0 && !gone(self, PM_LEPRECHAUN) {
            Some(RoomKind::Leprehall)
        } else if u_depth > 6 && self.rng.rn2(7) == 0 {
            Some(RoomKind::Zoo)
        } else if u_depth > 8 && self.rng.rn2(5) == 0 {
            Some(RoomKind::Temple)
        } else if u_depth > 9 && self.rng.rn2(5) == 0 && !gone(self, PM_KILLER_BEE) {
            Some(RoomKind::Beehive)
        } else if u_depth > 11 && self.rng.rn2(6) == 0 {
            Some(RoomKind::Morgue)
        } else if u_depth > 12 && self.rng.rn2(8) == 0 && self.antholemon().is_some() {
            Some(RoomKind::Anthole)
        } else if u_depth > 14 && self.rng.rn2(4) == 0 && !gone(self, PM_SOLDIER) {
            Some(RoomKind::Barracks)
        } else if u_depth > 15 && self.rng.rn2(6) == 0 {
            Some(RoomKind::Swamp)
        } else if u_depth > 16 && self.rng.rn2(8) == 0 && !gone(self, PM_COCKATRICE) {
            Some(RoomKind::Cocknest)
        } else {
            None
        };
        if let Some(kind) = kind {
            self.do_mkroom(kind);
        }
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
        self.made_branch = false;
        self.reset_xystart_size();
    }
}

/// C `FILL_NONE` and `FILL_NORMAL`: whether a room gets its contents.
pub(crate) const FILL_NONE: i8 = 0;
pub(crate) const FILL_NORMAL: i8 = 1;

impl Game {
    /// The vault step of `makelevel()`: turns the spot `makerooms()`
    /// reserved, or a new one, into a gold-filled vault, perhaps with the
    /// portal to Fort Ludios and a teleporter niche leading into it.
    /// C: mklev.c:makelevel()
    pub fn make_vault(&mut self, room_threshold: &mut i32) {
        let Some(reserved) = self.level.vault_position else {
            return;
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
            return;
        }
        self.level.add_generated_room_of_kind(
            vault_x,
            vault_y,
            vault_x + w,
            vault_y + h,
            true,
            crate::level::RoomKind::Vault,
        );
        self.level.has_vault = true;
        *room_threshold += 1;
        let vault = self.level.rooms.len() - 1;
        self.level.rooms[vault].needfill = FILL_NORMAL;
        self.fill_special_room(crate::level::RoomRef::Room(vault))
            .expect("vaults are ported");
        self.mk_knox_portal(vault_x + w, vault_y + h);
        if !self.level.noteleport && self.rng.rn2(3) == 0 {
            self.makevtele();
        }
    }

    /// Stocks a special room whose contents are due. Errors name room types
    /// whose stocking is not ported yet.
    /// C: sp_lev.c:fill_special_room()
    pub fn fill_special_room(
        &mut self,
        reference: crate::level::RoomRef,
    ) -> Result<(), &'static str> {
        use crate::level::RoomKind;
        // Subrooms first, so neither an ordinary outer room nor an unfilled
        // one keeps a special subroom from being filled.
        for subroom in self.level.room(reference).subrooms.clone() {
            self.fill_special_room(crate::level::RoomRef::Subroom(subroom))?;
        }
        let room = self.level.room(reference).clone();
        if matches!(room.kind, RoomKind::Ordinary | RoomKind::Themed) || room.needfill == FILL_NONE
        {
            return Ok(());
        }
        if room.needfill == FILL_NORMAL {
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
                    for x in room.lx..=room.hx {
                        for y in room.ly..=room.hy {
                            let amount = self.rng.rn1(depth.abs() * 100, 51);
                            self.mkgold(i64::from(amount), x, y);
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
    fn mk_knox_portal(&mut self, x: i16, y: i16) {
        let uz = self.hero.level;
        let index = self.topology.dungeon_branch("Fort Ludios");
        let br = self.topology.connections[index].clone();
        let knox = self.topology.named_levels.get("knox").copied();
        let source_is_end2 = knox == Some(br.end1);
        if !source_is_end2 && self.topology.is_branchlev(uz).is_some() {
            // No Knox branch on a level that already has one.
            return;
        }
        let source = if source_is_end2 { br.end2 } else { br.end1 };
        // Already set, or a 2/3 chance of deferring to a later level.
        if (source.dungeon as usize) < self.topology.dungeons.len()
            || (self.rng.rn2(3) != 0 && !self.wizard)
        {
            return;
        }
        let oracle = self.topology.named_levels["oracle"];
        let medusa = self.topology.named_levels["medusa"];
        let quest = &self.topology.connections[self.topology.dungeon_branch("The Quest")];
        let u_depth = self.topology.depth(uz);
        if !(uz.dungeon == oracle.dungeon
            && quest.end1 != uz
            && u_depth > 10
            && u_depth < self.topology.depth(medusa))
        {
            return;
        }
        // Make the current level the source and re-insert the branch.
        let mut br = self.topology.connections.remove(index);
        if source_is_end2 {
            br.end2 = uz;
        } else {
            br.end1 = uz;
        }
        let id = br.id;
        self.topology.insert_connection(br);
        let index = self
            .topology
            .connections
            .iter()
            .position(|branch| branch.id == id)
            .expect("just inserted");
        self.place_branch(Some(index), x, y);
    }

    /// Makes the stairs or portal of branch `br` (an index into the
    /// topology's connections) at (`x`, `y`), or somewhere in a room for 0.
    /// C: mklev.c:place_branch()
    /// C: mklev.c:find_branch_room()
    pub fn place_branch(&mut self, br: Option<usize>, mut x: i16, mut y: i16) {
        use crate::dungeon_init::BranchType;
        let Some(br) = br else {
            return;
        };
        if self.made_branch {
            return;
        }
        if x == 0 {
            assert!(!self.level.rooms.is_empty(), "mazexy() is not ported yet");
            let croom = self
                .level
                .find_stairs_room(&mut self.rng)
                .expect("a level with rooms has a stairs room");
            let m = self
                .level
                .some_xy_space(croom, &mut self.rng)
                .expect("Can't place branch!");
            (x, y) = (m.x, m.y);
        }
        let uz = self.hero.level;
        let branch = self.topology.connections[br].clone();
        let (make_stairs, dest) = if branch.end1 == uz {
            (branch.kind != BranchType::NoEnd1, branch.end2)
        } else {
            (branch.kind != BranchType::NoEnd2, branch.end1)
        };
        if branch.kind == BranchType::Portal {
            self.mkportal(x, y, dest);
        } else if make_stairs {
            let goes_up = if branch.end1 == uz {
                branch.end1_up
            } else {
                !branch.end1_up
            };
            self.level
                .stairway_add(Coord { x, y }, goes_up, false, dest);
            self.set_levltyp(x, y, crate::level::Terrain::Stairs as i8);
            self.level
                .cell_mut(Coord { x, y })
                .expect("on the map")
                .doormask = if goes_up {
                crate::level::LA_UP
            } else {
                crate::level::LA_DOWN
            };
        }
        // Set even without stairs: one branch per level, so a failure now
        // would fail again.
        self.made_branch = true;
    }

    /// A magic portal at (`x`, `y`) to `dest`.
    /// C: mkmaze.c:mkportal()
    pub fn mkportal(&mut self, x: i16, y: i16, dest: crate::dungeon::LevelAddress) {
        // C reports a portal on a portal with impossible().
        if let Some(index) = self.maketrap(Coord { x, y }, crate::tables::ids::MAGIC_PORTAL) {
            self.level.traps[index].destination = dest;
        }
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

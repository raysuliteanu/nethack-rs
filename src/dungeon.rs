// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from dungeon.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Dungeon descriptions and the first stage of `init_dungeons()`.
//!
//! This transfers Lua data and applies dungeon inclusion and level-count
//! rolls. Special-level placement and branch-depth resolution are later stages.

pub(crate) mod ambient_sounds;
pub(crate) mod drawbridge;
pub(crate) mod elemental_planes;
mod holding_traps;
pub(crate) mod ice;
pub mod init;
pub mod level;
mod level_change;
pub mod overview;
mod quest;
pub(crate) mod quest_text;
pub mod region;
pub(crate) mod statue_traps;
pub mod teleport;
pub mod trap;

use std::collections::BTreeMap;

use crate::dungeon::init::{Branch, PlacedLevel, SpecialDungeons};
use crate::lua::{LuaEngine, LuaError};
use nethack_data::rng::GameRng;

const MAX_DUNGEONS: usize = 16;
const MAX_LEVEL: i16 = 32;
/// The most special levels and branches that all dungeons together define.
/// C: LEV_LIMIT, BRANCH_LIMIT
const LEVEL_LIMIT: usize = 50;
const BRANCH_LIMIT: usize = 32;

#[derive(Debug, thiserror::Error)]
pub enum DungeonError {
    #[error(transparent)]
    Lua(#[from] LuaError),
    #[error("too many dungeons: {0} (maximum is {MAX_DUNGEONS})")]
    TooManyDungeons(usize),
    #[error("invalid {field} value: {value}")]
    InvalidValue { field: &'static str, value: String },
    #[error("invalid dungeon topology: {0}")]
    InvalidTopology(String),
}

/// Basic dungeon level address; the original C type is `d_level`.
///
/// Ordered by dungeon, then level, as C's `init_mapseen()` keeps
/// `mapseenchn`: `DungeonState::seen_levels` iterates and saves in this order, so
/// reordering the fields would change save files.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, PartialOrd, Ord)]
pub struct LevelAddress {
    pub dungeon: i16,
    pub level: i16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Alignment {
    Unaligned,
    Lawful,
    Neutral,
    Chaotic,
}

impl Alignment {
    /// C: dungeon.c:get_dgn_align()
    fn from_lua(value: Option<String>) -> Result<Self, DungeonError> {
        match value.as_deref().unwrap_or("unaligned") {
            "unaligned" | "noalign" => Ok(Self::Unaligned),
            "lawful" => Ok(Self::Lawful),
            "neutral" => Ok(Self::Neutral),
            "chaotic" => Ok(Self::Chaotic),
            value => Err(DungeonError::InvalidValue {
                field: "alignment",
                value: value.to_owned(),
            }),
        }
    }
}

/// Flags shared by `dungeon` and `s_level`; the original C type is `d_flags`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LevelFlags {
    pub town: bool,
    pub hellish: bool,
    pub maze_like: bool,
    pub rogue_like: bool,
    pub unconnected: bool,
    pub alignment: Option<Alignment>,
}

impl LevelFlags {
    /// C: dungeon.c:get_dgn_flags()
    fn from_lua(values: Vec<String>, alignment: Option<String>) -> Result<Self, DungeonError> {
        let alignment = match Alignment::from_lua(alignment)? {
            Alignment::Unaligned => None,
            alignment => Some(alignment),
        };
        let mut flags = Self {
            alignment,
            ..Self::default()
        };
        for value in values {
            match value.as_str() {
                "town" => flags.town = true,
                "hellish" => flags.hellish = true,
                "mazelike" => flags.maze_like = true,
                "roguelike" => flags.rogue_like = true,
                "unconnected" => flags.unconnected = true,
                value => {
                    return Err(DungeonError::InvalidValue {
                        field: "flags",
                        value: value.to_owned(),
                    });
                }
            }
        }
        Ok(flags)
    }
}

/// Lua definition for a special level, corresponding to C's `tmplevel` data.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LevelDefinition {
    pub dungeon: i16,
    pub name: String,
    pub bone_id: Option<char>,
    pub chain_level: Option<String>,
    pub base: i32,
    pub range: i32,
    pub random_variants: i32,
    pub chance: i32,
    pub flags: LevelFlags,
}

impl LevelDefinition {
    /// C: dungeon.c:init_dungeon_levels()
    fn from_lua(
        engine: &mut LuaEngine,
        dungeon: i16,
        lua_dungeon: i64,
        lua_level: i64,
    ) -> Result<Self, DungeonError> {
        let name = engine.nested_string_at("dungeon", "levels", lua_dungeon, lua_level, "name")?;
        let bone_tag = engine.nested_optional_string_at(
            "dungeon",
            "levels",
            lua_dungeon,
            lua_level,
            "bonetag",
        )?;
        let chain_level = engine.nested_optional_string_at(
            "dungeon",
            "levels",
            lua_dungeon,
            lua_level,
            "chainlevel",
        )?;
        let base = engine.nested_integer_at("dungeon", "levels", lua_dungeon, lua_level, "base")?;
        let range = engine
            .nested_optional_integer_at("dungeon", "levels", lua_dungeon, lua_level, "range")?
            .unwrap_or(0);
        let random_variants = engine
            .nested_optional_integer_at("dungeon", "levels", lua_dungeon, lua_level, "nlevels")?
            .unwrap_or(0);
        let chance = engine
            .nested_optional_integer_at("dungeon", "levels", lua_dungeon, lua_level, "chance")?
            .unwrap_or(100);
        let alignment = engine.nested_optional_string_at(
            "dungeon",
            "levels",
            lua_dungeon,
            lua_level,
            "alignment",
        )?;
        let flags =
            engine.nested_string_list_at("dungeon", "levels", lua_dungeon, lua_level, "flags")?;

        Ok(Self {
            dungeon,
            name,
            bone_id: bone_tag.as_deref().and_then(|value| value.chars().next()),
            chain_level,
            base: base as i32,
            range: range as i32,
            random_variants: random_variants as i32,
            chance: chance as i32,
            flags: LevelFlags::from_lua(flags, alignment)?,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BranchKind {
    Stair,
    Portal,
    NoDown,
    NoUp,
}

/// Lua definition for a branch connection, corresponding to C's `tmpbranch`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct BranchDefinition {
    pub(crate) parent_dungeon: i16,
    pub(crate) name: String,
    pub(crate) chain_level: Option<String>,
    pub(crate) base: i32,
    pub(crate) range: i32,
    pub(crate) kind: BranchKind,
    pub(crate) up: bool,
}

impl BranchDefinition {
    /// C: dungeon.c:init_dungeon_branches()
    fn from_lua(
        engine: &mut LuaEngine,
        parent_dungeon: i16,
        lua_dungeon: i64,
        lua_branch: i64,
    ) -> Result<Self, DungeonError> {
        let name =
            engine.nested_string_at("dungeon", "branches", lua_dungeon, lua_branch, "name")?;
        let chain_level = engine.nested_optional_string_at(
            "dungeon",
            "branches",
            lua_dungeon,
            lua_branch,
            "chainlevel",
        )?;
        let base =
            engine.nested_integer_at("dungeon", "branches", lua_dungeon, lua_branch, "base")?;
        let range = engine
            .nested_optional_integer_at("dungeon", "branches", lua_dungeon, lua_branch, "range")?
            .unwrap_or(0);
        let kind = match engine
            .nested_optional_string_at(
                "dungeon",
                "branches",
                lua_dungeon,
                lua_branch,
                "branchtype",
            )?
            .as_deref()
            .unwrap_or("stair")
        {
            "stair" => BranchKind::Stair,
            "portal" => BranchKind::Portal,
            "no_down" => BranchKind::NoDown,
            "no_up" => BranchKind::NoUp,
            value => {
                return Err(DungeonError::InvalidValue {
                    field: "branchtype",
                    value: value.to_owned(),
                });
            }
        };
        let direction = engine
            .nested_optional_string_at("dungeon", "branches", lua_dungeon, lua_branch, "direction")?
            .unwrap_or_else(|| "down".to_owned());

        Ok(Self {
            parent_dungeon,
            name,
            chain_level,
            base: base as i32,
            range: range as i32,
            kind,
            up: match direction.as_str() {
                "up" => true,
                "down" => false,
                value => {
                    return Err(DungeonError::InvalidValue {
                        field: "direction",
                        value: value.to_owned(),
                    });
                }
            },
        })
    }
}

/// Dungeon fields transferred directly from Lua.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DungeonDefinition {
    pub name: String,
    pub bone_id: Option<char>,
    pub proto_file: Option<String>,
    pub fill_level: Option<String>,
    pub theme_rooms: Option<String>,
    pub base: i32,
    pub range: i32,
    pub entry: i32,
    pub chance: i32,
    pub flags: LevelFlags,
}

impl DungeonDefinition {
    /// An error if a name is too long for the fields C keeps it in.
    /// C: dungeon.c:init_dungeon_dungeons()
    fn check_name_lengths(&self, index: i16) -> Result<(), DungeonError> {
        let length = |name: &Option<String>| name.as_ref().map_or(0, String::len);
        let too_long = [
            ("fill_lvl", length(&self.fill_level), 15),
            ("dname", self.name.len(), 24),
            ("proto", length(&self.proto_file), 15),
            ("themerms", length(&self.theme_rooms), 15),
        ]
        .into_iter()
        .find(|&(_, length, size)| length >= size);
        match too_long {
            Some((field, _, _)) => Err(DungeonError::InvalidTopology(format!(
                "{field} too long for dungeon {index}"
            ))),
            None => Ok(()),
        }
    }

    /// C: dungeon.c:init_dungeon_dungeons()
    fn from_lua(engine: &mut LuaEngine, index: i64) -> Result<Self, DungeonError> {
        let name = engine.table_string_field("dungeon", index, "name")?;
        let bone_tag = engine.optional_string_at("dungeon", index, "bonetag")?;
        let proto_file = nonempty(engine.optional_string_at("dungeon", index, "protofile")?);
        let fill_level = nonempty(engine.optional_string_at("dungeon", index, "lvlfill")?);
        let theme_rooms = nonempty(engine.optional_string_at("dungeon", index, "themerooms")?);
        let base = engine.table_integer_field("dungeon", index, "base")?;
        let range = engine
            .optional_integer_at("dungeon", index, "range")?
            .unwrap_or(0);
        let entry = engine
            .optional_integer_at("dungeon", index, "entry")?
            .unwrap_or(0);
        let chance = engine
            .optional_integer_at("dungeon", index, "chance")?
            .unwrap_or(100);
        let alignment = engine.optional_string_at("dungeon", index, "alignment")?;
        let flags = engine.string_list_at("dungeon", index, "flags")?;

        Ok(Self {
            name,
            bone_id: bone_tag.as_deref().and_then(|value| value.chars().next()),
            proto_file,
            fill_level,
            theme_rooms,
            base: base as i32,
            range: range as i32,
            entry: entry as i32,
            chance: chance as i32,
            flags: LevelFlags::from_lua(flags, alignment)?,
        })
    }
}

/// Initialized dungeon state corresponding to C `struct dungeon`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Dungeon {
    pub index: i16,
    pub definition: DungeonDefinition,
    pub entry_level: i16,
    /// C: num_dunlevs
    pub level_count: i16,
    pub deepest_reached: i16,
    pub ledger_start: i32,
    pub depth_start: Option<i32>,
}

impl Dungeon {
    /// C: dungeon.c:init_dungeon_dungeons()
    /// C: dungeon.c:init_dungeon_set_entry()
    fn initialize(
        index: i16,
        definition: DungeonDefinition,
        ledger_start: i32,
        rng: &mut GameRng,
    ) -> (Self, i16) {
        let count = if definition.range != 0 {
            rng.range(definition.range, definition.base)
        } else {
            definition.base
        } as i16;

        let entry_level = if definition.entry < 0 {
            let entry = count + definition.entry as i16 + 1;
            if entry <= 0 { 1 } else { entry }
        } else if definition.entry > 0 {
            (definition.entry as i16).min(count)
        } else {
            1
        };
        let depth_start = if index == 0 || definition.flags.unconnected {
            Some(1)
        } else {
            None
        };

        (
            Self {
                index,
                entry_level,
                level_count: count.min(MAX_LEVEL),
                deepest_reached: if index == 0 { 1 } else { 0 },
                ledger_start,
                depth_start,
                definition,
            },
            count,
        )
    }
}

/// Lua definitions and initialized dungeons in C initialization order.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DungeonTopology {
    pub dungeons: Vec<Dungeon>,
    pub(crate) levels: Vec<LevelDefinition>,
    pub(crate) branches: Vec<BranchDefinition>,
    pub(crate) placed_levels: Vec<Option<PlacedLevel>>,
    pub special_levels: Vec<PlacedLevel>,
    pub connections: Vec<Branch>,
    pub castle_tune: String,
    pub named_levels: BTreeMap<String, LevelAddress>,
    pub special_dungeons: SpecialDungeons,
}

/// What the game keeps of the dungeon's levels beside their topology: what the
/// hero knows of each level, which levels have been visited or have a file,
/// the special-level lookup `align_shift()` keeps, and which of the Oracle's
/// answers are left.
pub(crate) struct DungeonState {
    /// What the hero knows of the levels they have been on, by dungeon and
    /// level.
    /// C: svm.mapseenchn
    pub(crate) seen_levels: BTreeMap<LevelAddress, overview::SeenLevel>,
    /// The turn and the hero's level when `align_shift()` last looked up
    /// whether that level is special, and the special level it found.
    /// C: oldmoves, old_uz, lev
    pub(crate) align_shift_cache: Option<(i64, LevelAddress, Option<LevelAddress>)>,
    /// Whether the hero has been on each level, and whether it has a file
    /// (`playground::VISITED`, `playground::HAS_FILE`), by ledger number.
    /// C: svl.level_info[]
    pub(crate) level_info: Vec<u8>,
    /// Where the oracles that the hero has not heard are in their file, once
    /// that has been read; the special one comes first.
    /// C: svo.oracle_loc, svo.oracle_cnt, go.oracle_flg
    pub(crate) oracle_offsets: Option<Vec<usize>>,
}

impl Default for DungeonState {
    fn default() -> Self {
        Self {
            seen_levels: Default::default(),
            align_shift_cache: None,
            level_info: vec![0; crate::program::playground::MAX_LEVELS],
            oracle_offsets: None,
        }
    }
}

impl DungeonTopology {
    /// C: dungeon.c:init_dungeons()
    pub(crate) fn from_lua(
        engine: &mut LuaEngine,
        wizard: bool,
        role_file_code: &str,
    ) -> Result<Self, DungeonError> {
        let count = engine.global_table_length("dungeon")?;
        if count >= MAX_DUNGEONS {
            return Err(DungeonError::TooManyDungeons(count));
        }

        let mut topology = Self::default();
        let mut ledger_start = 0;
        for lua_dungeon in 1..=count as i64 {
            let definition = DungeonDefinition::from_lua(engine, lua_dungeon)?;
            if !wizard && definition.chance != 0 && definition.chance <= engine.rng_mut().below(100)
            {
                continue;
            }

            let dungeon_index = topology.dungeons.len() as i16;
            let level_start = topology.levels.len();
            let level_count = engine.table_length_at("dungeon", lua_dungeon, "levels")?;
            if level_start + level_count > LEVEL_LIMIT {
                return Err(DungeonError::InvalidTopology(
                    "init_dungeon: too many special levels".to_owned(),
                ));
            }
            for lua_level in 1..=level_count as i64 {
                topology.levels.push(LevelDefinition::from_lua(
                    engine,
                    dungeon_index,
                    lua_dungeon,
                    lua_level,
                )?);
                topology.placed_levels.push(None);
            }
            let branch_count = engine.table_length_at("dungeon", lua_dungeon, "branches")?;
            if topology.branches.len() + branch_count > BRANCH_LIMIT {
                return Err(DungeonError::InvalidTopology(
                    "init_dungeon: too many branches".to_owned(),
                ));
            }
            for lua_branch in 1..=branch_count as i64 {
                topology.branches.push(BranchDefinition::from_lua(
                    engine,
                    dungeon_index,
                    lua_dungeon,
                    lua_branch,
                )?);
            }
            definition.check_name_lengths(dungeon_index)?;

            let (dungeon, ledger_count) =
                Dungeon::initialize(dungeon_index, definition, ledger_start, engine.rng_mut());
            ledger_start += i32::from(ledger_count);
            topology.dungeons.push(dungeon);
            topology.resolve_current_branch(engine.rng_mut())?;
            topology.place_special_levels(level_start, wizard, engine.rng_mut())?;
        }
        topology.finish_initialization(role_file_code, engine.rng_mut())?;
        Ok(topology)
    }
}

fn nonempty(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.is_empty())
}

// These tests call into Lua (C), which Miri cannot run.
#[cfg(all(test, not(miri)))]
mod tests {
    use super::*;
    use crate::game::Game;
    use std::path::Path;

    fn initialized() -> DungeonTopology {
        let mut game = Game::new(1, 1);
        game.init_dungeons(Path::new(crate::REFERENCE_DAT_DIR), false, "Arc")
            .expect("initialize dungeon topology");
        game.topology
    }

    #[test]
    fn level_addresses_order_as_dungeon_then_level() {
        // `seen_levels` was keyed by `(dungeon, level)`; its saved order must
        // not change now that it is keyed by `LevelAddress`.
        let pairs: [(i16, i16); 9] = [
            (3, 1),
            (0, 12),
            (1, -2),
            (0, 1),
            (7, 0),
            (1, 4),
            (-1, 5),
            (0, -1),
            (3, 1),
        ];
        let mut by_tuple = pairs;
        by_tuple.sort();
        let mut by_address = pairs.map(|(dungeon, level)| LevelAddress { dungeon, level });
        by_address.sort();
        let by_address = by_address.map(|address| (address.dungeon, address.level));
        assert_eq!(by_address, by_tuple);
        for a in pairs {
            for b in pairs {
                let address = |(dungeon, level)| LevelAddress { dungeon, level };
                assert_eq!(address(a).cmp(&address(b)), a.cmp(&b), "{a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn dungeon_counts_and_ledgers_match_c_rng() {
        let topology = initialized();
        let expected = [
            ("The Dungeons of Doom", 29, 0, 1),
            ("Gehennom", 24, 29, 1),
            ("The Gnomish Mines", 8, 53, 1),
            ("The Quest", 6, 61, 1),
            ("Sokoban", 4, 67, 4),
            ("Fort Ludios", 1, 71, 1),
            ("Vlad's Tower", 3, 72, 3),
            ("The Elemental Planes", 6, 75, 5),
            ("The Tutorial", 2, 81, 1),
        ];
        assert_eq!(topology.dungeons.len(), expected.len());
        for (dungeon, (name, count, ledger, entry)) in topology.dungeons.iter().zip(expected) {
            assert_eq!(dungeon.definition.name, name);
            assert_eq!(dungeon.level_count, count);
            assert_eq!(dungeon.ledger_start, ledger);
            assert_eq!(dungeon.entry_level, entry);
        }
        assert_eq!(topology.dungeons[0].depth_start, Some(1));
        assert_eq!(topology.dungeons[0].deepest_reached, 1);
        assert_eq!(topology.dungeons[8].depth_start, Some(1));
        assert!(topology.dungeons[8].definition.flags.unconnected);
        assert!(
            topology.dungeons[1..8]
                .iter()
                .all(|dungeon| dungeon.depth_start.is_some())
        );
    }

    #[test]
    fn level_and_branch_definitions_match_baseline_data() {
        let topology = initialized();
        assert_eq!(topology.levels.len(), 37);
        assert_eq!(topology.branches.len(), 7);

        let rogue = &topology.levels[0];
        assert_eq!(rogue.name, "rogue");
        assert_eq!(rogue.bone_id, Some('R'));
        assert_eq!(rogue.base, 15);
        assert_eq!(rogue.range, 4);
        assert_eq!(rogue.random_variants, 0);
        assert_eq!(rogue.chance, 100);
        assert!(rogue.flags.rogue_like);

        let bigroom = &topology.levels[2];
        assert_eq!(bigroom.name, "bigrm");
        assert_eq!(bigroom.random_variants, 13);
        assert_eq!(bigroom.chance, 40);
        assert_eq!(bigroom.base, 10);
        assert_eq!(bigroom.range, 3);

        let minend = &topology.levels[17];
        assert_eq!(minend.name, "minend");
        assert_eq!(minend.bone_id, None);
        assert_eq!(minend.base, -1);
        assert_eq!(minend.random_variants, 3);
        assert_eq!(minend.dungeon, 2);

        let sokoban = &topology.branches[1];
        assert_eq!(sokoban.name, "Sokoban");
        assert_eq!(sokoban.chain_level.as_deref(), Some("oracle"));
        assert_eq!(sokoban.base, 1);
        assert_eq!(sokoban.kind, BranchKind::Stair);
        assert!(sokoban.up);
        assert_eq!(sokoban.parent_dungeon, 0);

        let quest = &topology.branches[2];
        assert_eq!(quest.name, "The Quest");
        assert_eq!(quest.kind, BranchKind::Portal);
        assert!(!quest.up);

        assert!(topology.dungeons[1].definition.flags.hellish);
        assert!(topology.dungeons[1].definition.flags.maze_like);
        assert_eq!(
            topology.dungeons[6].definition.flags.alignment,
            Some(Alignment::Chaotic)
        );
    }
}

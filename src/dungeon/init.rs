// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from dungeon.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Special-level placement, branch construction, and dungeon fixups.
//! C: dungeon.c

use crate::dungeon::{
    Alignment, BranchDefinition, BranchKind, Dungeon, DungeonDefinition, DungeonError,
    DungeonTopology, LevelAddress, LevelDefinition, LevelFlags,
};
use crate::end_of_game::game_panic;
use crate::game::Hero;
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;

const MAX_LEVEL: i32 = 32;
const MAX_DUNGEONS: i64 = 16;
pub const LEVEL_NAMES: [&str; 26] = [
    "air", "asmodeus", "astral", "baalz", "bigrm", "castle", "earth", "fakewiz1", "fire",
    "juiblex", "knox", "medusa", "oracle", "orcus", "rogue", "sanctum", "valley", "water",
    "wizard1", "wizard2", "wizard3", "minend", "soko1", "x-strt", "x-loca", "x-goal",
];

/// A special level with its assigned address and inherited flags.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlacedLevel {
    pub definition: LevelDefinition,
    pub address: LevelAddress,
    pub flags: LevelFlags,
}

/// Final C `BR_*` branch type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BranchType {
    Stair,
    NoEnd1,
    NoEnd2,
    Portal,
}

/// A constructed branch.
/// C: branch
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Branch {
    pub id: u32,
    pub kind: BranchType,
    pub end1: LevelAddress,
    pub end2: LevelAddress,
    pub end1_up: bool,
}

/// Frequently used dungeon indices fixed up after initialization.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SpecialDungeons {
    pub quest: i16,
    pub sokoban: i16,
    pub mines: i16,
    pub tower: i16,
    pub tutorial: i16,
}

impl DungeonTopology {
    /// C: dungeon.c:add_branch()
    /// C: dungeon.c:init_dungeon_set_depth()
    /// C: dungeon.c:correct_branch_type()
    pub(super) fn resolve_current_branch(&mut self, rng: &mut GameRng) -> Result<(), DungeonError> {
        let index = self.dungeons.len() - 1;
        if index == 0 || self.dungeons[index].definition.flags.unconnected {
            return Ok(());
        }

        let name = self.dungeons[index].definition.name.clone();
        let definition = self.branch_definition(&name)?;
        let parent = self.parent_dungeon(&name)?;
        let parent_level = self.parent_level(&name, rng)?;
        let end1 = LevelAddress {
            dungeon: parent,
            level: parent_level,
        };
        let end2 = LevelAddress {
            dungeon: index as i16,
            level: self.dungeons[index].entry_level,
        };
        let kind = match definition.kind {
            BranchKind::Stair => BranchType::Stair,
            BranchKind::NoUp => {
                if definition.up {
                    BranchType::NoEnd1
                } else {
                    BranchType::NoEnd2
                }
            }
            BranchKind::NoDown => {
                if definition.up {
                    BranchType::NoEnd2
                } else {
                    BranchType::NoEnd1
                }
            }
            BranchKind::Portal => BranchType::Portal,
        };
        let branch = Branch {
            id: self.connections.len() as u32,
            kind,
            end1,
            end2,
            end1_up: definition.up,
        };
        self.insert_connection(branch.clone());

        let (from_depth, from_up) = if end1.dungeon == end2.dungeon {
            (self.checked_depth(end2)?, !branch.end1_up)
        } else {
            (self.checked_depth(end1)?, branch.end1_up)
        };
        let adjustment = if kind == BranchType::Portal {
            0
        } else if from_up {
            -1
        } else {
            1
        };
        self.dungeons[index].depth_start = Some(from_depth + adjustment - (end2.level as i32 - 1));
        Ok(())
    }

    /// C: dungeon.c:init_level()
    /// C: dungeon.c:add_level()
    pub(super) fn place_special_levels(
        &mut self,
        start: usize,
        wizard: bool,
        rng: &mut GameRng,
    ) -> Result<(), DungeonError> {
        for index in start..self.levels.len() {
            let definition = &self.levels[index];
            if !wizard && definition.chance <= rng.below(100) {
                continue;
            }
            let mut flags = definition.flags;
            if flags.alignment.is_none() {
                flags.alignment = dungeon_alignment_fallback(
                    &self.dungeons[definition.dungeon as usize].definition,
                );
            }
            self.placed_levels[index] = Some(PlacedLevel {
                definition: definition.clone(),
                address: LevelAddress {
                    dungeon: definition.dungeon,
                    level: 0,
                },
                flags,
            });
        }

        if !self.place_level(start, start, rng)? {
            return Err(DungeonError::InvalidTopology(
                "could not place special levels".to_owned(),
            ));
        }

        for index in start..self.placed_levels.len() {
            if let Some(level) = self.placed_levels[index].clone() {
                self.insert_special(level);
            }
        }
        Ok(())
    }

    /// C: dungeon.c:init_castle_tune()
    /// C: dungeon.c:fixup_level_locations()
    pub(super) fn finish_initialization(
        &mut self,
        role_file_code: &str,
        rng: &mut GameRng,
    ) -> Result<(), DungeonError> {
        for _ in 0..5 {
            self.castle_tune.push((b'A' + rng.below(7) as u8) as char);
        }

        for level in self.placed_levels.iter_mut().flatten() {
            if let Some(suffix) = level.definition.name.strip_prefix("x-") {
                level.definition.name = format!("{role_file_code}-{suffix}");
            }
        }
        self.special_levels = self.placed_levels.iter().flatten().cloned().collect();
        self.special_levels
            .sort_by_key(|level| (level.address.dungeon, level.address.level));

        self.named_levels.clear();
        for name in LEVEL_NAMES {
            let transformed = if let Some(suffix) = name.strip_prefix("x-") {
                format!("{role_file_code}-{suffix}")
            } else {
                name.to_owned()
            };
            if let Some(level) = self
                .special_levels
                .iter()
                .find(|level| level.definition.name == transformed)
            {
                self.named_levels.insert(name.to_owned(), level.address);
            }
        }

        self.special_dungeons = SpecialDungeons {
            quest: self.dungeon_index("The Quest")?,
            sokoban: self.dungeon_index("Sokoban")?,
            mines: self.dungeon_index("The Gnomish Mines")?,
            tower: self.dungeon_index("Vlad's Tower")?,
            tutorial: self.dungeon_index("The Tutorial")?,
        };

        let fort_ludios = self.required_named_level("knox")?;
        if let Some(index) = self
            .connections
            .iter()
            .position(|branch| branch.end2 == fort_ludios)
        {
            self.connections[index].end1.dungeon = self.dungeons.len() as i16;
            let branch = self.connections.remove(index);
            self.insert_connection(branch);
        }

        let dummy = self.required_named_level("dummy")?;
        let dungeon = &mut self.dungeons[dummy.dungeon as usize];
        let depth_start = dungeon.depth_start.ok_or_else(|| {
            DungeonError::InvalidTopology("missing Elemental Planes depth".to_owned())
        })?;
        if i32::from(dungeon.level_count) > 1 - depth_start {
            dungeon.depth_start = Some(depth_start - 1);
        }
        Ok(())
    }

    /// C: dungeon.c:place_level()
    fn place_level(
        &mut self,
        start: usize,
        index: usize,
        rng: &mut GameRng,
    ) -> Result<bool, DungeonError> {
        if index == self.placed_levels.len() {
            return Ok(true);
        }
        if self.placed_levels[index].is_none() {
            return self.place_level(start, index + 1, rng);
        }

        let (mut map, mut possible) = self.possible_places(start, index)?;
        while possible > 0 {
            let selected = pick_level(&map, rng.below(possible))?;
            self.placed_levels[index]
                .as_mut()
                .expect("placed_levels[index] was checked to be a level above")
                .address
                .level = selected;
            if self.place_level(start, index + 1, rng)? {
                return Ok(true);
            }
            map[selected as usize] = false;
            possible -= 1;
        }
        Ok(false)
    }

    /// C: dungeon.c:possible_places()
    fn possible_places(
        &self,
        start: usize,
        index: usize,
    ) -> Result<([bool; (MAX_LEVEL + 1) as usize], i32), DungeonError> {
        let mut map = [false; (MAX_LEVEL + 1) as usize];
        let definition = &self.levels[index];
        let chain = self.chain_level_index(definition)?;
        let (base, mut count) =
            self.level_range(definition.dungeon, definition.base, definition.range, chain)?;
        for level in base..base + count {
            map[level as usize] = true;
        }
        for level in self.placed_levels.iter().take(index).skip(start).flatten() {
            let position = level.address.level as usize;
            if map[position] {
                map[position] = false;
                count -= 1;
            }
        }
        Ok((map, count))
    }

    /// C: dungeon.c:level_range()
    fn level_range(
        &self,
        dungeon: i16,
        mut base: i32,
        random: i32,
        chain: Option<usize>,
    ) -> Result<(i32, i32), DungeonError> {
        let maximum = i32::from(self.dungeons[dungeon as usize].level_count);
        if let Some(chain) = chain {
            let level = self.placed_levels[chain]
                .as_ref()
                .ok_or_else(|| DungeonError::InvalidTopology("empty chain level".to_owned()))?;
            base += i32::from(level.address.level);
        } else if base < 0 {
            base = maximum + base + 1;
        }
        if base < 1 || base > maximum {
            return Err(DungeonError::InvalidTopology(format!(
                "level base {base} outside 1..={maximum}"
            )));
        }
        let count = if random == -1 {
            maximum - base + 1
        } else if random != 0 {
            if base + random - 1 > maximum {
                maximum - base + 1
            } else {
                random
            }
        } else {
            1
        };
        Ok((base, count))
    }

    fn chain_level_index(
        &self,
        definition: &LevelDefinition,
    ) -> Result<Option<usize>, DungeonError> {
        definition
            .chain_level
            .as_deref()
            .map(|name| {
                self.levels
                    .iter()
                    .position(|level| level.name == name)
                    .ok_or_else(|| {
                        DungeonError::InvalidTopology(format!("unknown chain level {name}"))
                    })
            })
            .transpose()
    }

    /// C: dungeon.c:find_branch()
    fn branch_definition(&self, name: &str) -> Result<BranchDefinition, DungeonError> {
        self.branches
            .iter()
            .find(|branch| branch.name == name)
            .cloned()
            .ok_or_else(|| DungeonError::InvalidTopology(format!("unknown branch {name}")))
    }

    /// C: dungeon.c:parent_dnum()
    fn parent_dungeon(&self, name: &str) -> Result<i16, DungeonError> {
        let mut remaining = self
            .branches
            .iter()
            .position(|branch| branch.name == name)
            .ok_or_else(|| DungeonError::InvalidTopology(format!("unknown branch {name}")))?;
        for dungeon in 0..self.dungeons.len() {
            let count = self
                .branches
                .iter()
                .filter(|branch| branch.parent_dungeon == dungeon as i16)
                .count();
            if remaining < count {
                return Ok(dungeon as i16);
            }
            remaining -= count;
        }
        Err(DungeonError::InvalidTopology(format!(
            "could not resolve parent for {name}"
        )))
    }

    /// C: dungeon.c:parent_dlevel()
    fn parent_level(&self, name: &str, rng: &mut GameRng) -> Result<i16, DungeonError> {
        let parent = self.parent_dungeon(name)?;
        let definition = self.branch_definition(name)?;
        let chain = definition
            .chain_level
            .as_deref()
            .map(|level_name| {
                self.levels
                    .iter()
                    .position(|level| level.name == level_name)
                    .ok_or_else(|| {
                        DungeonError::InvalidTopology(format!("unknown chain level {level_name}"))
                    })
            })
            .transpose()?;
        let (base, count) = self.level_range(parent, definition.base, definition.range, chain)?;
        let initial = rng.below(count);
        let mut candidate = initial;
        loop {
            candidate += 1;
            if candidate >= count {
                candidate = 0;
            }
            let level = base + candidate;
            let collision = self.connections.iter().any(|branch| {
                (branch.end1.dungeon == parent && branch.end1.level == level as i16)
                    || (branch.end2.dungeon == parent && branch.end2.level == level as i16)
            });
            if !collision || candidate == initial {
                return Ok(level as i16);
            }
        }
    }

    /// `depth()` during initialization, when a dungeon's depth may not be
    /// resolved yet.
    /// C: dungeon.c:depth()
    fn checked_depth(&self, address: LevelAddress) -> Result<i32, DungeonError> {
        let dungeon = &self.dungeons[address.dungeon as usize];
        dungeon
            .depth_start
            .map(|start| start + i32::from(address.level) - 1)
            .ok_or_else(|| {
                DungeonError::InvalidTopology(format!(
                    "unresolved depth for {}.{}",
                    address.dungeon, address.level
                ))
            })
    }

    /// C: dungeon.c:insert_branch()
    pub(crate) fn insert_connection(&mut self, branch: Branch) {
        let key = branch_key(&branch);
        let index = self
            .connections
            .iter()
            .position(|current| key <= branch_key(current))
            .unwrap_or(self.connections.len());
        self.connections.insert(index, branch);
    }

    /// C: dungeon.c:add_level()
    fn insert_special(&mut self, level: PlacedLevel) {
        let key = (level.address.dungeon, level.address.level);
        let index = self
            .special_levels
            .iter()
            .position(|current| key <= (current.address.dungeon, current.address.level))
            .unwrap_or(self.special_levels.len());
        self.special_levels.insert(index, level);
    }

    /// C: dungeon.c:dname_to_dnum()
    fn dungeon_index(&self, name: &str) -> Result<i16, DungeonError> {
        self.dungeons
            .iter()
            .position(|dungeon| dungeon.definition.name == name)
            .map(|index| index as i16)
            .ok_or_else(|| DungeonError::InvalidTopology(format!("unknown dungeon {name}")))
    }

    fn required_named_level(&self, name: &str) -> Result<LevelAddress, DungeonError> {
        self.named_levels
            .get(name)
            .copied()
            .or_else(|| {
                self.special_levels
                    .iter()
                    .find(|level| level.definition.name == name)
                    .map(|level| level.address)
            })
            .ok_or_else(|| DungeonError::InvalidTopology(format!("missing named level {name}")))
    }
}

fn dungeon_alignment_fallback(definition: &DungeonDefinition) -> Option<Alignment> {
    // C checks the dungeon's bitfield, not its separate alignment field.
    // In particular, UNCONNECTED (0x10) maps to AM_CHAOTIC here.
    let flags = &definition.flags;
    let bits = u8::from(flags.town)
        | (u8::from(flags.hellish) << 1)
        | (u8::from(flags.maze_like) << 2)
        | (u8::from(flags.rogue_like) << 3)
        | (u8::from(flags.unconnected) << 4);
    match (bits & 0x70) >> 4 {
        0 => None,
        1 => Some(Alignment::Chaotic),
        2 => Some(Alignment::Neutral),
        4 => Some(Alignment::Lawful),
        _ => unreachable!("bits has five flags: only unconnected reaches bits 4 to 6"),
    }
}

/// C: dungeon.c:pick_level()
fn pick_level(map: &[bool; (MAX_LEVEL + 1) as usize], number: i32) -> Result<i16, DungeonError> {
    let mut remaining = number;
    for (index, present) in map.iter().enumerate().skip(1) {
        if *present {
            if remaining == 0 {
                return Ok(index as i16);
            }
            remaining -= 1;
        }
    }
    Err(DungeonError::InvalidTopology(
        "ran out of levels to place".to_owned(),
    ))
}

fn branch_key(branch: &Branch) -> i64 {
    ((i64::from(branch.end1.dungeon) * (MAX_LEVEL as i64 + 1) + i64::from(branch.end1.level))
        * (MAX_DUNGEONS + 1)
        * (MAX_LEVEL as i64 + 1))
        + i64::from(branch.end2.dungeon) * (MAX_LEVEL as i64 + 1)
        + i64::from(branch.end2.level)
}

/// An alignment as the dungeon and level flags store it.
/// C: AM_*
fn alignment_mask(alignment: Option<Alignment>) -> i32 {
    match alignment {
        None | Some(Alignment::Unaligned) => 0,
        Some(Alignment::Chaotic) => 1,
        Some(Alignment::Neutral) => 2,
        Some(Alignment::Lawful) => 4,
    }
}

/// Where a level is in the dungeon: the `dungeon.c` queries on a
/// `d_level`.
impl DungeonTopology {
    pub(crate) fn dungeon(&self, level: LevelAddress) -> &Dungeon {
        &self.dungeons[level.dungeon as usize]
    }

    /// The level's depth below the surface.
    /// C: dungeon.c:depth()
    pub(crate) fn depth(&self, level: LevelAddress) -> i32 {
        let dungeon = self.dungeon(level);
        // C returns schar.
        i32::from((dungeon.depth_start.unwrap_or(0) + i32::from(level.level) - 1) as i8)
    }

    /// `level`, or the level that C takes it for if it lies beyond Fort Ludios
    /// before a vault leads there: C's empty dungeon after the last one starts
    /// at ledger number 0. Only wizard mode gets a hero there so soon.
    /// C: dungeon.c:ledger_to_dnum()
    /// C: dungeon.c:ledger_to_dlev()
    pub(crate) fn existing_level(&self, level: LevelAddress) -> LevelAddress {
        if (level.dungeon as usize) < self.dungeons.len() {
            return level;
        }
        let ledger = i32::from(level.level);
        let (number, dungeon) = self
            .dungeons
            .iter()
            .enumerate()
            .find(|(_, d)| {
                d.ledger_start < ledger && ledger <= d.ledger_start + i32::from(d.level_count)
            })
            .unwrap_or_else(|| {
                game_panic(format_args!(
                    "level number out of range [ledger_to_dnum({ledger})]"
                ))
            });
        LevelAddress {
            dungeon: number as _,
            level: (ledger - dungeon.ledger_start) as _,
        }
    }

    /// The level at depth `level_number`, for a hero on `hero_level`: in this dungeon or
    /// the ones above it.
    /// C: dungeon.c:get_level()
    pub(crate) fn get_level(&self, hero_level: LevelAddress, level_number: i32) -> LevelAddress {
        let start = |d: i16| self.dungeons[d as usize].depth_start.unwrap_or(0);
        let mut dungeon_number = hero_level.dungeon;
        let level_count = i32::from(self.dungeon(hero_level).level_count);
        let level = if level_number <= 0 {
            i32::from(hero_level.level)
        } else if level_number > start(dungeon_number) + level_count - 1 {
            level_count
        } else {
            while level_number < start(dungeon_number) {
                dungeon_number = self
                    .connections
                    .iter()
                    .find(|branch| branch.end2.dungeon == dungeon_number)
                    .unwrap_or_else(|| game_panic("get_level: can't find parent dungeon"))
                    .end1
                    .dungeon;
            }
            level_number - start(dungeon_number) + 1
        };
        LevelAddress {
            dungeon: dungeon_number,
            level: level as _,
        }
    }

    /// C: dungeon.c:ledger_no()
    pub(crate) fn ledger_no(&self, level: LevelAddress) -> i32 {
        i32::from((i32::from(level.level) + self.dungeon(level).ledger_start) as i16)
    }

    /// The index in `connections` of the branch into dungeon `name`.
    /// C: dungeon.c:dungeon_branch()
    /// C: dungeon.c:dname_to_dnum()
    pub(crate) fn dungeon_branch(&self, name: &str) -> usize {
        let dungeon_number = self
            .dungeons
            .iter()
            .position(|dungeon| dungeon.definition.name == name)
            .unwrap_or_else(|| {
                game_panic(format_args!(
                    "Couldn't resolve dungeon number for name \"{name}\"."
                ))
            });
        self.connections
            .iter()
            .position(|branch| branch.end2.dungeon == dungeon_number as i16)
            .unwrap_or_else(|| {
                game_panic(format_args!("dgn_entrance: can't find entrance to {name}"))
            })
    }

    /// The index in `connections` of the branch with an end on `level`.
    /// C: dungeon.c:Is_branchlev()
    pub(crate) fn is_branch_level(&self, level: LevelAddress) -> Option<usize> {
        self.connections
            .iter()
            .position(|branch| branch.end1 == level || branch.end2 == level)
    }

    /// C: dungeon.c:maxledgerno()
    pub(crate) fn max_ledger_number(&self) -> i32 {
        let last = self
            .dungeons
            .last()
            .expect("init_dungeons() and the save codec leave at least one dungeon");
        i32::from((last.ledger_start + i32::from(last.level_count)) as i16)
    }

    /// Whether the level's dungeon is entered from below.
    /// C: dungeon.c:builds_up()
    pub(crate) fn builds_up(&self, level: LevelAddress) -> bool {
        let dungeon = self.dungeon(level);
        if dungeon.level_count > 1 {
            return dungeon.entry_level == dungeon.level_count;
        }
        // C reports a missing branch with impossible() and says no.
        self.connections
            .iter()
            .find(|branch| branch.end2 == level)
            .is_some_and(|branch| branch.end1_up)
    }

    /// The depth of the deepest level reached, leaving out the Quest with
    /// `no_quest`.
    /// C: dungeon.c:deepest_lev_reached()
    pub(crate) fn deepest_level_reached(&self, no_quest: bool) -> i32 {
        let mut deepest = 0;
        for (i, dungeon) in self.dungeons.iter().enumerate() {
            if no_quest && i as i16 == self.special_dungeons.quest {
                continue;
            }
            if dungeon.deepest_reached == 0 {
                continue;
            }
            let depth = self.depth(LevelAddress {
                dungeon: i as i16,
                level: dungeon.deepest_reached,
            });
            deepest = deepest.max(depth);
        }
        // C returns xint16.
        i32::from(deepest as i16)
    }

    /// The special level at `level_address`, if any.
    /// C: dungeon.c:Is_special()
    pub fn is_special(&self, level_address: LevelAddress) -> Option<&PlacedLevel> {
        self.special_levels
            .iter()
            .find(|level| level.address == level_address)
    }

    /// Whether `level` is the named special level, for example `castle` for
    /// `stronghold_level`.
    /// C macro: dungeon.h:Lcheck()
    pub fn is_named(&self, level: LevelAddress, name: &str) -> bool {
        self.named_levels
            .get(name)
            .is_some_and(|named| named.level != 0 && *named == level)
    }

    /// Where the special level `name` is.
    pub(crate) fn named_level(&self, name: &str) -> Option<LevelAddress> {
        self.named_levels
            .get(name)
            .copied()
            .filter(|level| level.level != 0)
    }

    /// C: dungeon.c:In_quest()
    pub(crate) fn in_quest(&self, level: LevelAddress) -> bool {
        level.dungeon == self.special_dungeons.quest
    }

    /// C: dungeon.c:In_mines()
    pub(crate) fn in_mines(&self, level: LevelAddress) -> bool {
        level.dungeon == self.special_dungeons.mines
    }

    /// C: dungeon.c:In_V_tower()
    pub(crate) fn in_v_tower(&self, level: LevelAddress) -> bool {
        level.dungeon == self.special_dungeons.tower
    }

    /// C macro: dungeon.h:In_sokoban()
    pub(crate) fn in_sokoban(&self, level: LevelAddress) -> bool {
        level.dungeon == self.special_dungeons.sokoban
    }

    /// C: dungeon.c:In_hell()
    pub(crate) fn in_hell(&self, level: LevelAddress) -> bool {
        self.dungeon(level).definition.flags.hellish
    }

    /// Whether `level` is the named special level, for example `castle` for
    /// `stronghold_level`.
    /// C: dungeon.c:Is_botlevel()
    /// C macro: dungeon.h:Lcheck()
    pub(crate) fn is_bottom_level(&self, level: LevelAddress) -> bool {
        level.level == self.dungeon(level).level_count
    }

    /// Whether the hero can perform the invocation on `level`.
    /// C: dungeon.c:Invocation_lev()
    pub(crate) fn is_invocation_level(&self, level: LevelAddress) -> bool {
        self.in_hell(level) && level.level == self.dungeon(level).level_count - 1
    }

    /// C macro: dungeon.h:In_endgame()
    pub(crate) fn in_endgame(&self, level: LevelAddress) -> bool {
        self.named_levels
            .get("astral")
            .is_some_and(|astral| astral.dungeon == level.dungeon)
    }

    /// The level's alignment for monster generation: the special level's,
    /// or else the dungeon's.
    pub(crate) fn generation_alignment(&self, level_address: LevelAddress) -> i32 {
        match self.is_special(level_address) {
            Some(level) => alignment_mask(level.flags.alignment),
            None => self.dungeon_flags_align(level_address),
        }
    }

    /// The dungeon's alignment, as an `AM_*` mask.
    /// C: svd.dungeons[].flags.align
    pub(crate) fn dungeon_flags_align(&self, level: LevelAddress) -> i32 {
        alignment_mask(self.dungeon(level).definition.flags.alignment)
    }
}

impl crate::game::Game {
    /// Whether `at` is inside the Wizard's Tower.
    /// C: dungeon.c:In_W_tower()
    pub(crate) fn in_wizards_tower(&self, at: Coord) -> bool {
        let Coord { x, y } = at;
        let d = &self.level_extras.down_destination;
        self.hero.is_wizards_tower_level(&self.topology)
            && d.excluded_low_x != 0
            && (d.excluded_low_x..=d.excluded_high_x).contains(&x)
            && (d.excluded_low_y..=d.excluded_high_y).contains(&y)
    }
}

impl Hero {
    /// C: dungeon.c:induced_align()
    pub(crate) fn induced_align(
        &self,
        topology: &DungeonTopology,
        rng: &mut GameRng,
        percent: i32,
    ) -> i32 {
        if let Some(level) = topology.is_special(self.level)
            && level.flags.alignment.is_some()
            && rng.below(100) < percent
        {
            return alignment_mask(level.flags.alignment);
        }
        let dungeon_align = topology.dungeon_flags_align(self.level);
        if dungeon_align != 0 && rng.below(100) < percent {
            return dungeon_align;
        }
        alignment_mask(match rng.below(3) - 1 {
            -1 => Some(Alignment::Chaotic),
            0 => Some(Alignment::Neutral),
            _ => Some(Alignment::Lawful),
        })
    }

    /// How hard the hero's current level is, for monster and object
    /// generation.
    /// C: dungeon.c:level_difficulty()
    pub(crate) fn level_difficulty(&self, topology: &DungeonTopology) -> i32 {
        let hero_level = self.level;
        let result = if topology.in_endgame(hero_level) {
            let sanctum = topology
                .named_levels
                .get("sanctum")
                .copied()
                .unwrap_or_default();
            topology.depth(sanctum) + self.experience_level / 2
        } else if self.special_items.amulet {
            topology.deepest_level_reached(false)
        } else {
            let mut result = topology.depth(hero_level);
            if topology.builds_up(hero_level) {
                result += 2
                    * (i32::from(topology.dungeons[hero_level.dungeon as usize].entry_level)
                        - i32::from(hero_level.level)
                        + 1);
            }
            result
        };
        // Ring of aggravate monster.
        let aggravates = nethack_data::tables::ids::AGGRAVATE_MONSTER;
        let result = if self.properties[aggravates].extrinsic.is_empty() {
            result
        } else if result > 25 {
            50
        } else {
            result * 2
        };
        // C keeps it in an xint16.
        i32::from(result as i16)
    }

    /// Whether the hero's level is one that the Wizard's Tower is on.
    /// C: dungeon.c:On_W_tower_level()
    pub(crate) fn is_wizards_tower_level(&self, topology: &DungeonTopology) -> bool {
        ["wizard1", "wizard2", "wizard3"]
            .iter()
            .any(|name| topology.is_named(self.level, name))
    }
}

// These tests call into Lua (C), which Miri cannot run.
#[cfg(test)]
#[cfg(not(miri))]
mod tests {
    use crate::game::Game;
    use std::path::Path;

    #[test]
    fn full_initialization_produces_a_stable_topology() {
        let mut game = Game::new(1, 1);
        game.init_dungeons(Path::new(crate::REFERENCE_DAT_DIR), false, "Arc")
            .expect("complete dungeon initialization");
        let topology = game.topology;

        assert_eq!(topology.special_levels.len(), 36);
        assert_eq!(topology.connections.len(), 7);
        assert_eq!(topology.castle_tune.len(), 5);
        assert_eq!(topology.special_dungeons.quest, 3);
        assert_eq!(topology.special_dungeons.sokoban, 4);
        assert_eq!(topology.special_dungeons.mines, 2);
        assert_eq!(topology.special_dungeons.tower, 6);
        assert_eq!(topology.special_dungeons.tutorial, 8);
        assert_eq!(topology.named_levels["oracle"].dungeon, 0);
        assert!(
            topology
                .special_levels
                .iter()
                .any(|level| level.definition.name == "dummy" && level.address.dungeon == 7)
        );
        assert!(
            topology
                .placed_levels
                .iter()
                .flatten()
                .any(|level| level.definition.name == "Arc-strt")
        );
    }
    /// C's pick_level() in dungeon.c: the `nth` level still free, counting
    /// from 0 and skipping level 0.
    #[test]
    fn pick_level_counts_only_the_free_levels() {
        let mut map = [false; (super::MAX_LEVEL + 1) as usize];
        for level in [0, 3, 5, 9] {
            map[level] = true;
        }
        let cases = [(0, Some(3)), (1, Some(5)), (2, Some(9)), (3, None)];
        for (nth, level) in cases {
            assert_eq!(super::pick_level(&map, nth).ok(), level, "nth {nth}");
        }
    }

    /// C's branch_val() in insert_branch() in dungeon.c: a branch sorts by
    /// its first end, then by its second, each as dungeon * 33 + level.
    #[test]
    fn branches_sort_by_their_first_end_then_their_second() {
        use super::{Branch, BranchType};
        use crate::dungeon::LevelAddress;
        let branch = |d1, l1, d2, l2| Branch {
            id: 0,
            kind: BranchType::Stair,
            end1: LevelAddress {
                dungeon: d1,
                level: l1,
            },
            end2: LevelAddress {
                dungeon: d2,
                level: l2,
            },
            end1_up: false,
        };
        let cases = [
            (branch(0, 0, 0, 0), 0),
            (branch(0, 2, 2, 1), 2 * 17 * 33 + 2 * 33 + 1),
            (branch(1, 0, 0, 0), 33 * 17 * 33),
            (branch(0, 32, 16, 32), 32 * 17 * 33 + 16 * 33 + 32),
        ];
        for (branch, key) in cases {
            assert_eq!(super::branch_key(&branch), key, "{branch:?}");
        }
        // The largest second end stays below the next first end.
        assert!(super::branch_key(&branch(0, 32, 16, 32)) < super::branch_key(&branch(1, 0, 0, 0)));
    }

    /// C's init_level() in dungeon.c: a special level with no alignment of
    /// its own takes `(dungeon flags & D_ALIGN_MASK) >> 4`, but the
    /// dungeon's flags hold only TOWN to UNCONNECTED, so only UNCONNECTED
    /// (0x10) gives an alignment, AM_CHAOTIC, and the dungeon's own
    /// alignment is never used.
    #[test]
    fn a_special_level_takes_its_alignment_from_the_dungeon_flag_bits() {
        use crate::dungeon::{Alignment, DungeonDefinition, LevelFlags};
        let definition = |flags: LevelFlags| DungeonDefinition {
            name: "The Dungeons of Doom".to_owned(),
            bone_id: None,
            proto_file: None,
            fill_level: None,
            theme_rooms: None,
            base: 0,
            range: 0,
            entry: 0,
            chance: 100,
            flags,
        };
        let cases = [
            (LevelFlags::default(), None),
            (
                LevelFlags {
                    unconnected: true,
                    ..LevelFlags::default()
                },
                Some(Alignment::Chaotic),
            ),
            (
                LevelFlags {
                    town: true,
                    hellish: true,
                    maze_like: true,
                    rogue_like: true,
                    ..LevelFlags::default()
                },
                None,
            ),
            (
                LevelFlags {
                    alignment: Some(Alignment::Lawful),
                    ..LevelFlags::default()
                },
                None,
            ),
        ];
        for (flags, alignment) in cases {
            assert_eq!(
                super::dungeon_alignment_fallback(&definition(flags)),
                alignment,
                "{flags:?}"
            );
        }
    }

    /// The AM_* masks of align.h: unaligned is AM_NONE, then chaotic 1,
    /// neutral 2 and lawful 4.
    #[test]
    fn alignments_are_stored_as_c_masks() {
        use crate::dungeon::Alignment;
        let cases = [
            (None, 0),
            (Some(Alignment::Unaligned), 0),
            (Some(Alignment::Chaotic), 1),
            (Some(Alignment::Neutral), 2),
            (Some(Alignment::Lawful), 4),
        ];
        for (alignment, mask) in cases {
            assert_eq!(super::alignment_mask(alignment), mask, "{alignment:?}");
        }
    }
}

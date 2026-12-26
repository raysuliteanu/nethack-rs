// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mklev.c, mkroom.c, mkmaze.c, stairs.c,
// dbridge.c, dungeon.c, hack.c, monmove.c, cmd.c, sp_lev.c, mkmap.c and
// display.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Alex Smith, 2017.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Pasi Kallinen, 2018.
// Copyright (c) 2024 by Pasi Kallinen
// Copyright (c) 1989 by Jean-Christophe Collet
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Michael Allison, 2006.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) J. C. Collet, M. Stephenson and D. Cohrs, 1992
// Copyright (c) Dean Luick, with acknowledgements to Kevin Darcy and Dave
//     Cohrs, 1990.
// NetHack may be freely redistributed.  See license for details.

//! Active-level terrain, rooms, and stair placement.
//! C: mklev.c
//! C: mkroom.c
//! C: mkmaze.c
//! C: stairs.c
//! C: dbridge.c
//! C: dungeon.c
//! C: hack.c
//! C: monmove.c
//! C: cmd.c

use crate::dungeon::drawbridge::{DB_ICE, DB_LAVA, DB_MOAT, DB_UNDER};
use crate::dungeon::{DungeonTopology, LevelAddress};
use crate::end_of_game::game_panic;
use crate::game::{MonsterId, ObjectId};
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;

pub const COLNO: usize = 80;
pub const ROWNO: usize = 21;
/// `roomno - ROOM_OFFSET` is the room's index in C `svr.rooms`.
///
/// Room numbers stay plain integers rather than a newtype: they live in four
/// forms (a cell's `u8`, the hero's `[u8; 5]` room strings, `Vec<u8>` lists
/// and the `i8` of priest and shopkeeper records), and some 45 sites add,
/// subtract or compare `ROOM_OFFSET` unchecked, as C does. A newtype would
/// need `.0` at each of those and a conversion at every crossing between the
/// forms, and would check nothing.
/// C: ROOMOFFSET
pub(crate) const ROOM_OFFSET: u8 = 3;
/// A stairway's direction, which C stores in the location's flags
/// (`rm.ladder`, the same bits as `rm.door_flags`).
/// C: LA_UP, LA_DOWN
pub(crate) const LA_UP: u8 = 1;
pub(crate) const LA_DOWN: u8 = 2;
/// C: MAXNROFROOMS
pub(crate) const MAX_ROOMS: usize = 40;
/// `gs.subrooms` points at `svr.rooms[MAXNROFROOMS + 1]` in C, so subroom
/// `i` has C room index `SUBROOM_BASE + i`.
pub(crate) const SUBROOM_BASE: usize = MAX_ROOMS + 1;

/// Location types in `rm.h`.
///
/// Discriminants are the exact C values: upstream predicates compare them
/// with `<`/`>=`, and saves and oracle dumps store them numerically. The
/// derived ordering follows the discriminants.
/// C: enum levl_typ_types
#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Terrain {
    Stone = 0,
    VerticalWall = 1,
    HorizontalWall = 2,
    TopLeftCorner = 3,
    TopRightCorner = 4,
    BottomLeftCorner = 5,
    BottomRightCorner = 6,
    CrossWall = 7,
    TUpWall = 8,
    TDownWall = 9,
    TLeftWall = 10,
    TRightWall = 11,
    DrawbridgeWall = 12,
    Tree = 13,
    SecretDoor = 14,
    SecretCorridor = 15,
    Pool = 16,
    Moat = 17,
    Water = 18,
    DrawbridgeUp = 19,
    LavaPool = 20,
    LavaWall = 21,
    IronBars = 22,
    Door = 23,
    Corridor = 24,
    Room = 25,
    Stairs = 26,
    Ladder = 27,
    Fountain = 28,
    Throne = 29,
    Sink = 30,
    Grave = 31,
    Altar = 32,
    Ice = 33,
    DrawbridgeDown = 34,
    Air = 35,
    Cloud = 36,
}

impl Terrain {
    /// Floor, stairs, furniture and beyond.
    /// C macro: rm.h:IS_ROOM()
    pub(crate) fn is_room(self) -> bool {
        self >= Self::Room
    }

    /// Pool, moat, water or a raised drawbridge's water.
    /// C macro: rm.h:IS_POOL()
    pub(crate) fn is_pool_type(self) -> bool {
        (Self::Pool..=Self::DrawbridgeUp).contains(&self)
    }

    /// Every location type, in C value order.
    const ALL: [Self; 37] = [
        Self::Stone,
        Self::VerticalWall,
        Self::HorizontalWall,
        Self::TopLeftCorner,
        Self::TopRightCorner,
        Self::BottomLeftCorner,
        Self::BottomRightCorner,
        Self::CrossWall,
        Self::TUpWall,
        Self::TDownWall,
        Self::TLeftWall,
        Self::TRightWall,
        Self::DrawbridgeWall,
        Self::Tree,
        Self::SecretDoor,
        Self::SecretCorridor,
        Self::Pool,
        Self::Moat,
        Self::Water,
        Self::DrawbridgeUp,
        Self::LavaPool,
        Self::LavaWall,
        Self::IronBars,
        Self::Door,
        Self::Corridor,
        Self::Room,
        Self::Stairs,
        Self::Ladder,
        Self::Fountain,
        Self::Throne,
        Self::Sink,
        Self::Grave,
        Self::Altar,
        Self::Ice,
        Self::DrawbridgeDown,
        Self::Air,
        Self::Cloud,
    ];

    /// The location type with C value `value`, if there is one.
    pub fn from_c(value: u8) -> Option<Self> {
        Self::ALL.get(usize::from(value)).copied()
    }

    /// Every wall shape, corner and T-wall, but not stone.
    /// C macro: rm.h:IS_WALL
    pub fn is_wall(self) -> bool {
        self != Self::Stone && self <= Self::DrawbridgeWall
    }

    /// Everything ordered before `POOL`, which includes trees, secret doors
    /// and secret corridors.
    /// C macro: rm.h:IS_OBSTRUCTED
    pub(crate) fn is_obstructed(self) -> bool {
        self < Self::Pool
    }

    /// Stairs, ladders, fountains, thrones, sinks, graves and altars.
    /// C macro: rm.h:IS_FURNITURE()
    pub(crate) fn is_furniture(self) -> bool {
        (Self::Stairs..=Self::Altar).contains(&self)
    }
}

/// A map location.
/// C: struct rm
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cell {
    pub terrain: Terrain,
    /// A 6-bit bitfield in C; the port keeps the whole `u8` and masks only
    /// in the save file. The widths agree in practice: a room is numbered at
    /// most 42 (`MAXNROFROOMS` + 2), and subroom `i` is `44 + i`, which
    /// passes 63 only from 21 subrooms on a level (the most in a shipped
    /// level script is minetn-7's 18; themed rooms reach 18 at most when
    /// all forced to "Twin businesses" with THEMERM). C's cave filler
    /// (`join_map`) would recurse without end from number 64; the port
    /// stops there with an assert.
    pub room_no: u8,
    pub edge: bool,
    pub horizontal: bool,
    pub lit: bool,
    /// C: doormask
    pub door_flags: u8,
    /// A secret door in a garden that looks like a tree, or rock that can
    /// be dug in a maze.
    /// C: candig
    pub can_dig: bool,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            terrain: Terrain::Stone,
            room_no: 0,
            edge: false,
            horizontal: false,
            lit: false,
            door_flags: 0,
            can_dig: false,
        }
    }
}

/// Door states, in `Cell::door_flags`. They stay plain `u8`: by terrain the
/// same five bits of C's `rm.flags` hold wall modes, altar masks, drawbridge
/// and ladder bits, and door states are compared by order.
/// C: D_NODOOR
pub(crate) const D_NODOOR: u8 = 0x00;
/// C: D_BROKEN
pub(crate) const D_BROKEN: u8 = 0x01;
/// C: D_ISOPEN
pub(crate) const D_ISOPEN: u8 = 0x02;
/// C: D_CLOSED
pub(crate) const D_CLOSED: u8 = 0x04;
/// C: D_LOCKED
pub(crate) const D_LOCKED: u8 = 0x08;
/// Set together with `D_CLOSED` or `D_LOCKED`.
/// C: D_TRAPPED
pub(crate) const D_TRAPPED: u8 = 0x10;

/// A room's special type, in C value order. Every type from `Shop` on is a
/// shop.
/// C: SHOPBASE
/// C: enum roomtype_types
#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u8)]
pub enum RoomKind {
    Ordinary,
    Themed,
    Court,
    Swamp,
    Vault,
    Beehive,
    Morgue,
    Barracks,
    Zoo,
    Delphi,
    Temple,
    Leprehall,
    Cocknest,
    Anthole,
    Shop,
    ArmorShop,
    ScrollShop,
    PotionShop,
    WeaponShop,
    FoodShop,
    RingShop,
    WandShop,
    ToolShop,
    BookShop,
    FodderShop,
    CandleShop,
}

impl RoomKind {
    /// Every room type, in C value order.
    const ALL: [Self; 26] = [
        Self::Ordinary,
        Self::Themed,
        Self::Court,
        Self::Swamp,
        Self::Vault,
        Self::Beehive,
        Self::Morgue,
        Self::Barracks,
        Self::Zoo,
        Self::Delphi,
        Self::Temple,
        Self::Leprehall,
        Self::Cocknest,
        Self::Anthole,
        Self::Shop,
        Self::ArmorShop,
        Self::ScrollShop,
        Self::PotionShop,
        Self::WeaponShop,
        Self::FoodShop,
        Self::RingShop,
        Self::WandShop,
        Self::ToolShop,
        Self::BookShop,
        Self::FodderShop,
        Self::CandleShop,
    ];

    /// The room type with C value `value`, if there is one.
    pub fn from_c(value: u8) -> Option<Self> {
        Self::ALL.get(usize::from(value)).copied()
    }

    /// The name level scripts use for this type.
    /// C: sp_lev.c:get_mkroom_name()
    /// C: room_types[]
    pub(crate) fn name(self) -> &'static std::ffi::CStr {
        ROOM_TYPE_NAMES
            .iter()
            .find(|(_, kind)| *kind == self)
            .map(|(name, _)| *name)
            .expect("ROOM_TYPE_NAMES lists every room type")
    }

    /// The room type a level script names, ignoring case.
    /// C: sp_lev.c:get_table_roomtype_opt()
    pub(crate) fn from_name(name: &[u8]) -> Option<Self> {
        ROOM_TYPE_NAMES
            .iter()
            .find(|(candidate, _)| {
                nethack_data::support::util::compare_ignore_case(candidate.to_bytes(), name) == 0
            })
            .map(|&(_, kind)| kind)
    }
}

/// In the order of `sp_lev.c`.
/// C: room_types[]
const ROOM_TYPE_NAMES: [(&std::ffi::CStr, RoomKind); 26] = [
    (c"ordinary", RoomKind::Ordinary),
    (c"themed", RoomKind::Themed),
    (c"throne", RoomKind::Court),
    (c"swamp", RoomKind::Swamp),
    (c"vault", RoomKind::Vault),
    (c"beehive", RoomKind::Beehive),
    (c"morgue", RoomKind::Morgue),
    (c"barracks", RoomKind::Barracks),
    (c"zoo", RoomKind::Zoo),
    (c"delphi", RoomKind::Delphi),
    (c"temple", RoomKind::Temple),
    (c"anthole", RoomKind::Anthole),
    (c"cocknest", RoomKind::Cocknest),
    (c"leprehall", RoomKind::Leprehall),
    (c"shop", RoomKind::Shop),
    (c"armor shop", RoomKind::ArmorShop),
    (c"scroll shop", RoomKind::ScrollShop),
    (c"potion shop", RoomKind::PotionShop),
    (c"weapon shop", RoomKind::WeaponShop),
    (c"food shop", RoomKind::FoodShop),
    (c"ring shop", RoomKind::RingShop),
    (c"wand shop", RoomKind::WandShop),
    (c"tool shop", RoomKind::ToolShop),
    (c"book shop", RoomKind::BookShop),
    (c"health food shop", RoomKind::FodderShop),
    (c"candle shop", RoomKind::CandleShop),
];

/// A main room or an entry in C's separate `gs.subrooms` array.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RoomHandle {
    Room(usize),
    Subroom(usize),
}

/// An area a level script keeps teleports or monster generation out of. C
/// saves it field by field (`save_exclusions()`).
/// C: struct exclusion_zone
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExclusionZone {
    /// C: zonetype
    pub zone_type: crate::level_generation::special_level::LevelRegionKind,
    /// C: lx
    pub low_x: i16,
    /// C: ly
    pub low_y: i16,
    /// C: hx
    pub high_x: i16,
    /// C: hy
    pub high_y: i16,
}

/// Rectangular room data corresponding to C `struct mkroom`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Room {
    /// C: lx
    pub low_x: i16,
    /// C: hx
    pub high_x: i16,
    /// C: ly
    pub low_y: i16,
    /// C: hy
    pub high_y: i16,
    pub kind: RoomKind,
    /// The type the room was made with, which stays when
    /// entering the room clears `kind`.
    /// C: orig_rtype
    pub original_kind: RoomKind,
    /// `FILL_NONE`, `FILL_NORMAL` or `FILL_LVFLAGS`.
    /// C: needfill
    pub fill: i8,
    /// C: needjoining
    pub needs_joining: bool,
    pub irregular: bool,
    /// C: roomnoidx
    pub index: usize,
    /// C: rlit
    pub lit: bool,
    /// C: doorct
    pub door_count: usize,
    /// C: fdoor
    pub first_door: usize,
    /// Indices into [`Level::subrooms`].
    /// C: sbrooms
    pub subrooms: Vec<usize>,
}

impl Room {
    pub fn ordinary(low_x: i16, high_x: i16, low_y: i16, high_y: i16) -> Self {
        Self {
            low_x,
            high_x,
            low_y,
            high_y,
            kind: RoomKind::Ordinary,
            original_kind: RoomKind::Ordinary,
            fill: 0,
            needs_joining: true,
            irregular: false,
            index: 0,
            lit: false,
            door_count: 0,
            first_door: 0,
            subrooms: Vec::new(),
        }
    }

    pub(crate) fn contains(&self, x: i16, y: i16) -> bool {
        x >= self.low_x - 1 && x <= self.high_x + 1 && y >= self.low_y - 1 && y <= self.high_y + 1
    }
}

/// A stairway.
/// C: stairway
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Stairway {
    pub position: Coord,
    pub destination: LevelAddress,
    pub up: bool,
    pub is_ladder: bool,
    pub traversed: bool,
}

/// The most rows a bubble has.
/// C: MAX_BMASK
pub const MAX_BMASK: usize = 4;

/// A bubble of air in the Plane of Water, or a cloud in the Plane of Air.
/// What C keeps in `cons` while it moves is `crate::dungeon::elemental_planes::Cargo`.
/// C: struct bubble
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Bubble {
    /// The upper left corner.
    /// C: x, y
    pub top_left: Coord,
    /// The general direction it moves in.
    pub dx: i8,
    pub dy: i8,
    /// Its width, height, then a bit mask for each row.
    /// C: bm
    pub bitmap: [u8; MAX_BMASK + 2],
}

/// Damage a shopkeeper will repair.
/// C: struct damage
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Damage {
    pub when: i64,
    pub cost: i64,
    pub place: Coord,
    /// The terrain to restore.
    /// C: typ
    pub terrain: i8,
    /// Its C `flags` (the port's `door_flags`).
    pub flags: u8,
}

/// An object on the active level.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LevelObject {
    pub kind: nethack_data::tables::ObjectTypeId,
    pub position: Coord,
}

/// What the hero remembers of one map position: the display fields of C
/// `struct rm`, and C `svl.lastseentyp[x][y]`.
///
/// In the context of porting vision and display, facing C's `struct rm`
/// that mixes real terrain with what the hero remembers of it, we decided
/// for a separate per-level memory grid beside `Level::cells` and
/// neglected adding the fields to `Cell`, to keep terrain and presentation
/// apart (upstream-architecture §13.10), accepting that the save codec
/// must merge the two back into C's `struct rm` layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MapMemory {
    /// What the hero remembers seeing there.
    /// C: glyph
    pub glyph: i32,
    /// The angles the hero has seen the position from (`SV*`).
    /// C: seenv
    pub seen_angles: u8,
    /// The hero remembers the position as lit.
    /// C: waslit
    pub was_lit: bool,
    /// The terrain the hero last saw there.
    /// C: svl.lastseentyp[x][y]
    pub last_seen_terrain: Terrain,
}

impl Default for MapMemory {
    /// A new level's memory: unexplored.
    /// C: zerorm
    fn default() -> Self {
        Self {
            glyph: crate::display::GLYPH_UNEXPLORED,
            seen_angles: 0,
            was_lit: false,
            last_seen_terrain: Terrain::Stone,
        }
    }
}

/// Active-level state corresponding to the relevant parts of `dlevel_t`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Level {
    pub(crate) cells: Vec<Cell>,
    /// The hero's memory of each position, indexed like `cells`.
    pub memory: Vec<MapMemory>,
    pub(crate) rects: crate::level_generation::rooms::RectList,
    pub rooms: Vec<Room>,
    /// The room-sized hole reserved by `makerooms()` for a vault, before
    /// `generate_level()` fills it.
    /// C: gv.vault_x, gv.vault_y
    pub(crate) vault_position: Option<Coord>,
    /// Every subroom on the level, in creation order.
    /// C: gs.subrooms
    pub subrooms: Vec<Room>,
    pub stairs: Vec<Stairway>,
    /// Newest first.
    /// C: gf.ftrap
    pub traps: Vec<crate::dungeon::trap::Trap>,
    /// The level's engravings, newest first.
    /// C: head_engr
    pub engravings: Vec<crate::action::engrave::Engraving>,
    pub doors: Vec<Coord>,
    pub objects: Vec<LevelObject>,
    /// The first object at each location,
    /// linked by `next_here`, indexed like `cells`.
    /// C: svl.level.objects[x][y]
    pub objects_at: Vec<Option<ObjectId>>,
    /// The monster at each location.
    /// C: svl.level.monsters[x][y]
    pub monster_at: Vec<Option<MonsterId>>,
    /// The floor objects, linked by `next`.
    /// C: objlist
    pub floor_objects: Option<ObjectId>,
    /// C: svl.level.buriedobjlist
    pub buried_objects: Option<ObjectId>,
    /// The monsters, linked by `next`. Dead monsters stay on it until C
    /// `dmonsfree()` removes them.
    /// C: monlist
    pub monsters: Option<MonsterId>,
    /// The level's long worm tails.
    pub(crate) worms: crate::monster::worm::Worms,
    /// +1 hot, -1 cold, 0 neither.
    /// C: svl.level.flags.temperature
    pub temperature: i8,
    /// Teleporting is blocked.
    /// C: svl.level.flags.noteleport
    pub no_teleport: bool,
    /// A wand of stasis blocks teleports until this turn.
    /// C: svl.level.flags.stasis_until
    pub(crate) stasis_until: i64,
    /// The special-room flags.
    /// C: svl.level.flags.has_vault
    pub has_vault: bool,
    pub has_shop: bool,
    pub has_zoo: bool,
    pub has_court: bool,
    pub has_morgue: bool,
    pub graveyard: bool,
    pub has_beehive: bool,
    pub has_barracks: bool,
    pub has_temple: bool,
    pub has_swamp: bool,
    /// The level is, or comes from, bones left in wizard mode.
    /// C: svl.level.flags.wizard_bones
    pub(crate) wizard_bones: bool,
    /// The heroes who left bones here, the last one first.
    /// C: svl.level.bonesinfo
    pub(crate) dead_heroes: Vec<crate::persistence::save_structs::DeadHero>,
    /// How many doors C has room for, which it saves too.
    /// C: svd.doors_alloc
    pub(crate) door_room: usize,
    /// What C's room for doors holds beyond `doors` in a level read from a
    /// file: some of it are doors of subrooms that C forgets there.
    pub(crate) spare_doors: Vec<Coord>,
    /// The bubbles of the Plane of Water, or the clouds of the Plane of
    /// Air, in list order.
    /// C: svb.bbubbles, ge.ebubbles
    pub bubbles: Vec<Bubble>,
    /// The area the bubbles move in, with a border of one.
    /// C: svx.xmin, svy.ymin, svx.xmax, svy.ymax
    pub bubble_area: [i16; 4],
    /// Repairs a shopkeeper will make, newest
    /// first.
    /// C: svl.level.damagelist
    pub damage: Vec<Damage>,
    /// While Baalzebub's lair is fixed up: an area whose walls
    /// wallification keeps (the insect's legs).
    /// C: bughack
    pub(crate) kept_walls_area: Option<[i16; 4]>,
    /// Where the vibrating square is on the invocation level; no other
    /// feature may take it.
    /// C: invocation_pos
    pub invocation_position: Option<Coord>,
    /// Newest first.
    /// C: sve.exclusion_zones
    pub exclusion_zones: Vec<ExclusionZone>,
    /// Gas clouds and other areas with effects.
    /// C: gr.regions
    pub regions: Vec<crate::dungeon::region::Region>,
    /// How many regions C has room for in its list, which only `#stats` tells.
    /// C: gm.max_regions
    pub(crate) region_room: usize,
    /// The level is outdoors, among trees.
    /// C: svl.level.flags.arboreal
    pub arboreal: bool,
    /// The floor cannot be dug through.
    /// C: svl.level.flags.hardfloor
    pub hard_floor: bool,
    /// C: svl.level.flags.nfountains
    pub fountain_count: u8,
    /// C: svl.level.flags.nsinks
    pub sink_count: u8,
    /// The level is a maze.
    /// C: svl.level.flags.is_maze_lev
    pub is_maze: bool,
    /// The maze's passages are corridors,
    /// with no walls.
    /// C: svl.level.flags.corrmaze
    pub corridor_maze: bool,
    /// A walled, joined cave map.
    /// C: svl.level.flags.is_cavernous_lev
    pub is_cavernous: bool,
    /// Magic mapping fails.
    /// C: svl.level.flags.nommap
    pub no_magic_mapping: bool,
    /// The hero remembers what was seen.
    /// C: svl.level.flags.hero_memory
    pub hero_memory: bool,
    /// Monsters can't see far.
    /// C: svl.level.flags.shortsighted
    pub short_sighted: bool,
    /// C: svl.level.flags.sokoban_rules
    pub sokoban_rules: bool,
    /// C: svl.level.flags.has_town
    pub has_town: bool,
    /// Dying monsters leave objects.
    /// C: svl.level.flags.deathdrops
    pub death_drops: bool,
    /// C: svl.level.flags.noautosearch
    pub no_auto_search: bool,
    /// C: svl.level.flags.fumaroles
    pub fumaroles: bool,
    /// C: svl.level.flags.stormy
    pub stormy: bool,
    /// Random monsters may be made; C sets
    /// it when it starts making a level (`clear_level_structures()`).
    /// C: svl.level.flags.rndmongen
    pub random_monster_generation: bool,
    /// For each room, the lowest room it is known to connect to.
    /// C: gs.smeq
    pub connected_room: [usize; MAX_ROOMS + 1],
}

impl Default for Level {
    fn default() -> Self {
        Self {
            cells: vec![Cell::default(); COLNO * ROWNO],
            memory: vec![MapMemory::default(); COLNO * ROWNO],
            rects: crate::level_generation::rooms::RectList::default(),
            rooms: Vec::new(),
            vault_position: None,
            subrooms: Vec::new(),
            stairs: Vec::new(),
            traps: Vec::new(),
            engravings: Vec::new(),
            doors: Vec::new(),
            objects: Vec::new(),
            objects_at: vec![None; COLNO * ROWNO],
            monster_at: vec![None; COLNO * ROWNO],
            floor_objects: None,
            buried_objects: None,
            monsters: None,
            worms: crate::monster::worm::Worms::default(),
            temperature: 0,
            no_teleport: false,
            stasis_until: 0,
            has_vault: false,
            has_shop: false,
            has_zoo: false,
            has_court: false,
            has_morgue: false,
            graveyard: false,
            has_beehive: false,
            has_barracks: false,
            has_temple: false,
            has_swamp: false,
            wizard_bones: false,
            dead_heroes: Vec::new(),
            door_room: 0,
            spare_doors: Vec::new(),
            bubbles: Vec::new(),
            bubble_area: [0; 4],
            damage: Vec::new(),
            kept_walls_area: None,
            invocation_position: None,
            exclusion_zones: Vec::new(),
            regions: Vec::new(),
            region_room: 0,
            arboreal: false,
            hard_floor: false,
            fountain_count: 0,
            sink_count: 0,
            is_maze: false,
            corridor_maze: false,
            is_cavernous: false,
            no_magic_mapping: false,
            hero_memory: false,
            short_sighted: false,
            sokoban_rules: false,
            has_town: false,
            death_drops: false,
            no_auto_search: false,
            fumaroles: false,
            stormy: false,
            random_monster_generation: false,
            connected_room: [0; MAX_ROOMS + 1],
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LevelError {
    #[error("no room is available for stairs")]
    NoRoom,
    #[error("no upstairs is available for hero placement")]
    NoUpstairs,
    #[error("coordinate out of bounds: {0:?}")]
    OutOfBounds(Coord),
}

impl Level {
    pub(crate) fn room(&self, reference: RoomHandle) -> &Room {
        match reference {
            RoomHandle::Room(index) => &self.rooms[index],
            RoomHandle::Subroom(index) => &self.subrooms[index],
        }
    }

    pub(crate) fn room_mut(&mut self, reference: RoomHandle) -> &mut Room {
        match reference {
            RoomHandle::Room(index) => &mut self.rooms[index],
            RoomHandle::Subroom(index) => &mut self.subrooms[index],
        }
    }

    /// The room C's `svr.rooms[index]` holds: a room, or a subroom from
    /// `SUBROOM_BASE` on.
    pub(crate) fn room_by_c_index(&self, index: usize) -> Option<&Room> {
        if index >= SUBROOM_BASE {
            self.subrooms.get(index - SUBROOM_BASE)
        } else {
            self.rooms.get(index)
        }
    }

    /// [`Level::room_by_c_index`], to change.
    pub(crate) fn room_by_c_index_mut(&mut self, index: usize) -> &mut Room {
        if index >= SUBROOM_BASE {
            &mut self.subrooms[index - SUBROOM_BASE]
        } else {
            &mut self.rooms[index]
        }
    }

    pub(crate) fn room_no(&self, reference: RoomHandle) -> u8 {
        let index = match reference {
            RoomHandle::Room(index) => index,
            RoomHandle::Subroom(index) => SUBROOM_BASE + index,
        };
        index as u8 + ROOM_OFFSET
    }

    /// Sets the room numbers of a room, its walls and its subrooms, unless
    /// it is irregular or already done.
    /// C: mklev.c:topologize()
    pub(crate) fn topologize_by_reference(&mut self, reference: RoomHandle) {
        let room = self.room(reference).clone();
        let room_no = self.room_no(reference);
        // Skip a room already done (a shop handled out of order) or one that
        // is not rectangular (it must be done already).
        if room.irregular
            || self
                .cell(Coord {
                    x: room.low_x,
                    y: room.low_y,
                })
                .is_ok_and(|cell| cell.room_no == room_no)
        {
            return;
        }
        for x in room.low_x..=room.high_x {
            for y in room.low_y..=room.high_y {
                let cell = self
                    .cell_mut(Coord { x, y })
                    .expect("level generation keeps rooms and their walls on the map");
                cell.room_no = room_no;
            }
        }
        for x in room.low_x - 1..=room.high_x + 1 {
            for y in [room.low_y - 1, room.high_y + 1] {
                let cell = self
                    .cell_mut(Coord { x, y })
                    .expect("level generation keeps rooms and their walls on the map");
                cell.edge = true;
                if cell.room_no != 0 {
                    cell.room_no = 1;
                } else {
                    cell.room_no = room_no;
                }
            }
        }
        for x in [room.low_x - 1, room.high_x + 1] {
            for y in room.low_y..=room.high_y {
                let cell = self
                    .cell_mut(Coord { x, y })
                    .expect("level generation keeps rooms and their walls on the map");
                cell.edge = true;
                if cell.room_no != 0 {
                    cell.room_no = 1;
                } else {
                    cell.room_no = room_no;
                }
            }
        }
        for subroom in room.subrooms {
            self.topologize_by_reference(RoomHandle::Subroom(subroom));
        }
    }

    pub fn add_room(&mut self, room: Room) {
        let room_no = (self.rooms.len() as u8) + ROOM_OFFSET;
        for x in room.low_x..=room.high_x {
            for y in room.low_y..=room.high_y {
                let cell = self
                    .cell_mut(Coord { x, y })
                    .expect("callers add rooms that lie on the map");
                cell.terrain = Terrain::Room;
                cell.room_no = room_no;
            }
        }
        self.rooms.push(room);
    }

    pub fn cell(&self, position: Coord) -> Result<&Cell, LevelError> {
        self.index(position).map(|index| &self.cells[index])
    }

    /// C: levl[x][y].seenv
    pub(crate) fn seen_angles_at(&self, position: Coord) -> u8 {
        self.memory[cell_index(position.x, position.y)].seen_angles
    }

    pub(crate) fn set_seen_angles(&mut self, position: Coord, seen_angles: u8) {
        self.memory[cell_index(position.x, position.y)].seen_angles = seen_angles;
    }

    /// C: levl[x][y].waslit
    pub(crate) fn was_lit_at(&self, position: Coord) -> bool {
        self.memory[cell_index(position.x, position.y)].was_lit
    }

    pub(crate) fn set_was_lit(&mut self, position: Coord, was_lit: bool) {
        self.memory[cell_index(position.x, position.y)].was_lit = was_lit;
    }

    pub fn cell_mut(&mut self, position: Coord) -> Result<&mut Cell, LevelError> {
        self.index(position).map(|index| &mut self.cells[index])
    }

    /// C: mklev.c:generate_stairs()
    pub fn generate_stairs(
        &mut self,
        address: LevelAddress,
        dungeon_levels: i16,
        rng: &mut GameRng,
    ) -> Result<(), LevelError> {
        if address.level != dungeon_levels {
            let room = self.find_stairs_room(rng)?;
            let position = self
                .random_room_free_spot_by_index(room, rng)
                .unwrap_or_else(|| {
                    let room = &self.rooms[room];
                    self.random_room_position(room, rng)
                });
            self.make_stairs(address, dungeon_levels, position, false);
        }
        if address.level != 1 {
            let room = self.find_stairs_room(rng)?;
            let position = self
                .random_room_free_spot_by_index(room, rng)
                .unwrap_or_else(|| {
                    let room = &self.rooms[room];
                    self.random_room_position(room, rng)
                });
            self.make_stairs(address, dungeon_levels, position, true);
        }
        Ok(())
    }

    /// C: stairs.c:u_on_upstairs()
    pub fn place_hero_upstairs(
        &self,
        address: LevelAddress,
        rng: &mut GameRng,
    ) -> Result<Coord, LevelError> {
        if let Some(position) = self
            .stairs
            .iter()
            .find(|stairway| stairway.up)
            .map(|stairway| stairway.position)
        {
            return Ok(position);
        }
        if let Some(position) = self
            .stairs
            .iter()
            .find(|stairway| stairway.destination.dungeon != address.dungeon && !stairway.up)
            .map(|stairway| stairway.position)
        {
            return Ok(position);
        }
        self.random_spot(rng)
    }

    /// C: mkmaze.c:place_lregion()
    fn random_spot(&self, rng: &mut GameRng) -> Result<Coord, LevelError> {
        for _ in 0..200 {
            let position = Coord {
                x: rng.range((COLNO - 1) as i32, 1) as i16,
                y: rng.range(ROWNO as i32, 0) as i16,
            };
            let cell = self.cell(position)?;
            if !self.occupied(position) && cell.terrain == Terrain::Room {
                return Ok(position);
            }
        }
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let position = Coord { x, y };
                let cell = self.cell(position)?;
                if !self.occupied(position) && cell.terrain == Terrain::Room {
                    return Ok(position);
                }
            }
        }
        Err(LevelError::NoUpstairs)
    }

    /// C: mklev.c:generate_stairs_find_room()
    pub(crate) fn find_stairs_room(&mut self, rng: &mut GameRng) -> Result<usize, LevelError> {
        if self.rooms.is_empty() {
            return Err(LevelError::NoRoom);
        }
        for phase in (0..=2).rev() {
            let candidates: Vec<usize> = self
                .rooms
                .iter()
                .enumerate()
                .filter(|(index, room)| self.stairs_room_good(*index, room, phase))
                .map(|(index, _)| index)
                .collect();
            if !candidates.is_empty() {
                return Ok(candidates[rng.below(candidates.len() as i32) as usize]);
            }
        }
        Ok(rng.below(self.rooms.len() as i32) as usize)
    }

    /// C: mklev.c:generate_stairs_room_good()
    fn stairs_room_good(&self, index: usize, room: &Room, phase: i32) -> bool {
        (room.needs_joining || phase < 0)
            && ((!self.has_downstairs(index) && !self.has_upstairs(index)) || phase < 1)
            && (room.kind == RoomKind::Ordinary || (phase < 2 && room.kind == RoomKind::Themed))
    }

    /// C: mkroom.c:has_upstairs()
    pub(crate) fn has_upstairs(&self, room: usize) -> bool {
        self.stairs
            .iter()
            .any(|stairway| stairway.up && self.inside_room(room, stairway.position))
    }

    /// C: mkroom.c:has_dnstairs()
    pub(crate) fn has_downstairs(&self, room: usize) -> bool {
        self.stairs
            .iter()
            .any(|stairway| !stairway.up && self.inside_room(room, stairway.position))
    }

    /// Adds a stairway (or ladder) to the front of the list.
    /// C: stairs.c:stairway_add()
    pub(crate) fn stairway_add(
        &mut self,
        position: Coord,
        up: bool,
        is_ladder: bool,
        destination: LevelAddress,
    ) {
        self.stairs.insert(
            0,
            Stairway {
                position,
                destination,
                up,
                is_ladder,
                traversed: false,
            },
        );
    }

    /// C: mklev.c:mkstairs()
    fn make_stairs(
        &mut self,
        address: LevelAddress,
        dungeon_levels: i16,
        position: Coord,
        up: bool,
    ) {
        let destination = LevelAddress {
            dungeon: address.dungeon,
            level: address.level + if up { -1 } else { 1 },
        };
        self.stairs.insert(
            0,
            Stairway {
                position,
                destination,
                up,
                is_ladder: false,
                traversed: false,
            },
        );
        let cell = self
            .cell_mut(position)
            .expect("stairs go on a free spot of a room, on the map");
        cell.terrain = Terrain::Stairs;
        cell.door_flags = if up { LA_UP } else { LA_DOWN };
        debug_assert!(dungeon_levels >= 1);
    }

    /// Whether a trap, furniture, a pool or lava is at `position`. C's
    /// pool test skips moat drawbridges on Juiblex's level, which is never
    /// made here, and its invocation-position test only matters on the
    /// vibrating square's level, a special level.
    /// C: mklev.c:occupied()
    pub(crate) fn occupied(&self, position: Coord) -> bool {
        let Ok(cell) = self.cell(position) else {
            return false;
        };
        let under = (cell.terrain == Terrain::DrawbridgeUp).then_some(cell.door_flags & DB_UNDER);
        self.traps.iter().any(|trap| trap.position == position)
            || (Terrain::Stairs..=Terrain::Altar).contains(&cell.terrain)
            || matches!(cell.terrain, Terrain::LavaPool | Terrain::LavaWall)
            || under == Some(DB_LAVA)
            || matches!(cell.terrain, Terrain::Pool | Terrain::Moat | Terrain::Water)
            || under == Some(DB_MOAT)
            // C invocation_pos()
            || self.invocation_position == Some(position)
    }

    /// A random column of room `reference`'s floor.
    /// C: mkroom.c:somex()
    pub(crate) fn random_x(&self, reference: RoomHandle, rng: &mut GameRng) -> i16 {
        let r = self.room(reference);
        rng.range(i32::from(r.high_x - r.low_x + 1), i32::from(r.low_x)) as i16
    }

    /// A random row of room `reference`'s floor.
    /// C: mkroom.c:somey()
    pub(crate) fn random_y(&self, reference: RoomHandle, rng: &mut GameRng) -> i16 {
        let r = self.room(reference);
        rng.range(i32::from(r.high_y - r.low_y + 1), i32::from(r.low_y)) as i16
    }

    /// A random free floor spot in a room or subroom; on failure, the last
    /// spot tried, which C callers go on to use.
    /// C: mkroom.c:somexyspace()
    pub(crate) fn random_room_free_spot(
        &self,
        reference: RoomHandle,
        rng: &mut GameRng,
    ) -> (bool, Coord) {
        let mut last = Coord::default();
        for _ in 0..=100 {
            let (found, position) = self.random_room_spot(reference, rng);
            last = position;
            let okay = found
                && crate::dungeon::level::is_on_map(position.x, position.y)
                && !self.occupied(position)
                && self.cell(position).is_ok_and(|cell| {
                    matches!(
                        cell.terrain,
                        Terrain::Room | Terrain::Corridor | Terrain::Ice
                    )
                });
            if okay {
                return (true, position);
            }
        }
        (false, last)
    }

    /// C: mkroom.c:somexyspace()
    pub(crate) fn random_room_free_spot_by_index(
        &mut self,
        room: usize,
        rng: &mut GameRng,
    ) -> Option<Coord> {
        // C `do { ... } while (trycnt++ < 100 && !okay)` makes up to 101
        // attempts and keeps going when somexy() itself fails.
        for _ in 0..=100 {
            let found = self
                .random_room_spot_by_index(room, rng)
                .filter(|&position| {
                    !self.occupied(position)
                        && self.cell(position).is_ok_and(|cell| {
                            matches!(
                                cell.terrain,
                                Terrain::Room | Terrain::Corridor | Terrain::Ice
                            )
                        })
                });
            if found.is_some() {
                return found;
            }
        }
        None
    }

    /// C: mkroom.c:somexy()
    pub(crate) fn random_room_spot_by_index(
        &mut self,
        room: usize,
        rng: &mut GameRng,
    ) -> Option<Coord> {
        let (found, position) = self.random_room_spot(RoomHandle::Room(room), rng);
        found.then_some(position)
    }

    /// A random spot in a room or subroom, outside its subrooms. On failure
    /// the coordinate is the last one C left in its `coord`, which some
    /// callers go on to use.
    /// C: mkroom.c:somexy()
    pub(crate) fn random_room_spot(
        &self,
        reference: RoomHandle,
        rng: &mut GameRng,
    ) -> (bool, Coord) {
        let room = self.room(reference);
        let room_no = self.room_no(reference);
        let in_room = |position: Coord| {
            self.cell(position)
                .is_ok_and(|cell| !cell.edge && cell.room_no == room_no)
        };
        let mut position = Coord { x: 0, y: 0 };
        if room.irregular {
            for _ in 0..100 {
                position = self.random_room_position(room, rng);
                if in_room(position) {
                    return (true, position);
                }
            }
            // Try harder; exhaustively search until one is found.
            for x in room.low_x..=room.high_x {
                for y in room.low_y..=room.high_y {
                    if in_room(Coord { x, y }) {
                        return (true, Coord { x, y });
                    }
                }
            }
            return (
                false,
                Coord {
                    x: room.high_x + 1,
                    y: room.high_y + 1,
                },
            );
        }
        if room.subrooms.is_empty() {
            return (true, self.random_room_position(room, rng));
        }
        // C `while (tries++ < 100)`, then `if (tries >= 100) fail`: a
        // spot found on the hundredth try still fails.
        let mut tries = 0;
        while tries < 100 {
            tries += 1;
            position = self.random_room_position(room, rng);
            if self.cell(position).is_ok_and(|cell| cell.terrain.is_wall()) {
                continue;
            }
            if !room
                .subrooms
                .iter()
                .any(|&subroom| self.inside_subroom(subroom, position))
            {
                break;
            }
        }
        (tries < 100, position)
    }

    fn random_room_position(&self, room: &Room, rng: &mut GameRng) -> Coord {
        Coord {
            x: rng.range((room.high_x - room.low_x + 1) as i32, i32::from(room.low_x)) as i16,
            y: rng.range((room.high_y - room.low_y + 1) as i32, i32::from(room.low_y)) as i16,
        }
    }

    /// C: mkroom.c:inside_room()
    pub(crate) fn is_inside_room(&self, reference: RoomHandle, position: Coord) -> bool {
        let c_index = match reference {
            RoomHandle::Room(index) => index,
            RoomHandle::Subroom(index) => SUBROOM_BASE + index,
        };
        self.inside(self.room(reference), c_index, position)
    }

    /// Whether `terrain` is a tree; in a forest, what would be stone is too.
    /// C macro: rm.h:IS_TREE()
    pub(crate) fn is_tree(&self, terrain: Terrain) -> bool {
        terrain == Terrain::Tree || (self.arboreal && terrain == Terrain::Stone)
    }

    /// Whether `position` is in the level's town: within the bounding box,
    /// walls included, of a room with subrooms, or anywhere when no room has
    /// any. Not `inside_room()`: a room with subrooms is irregular, which
    /// would leave out the town's buildings.
    /// C: hack.c:in_town()
    pub(crate) fn in_town(&self, position: Coord) -> bool {
        if !self.has_town {
            return false;
        }
        let mut has_subrooms = false;
        for room in &self.rooms {
            if !room.subrooms.is_empty() {
                has_subrooms = true;
                if room.contains(position.x, position.y) {
                    return true;
                }
            }
        }
        !has_subrooms
    }

    fn inside_room(&self, room: usize, position: Coord) -> bool {
        self.inside(&self.rooms[room], room, position)
    }

    fn inside_subroom(&self, subroom: usize, position: Coord) -> bool {
        self.inside(&self.subrooms[subroom], SUBROOM_BASE + subroom, position)
    }

    /// `c_index` is the room's index in C `svr.rooms`.
    /// C: mkroom.c:inside_room()
    fn inside(&self, room: &Room, c_index: usize, position: Coord) -> bool {
        if room.irregular {
            self.cell(position).is_ok_and(|cell| {
                !cell.edge && usize::from(cell.room_no) == c_index + usize::from(ROOM_OFFSET)
            })
        } else {
            room.contains(position.x, position.y)
        }
    }

    /// Whether a wall spine can join `(x, y)`; out of bounds is not a wall.
    /// C: mkmaze.c:iswall()
    fn is_wall_for_spine(&self, x: i16, y: i16) -> bool {
        self.cell(Coord { x, y }).ok().is_some_and(|cell| {
            cell.terrain.is_wall()
                || matches!(
                    cell.terrain,
                    Terrain::Door
                        | Terrain::LavaWall
                        | Terrain::Water
                        | Terrain::SecretDoor
                        | Terrain::IronBars
                )
        })
    }

    /// Out of bounds counts as stone.
    /// C: mkmaze.c:iswall_or_stone()
    fn is_wall_or_stone(&self, at: Coord) -> bool {
        let Coord { x, y } = at;
        self.cell(Coord { x, y })
            .ok()
            .is_none_or(|cell| cell.terrain == Terrain::Stone || self.is_wall_for_spine(x, y))
    }

    /// Out of bounds, stone or any wall (`IS_STWALL`).
    /// C: mkmaze.c:is_solid()
    fn is_solid(&self, x: i16, y: i16) -> bool {
        self.cell(Coord { x, y })
            .ok()
            .is_none_or(|cell| cell.terrain <= Terrain::DrawbridgeWall)
    }

    /// Whether (`x`, `y`), on the map, is stone or any wall.
    /// C macro: rm.h:IS_STWALL()
    pub(crate) fn is_stone_or_wall(&self, x: i16, y: i16) -> bool {
        self.is_solid(x, y)
    }

    /// Whether (`x`, `y`) is in the area whose walls wallification keeps.
    /// C macro: dungeon.h:within_bounded_area(), of `gb.bughack.inarea`
    fn in_kept_walls_area(&self, x: i16, y: i16) -> bool {
        self.kept_walls_area
            .is_some_and(|[x1, y1, x2, y2]| x >= x1 && x <= x2 && y >= y1 && y <= y2)
    }

    /// C: mkmaze.c:wall_cleanup()
    fn wall_cleanup(&mut self, x1: i16, y1: i16, x2: i16, y2: i16) {
        for x in x1..=x2 {
            for y in y1..=y2 {
                if self.in_kept_walls_area(x, y) {
                    continue;
                }
                let terrain = self
                    .cell(Coord { x, y })
                    .expect("callers wallify an area of the map")
                    .terrain;
                if terrain.is_wall()
                    && terrain != Terrain::DrawbridgeWall
                    && self.is_solid(x - 1, y - 1)
                    && self.is_solid(x - 1, y)
                    && self.is_solid(x - 1, y + 1)
                    && self.is_solid(x, y - 1)
                    && self.is_solid(x, y + 1)
                    && self.is_solid(x + 1, y - 1)
                    && self.is_solid(x + 1, y)
                    && self.is_solid(x + 1, y + 1)
                {
                    self.cell_mut(Coord { x, y })
                        .expect("callers wallify an area of the map")
                        .terrain = Terrain::Stone;
                }
            }
        }
    }

    /// C: mkmaze.c:fix_wall_spines()
    /// C: mkmaze.c:extend_spine()
    pub(crate) fn fix_wall_spines(&mut self, x1: i16, y1: i16, x2: i16, y2: i16) {
        const SPINES: [Terrain; 16] = [
            Terrain::VerticalWall,
            Terrain::HorizontalWall,
            Terrain::HorizontalWall,
            Terrain::HorizontalWall,
            Terrain::VerticalWall,
            Terrain::TopRightCorner,
            Terrain::TopLeftCorner,
            Terrain::TDownWall,
            Terrain::VerticalWall,
            Terrain::BottomRightCorner,
            Terrain::BottomLeftCorner,
            Terrain::TUpWall,
            Terrain::VerticalWall,
            Terrain::TLeftWall,
            Terrain::TRightWall,
            Terrain::CrossWall,
        ];
        // UB-117: a wizard's wish for a wall in the last column or row asks
        // for an area one past the map, and the game ends here, as in C.
        if x1 < 0 || x2 >= COLNO as i16 || x1 > x2 || y1 < 0 || y2 >= ROWNO as i16 || y1 > y2 {
            game_panic(format_args!(
                "wall_extends: bad bounds ({x1},{y1}) to ({x2},{y2})"
            ));
        }
        for x in x1..=x2 {
            for y in y1..=y2 {
                let terrain = self
                    .cell(Coord { x, y })
                    .expect("the area was checked above to be on the map")
                    .terrain;
                if !(terrain.is_wall() && terrain != Terrain::DrawbridgeWall) {
                    continue;
                }
                // Indexed like C's locale[x][y]: locale[1][0] is north.
                let mut locale = [[false; 3]; 3];
                for (i, column) in locale.iter_mut().enumerate() {
                    for (j, entry) in column.iter_mut().enumerate() {
                        if (i, j) != (1, 1) {
                            let (low_x, low_y) = (x - 1 + i as i16, y - 1 + j as i16);
                            // The baalz insect's legs stand in stone.
                            *entry = if self.in_kept_walls_area(x, y) {
                                self.is_wall_for_spine(low_x, low_y)
                            } else {
                                self.is_wall_or_stone(Coord { x: low_x, y: low_y })
                            };
                        }
                    }
                }
                let extend_spine = |wall_there: bool, dx: i16, dy: i16| -> usize {
                    if !wall_there {
                        return 0;
                    }
                    let next_x = (1 + dx) as usize;
                    let next_y = (1 + dy) as usize;
                    let surrounded = if dx != 0 {
                        locale[1][0] && locale[1][2] && locale[next_x][0] && locale[next_x][2]
                    } else {
                        locale[0][1] && locale[2][1] && locale[0][next_y] && locale[2][next_y]
                    };
                    usize::from(!surrounded)
                };
                let bits = (extend_spine(self.is_wall_for_spine(x, y - 1), 0, -1) << 3)
                    | (extend_spine(self.is_wall_for_spine(x, y + 1), 0, 1) << 2)
                    | (extend_spine(self.is_wall_for_spine(x + 1, y), 1, 0) << 1)
                    | extend_spine(self.is_wall_for_spine(x - 1, y), -1, 0);
                if bits != 0 {
                    self.cell_mut(Coord { x, y })
                        .expect("callers wallify an area of the map")
                        .terrain = SPINES[bits];
                }
            }
        }
    }

    /// C: mkmaze.c:wallification()
    pub(crate) fn wallify(&mut self, x1: i16, y1: i16, x2: i16, y2: i16) {
        self.wall_cleanup(x1, y1, x2, y2);
        self.fix_wall_spines(x1, y1, x2, y2);
    }

    /// Sets the room number of the area of (`sx`, `sy`)'s terrain around
    /// it, growing `bounds` to it. Returns the count of fills (C
    /// `gn.n_loc_filled`, which counts a location filled twice twice).
    /// C: mkmap.c:flood_fill_rm()
    // C's own parameter list.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn flood_fill_room(
        &mut self,
        mut start_x: i16,
        start_y: i16,
        room_no: u8,
        lit: bool,
        any_room: bool,
        bounds: &mut crate::level_generation::rooms::Rect,
    ) -> i32 {
        let mut filled_count = 0;
        let foreground = self
            .cell(Coord {
                x: start_x,
                y: start_y,
            })
            .expect("callers seed the fill on the map")
            .terrain;
        while start_x > 0 {
            let cell = self
                .cell(Coord {
                    x: start_x,
                    y: start_y,
                })
                .expect("the walk left stops before column 0");
            // C IS_ROOM()
            let matches = if any_room {
                cell.terrain >= Terrain::Room
            } else {
                cell.terrain == foreground
            };
            if !matches || cell.room_no == room_no {
                break;
            }
            start_x -= 1;
        }
        start_x += 1;
        bounds.low_x = bounds.low_x.min(start_x);
        bounds.low_y = bounds.low_y.min(start_y);

        let mut i = start_x;
        while i <= COLNO as i16 - 2 {
            let cell = self
                .cell(Coord { x: i, y: start_y })
                .expect("the row stays within columns 1 to COLNO - 2");
            if cell.terrain != foreground {
                break;
            }
            let cell = self
                .cell_mut(Coord { x: i, y: start_y })
                .expect("the row stays within columns 1 to COLNO - 2");
            cell.room_no = room_no;
            cell.lit = lit;
            if any_room {
                for near_x in if i == start_x { i - 1 } else { i }..=i + 1 {
                    for near_y in start_y - 1..=start_y + 1 {
                        let Ok(cell) = self.cell_mut(Coord {
                            x: near_x,
                            y: near_y,
                        }) else {
                            continue;
                        };
                        if cell.terrain.is_wall()
                            || matches!(cell.terrain, Terrain::Door | Terrain::SecretDoor)
                        {
                            cell.edge = true;
                            if lit {
                                cell.lit = true;
                            }
                            if cell.room_no == 0 {
                                cell.room_no = room_no;
                            } else if cell.room_no != room_no {
                                cell.room_no = 1;
                            }
                        }
                    }
                }
            }
            filled_count += 1;
            i += 1;
        }
        let next_x = i;

        for dy in [start_y - 1, start_y + 1] {
            if self.cell(Coord { x: start_x, y: dy }).is_err() {
                continue;
            }
            for i in start_x..next_x {
                if self
                    .cell(Coord { x: i, y: dy })
                    .expect("the neighbouring row is on the map (checked above), and so are the columns next to the row's")
                    .terrain
                    == foreground
                {
                    if self
                        .cell(Coord { x: i, y: dy })
                        .expect("the neighbouring row is on the map (checked above), and so are the columns next to the row's")
                        .room_no
                        != room_no
                    {
                        filled_count += self.flood_fill_room(i, dy, room_no, lit, any_room, bounds);
                    }
                } else {
                    if (i > start_x || self.cell(Coord { x: i - 1, y: dy }).is_ok())
                        && self
                            .cell(Coord { x: i - 1, y: dy })
                            .expect("the neighbouring row is on the map (checked above), and so are the columns next to the row's")
                            .terrain
                            == foreground
                        && self
                            .cell(Coord { x: i - 1, y: dy })
                            .expect("the neighbouring row is on the map (checked above), and so are the columns next to the row's")
                            .room_no
                            != room_no
                    {
                        filled_count +=
                            self.flood_fill_room(i - 1, dy, room_no, lit, any_room, bounds);
                    }
                    if (i < next_x - 1 || self.cell(Coord { x: i + 1, y: dy }).is_ok())
                        && self
                            .cell(Coord { x: i + 1, y: dy })
                            .expect("the neighbouring row is on the map (checked above), and so are the columns next to the row's")
                            .terrain
                            == foreground
                        && self
                            .cell(Coord { x: i + 1, y: dy })
                            .expect("the neighbouring row is on the map (checked above), and so are the columns next to the row's")
                            .room_no
                            != room_no
                    {
                        filled_count +=
                            self.flood_fill_room(i + 1, dy, room_no, lit, any_room, bounds);
                    }
                }
            }
        }
        bounds.high_x = bounds.high_x.max(next_x - 1);
        bounds.high_y = bounds.high_y.max(start_y);
        filled_count
    }

    fn index(&self, position: Coord) -> Result<usize, LevelError> {
        if position.x < 0
            || position.y < 0
            || position.x as usize >= COLNO
            || position.y as usize >= ROWNO
        {
            return Err(LevelError::OutOfBounds(position));
        }
        Ok(position.x as usize * ROWNO + position.y as usize)
    }
}

/// The index of (`x`, `y`) in a column-major map array like C's
/// `[COLNO][ROWNO]` ones.
pub(crate) fn cell_index(x: i16, y: i16) -> usize {
    x as usize * ROWNO + y as usize
}

/// Light values of `set_terrain_and_lit_if_allowed()`.
/// C: SET_LIT_RANDOM, SET_LIT_NOCHANGE
const SET_LIT_RANDOM: i8 = -1;
pub(crate) const SET_LIT_NOCHANGE: i8 = -2;

impl crate::game::Game {
    /// Sets the terrain at `(x, y)` unless it is stairs or a ladder. `terrain`
    /// is a C location type; values outside `STONE..MAX_TYPE` are refused.
    /// C: mkmaze.c:set_levltyp()
    pub fn set_terrain_if_allowed(&mut self, x: i16, y: i16, terrain: i8) -> bool {
        let Some(new) = u8::try_from(terrain).ok().and_then(Terrain::from_c) else {
            return false;
        };
        let Ok(cell) = self.level.cell_mut(Coord { x, y }) else {
            return false;
        };
        let old = cell.terrain;
        // Secret doors in garden themed rooms stay secret doors.
        if old == Terrain::SecretDoor && new == Terrain::Air {
            cell.can_dig = true;
            return true;
        }
        if matches!(old, Terrain::Ladder | Terrain::Stairs) {
            return false;
        }
        let was_ice = self.level.is_ice(x, y);
        let cell = self
            .level
            .cell_mut(Coord { x, y })
            .expect("cell_mut() found this position above");
        cell.terrain = new;
        if matches!(new, Terrain::LavaPool | Terrain::LavaWall) {
            cell.lit = true;
        }
        if was_ice && new != Terrain::Ice {
            // Frozen corpses resume rotting; no more ice to melt away.
            self.object_ice_effects(x, y, true);
            self.level_extras
                .spot_stop_timers(x, y, crate::timer::MELT_ICE_AWAY);
        }
        if (old == Terrain::Fountain) != (new == Terrain::Fountain)
            || (old == Terrain::Sink) != (new == Terrain::Sink)
        {
            self.level.count_level_features();
        }
        true
    }

    /// C: mkmaze.c:set_levltyp_lit()
    pub(crate) fn set_terrain_and_lit_if_allowed(
        &mut self,
        x: i16,
        y: i16,
        terrain: i8,
        lit: i8,
    ) -> bool {
        let set = self.set_terrain_if_allowed(x, y, terrain);
        if set && lit != SET_LIT_NOCHANGE {
            let lit = if terrain == Terrain::LavaPool as i8 || terrain == Terrain::LavaWall as i8 {
                true
            } else if lit == SET_LIT_RANDOM {
                self.rng.below(2) != 0
            } else {
                lit != 0
            };
            self.level
                .cell_mut(Coord { x, y })
                .expect("set_terrain_if_allowed() set the terrain there, so it is on the map")
                .lit = lit;
        }
        set
    }

    /// C: sp_lev.c:sel_set_ter()
    pub(crate) fn selection_set_terrain(&mut self, x: i16, y: i16, terrain: i8, lit: i8) {
        if !self.set_terrain_and_lit_if_allowed(x, y, terrain, lit) {
            return;
        }
        let horizontal_left = x != 0
            && self
                .level
                .cell(Coord { x: x - 1, y })
                .is_ok_and(|cell| cell.terrain.is_wall() || cell.horizontal);
        let cell = self
            .level
            .cell_mut(Coord { x, y })
            .expect("set_terrain_and_lit_if_allowed() set the terrain there, so it is on the map");
        match cell.terrain {
            Terrain::SecretDoor | Terrain::Door => {
                if cell.terrain == Terrain::SecretDoor {
                    cell.door_flags = D_CLOSED;
                }
                if horizontal_left {
                    cell.horizontal = true;
                }
            }
            Terrain::HorizontalWall | Terrain::IronBars => cell.horizontal = true,
            Terrain::Ice => {
                // C `icedpool`, for levels with des.level_init().
                if let Some(coder) = &self.level_generation.level_script
                    && coder.init_present
                {
                    cell.door_flags = if coder.iced_pools { 8 } else { 16 };
                }
            }
            Terrain::Cloud => {
                // Clouds cannot have engravings.
                self.level.delete_engraving_at(x, y);
            }
            _ => {}
        }
    }

    /// What is above `at`.
    /// C: dungeon.c:ceiling()
    pub(crate) fn ceiling(&self, at: Coord) -> &'static str {
        let Coord { x, y } = at;
        let terrain = self.level.terrain_at(x, y);
        let hero_level = self.hero.level;
        if !self.level.in_rooms(x, y, Some(RoomKind::Vault)).is_empty() {
            "vault's ceiling"
        } else if !self.level.in_rooms(x, y, Some(RoomKind::Temple)).is_empty() {
            "temple's ceiling"
        } else if !self.level.in_rooms(x, y, Some(RoomKind::Shop)).is_empty() {
            "shop's ceiling"
        } else if self.topology.is_named(hero_level, "water") {
            "water above"
        } else if terrain == Terrain::Air || terrain == Terrain::Cloud {
            "sky"
        } else if self.topology.is_named(hero_level, "fire") {
            "flames above"
        } else if self.topology.in_quest(hero_level) {
            "expanse above"
        } else if self.underwater() {
            "water's surface"
        } else if (terrain >= Terrain::Room && !self.topology.is_named(hero_level, "earth"))
            || terrain.is_wall()
            || terrain == Terrain::Door
            || terrain == Terrain::SecretDoor
        {
            "ceiling"
        } else {
            "rock cavern"
        }
    }

    /// C: dbridge.c:is_pool()
    pub fn is_pool(&self, x: i16, y: i16) -> bool {
        if !is_on_map(x, y) {
            return false;
        }
        let terrain = self.level.terrain_at(x, y);
        matches!(terrain, Terrain::Pool | Terrain::Moat | Terrain::Water) || self.is_moat(x, y)
    }

    /// What the hero would call the ground at (`x`, `y`).
    /// C: dungeon.c:surface()
    pub(crate) fn surface(&mut self, x: i16, y: i16) -> &'static str {
        use crate::dungeon::level::Terrain;
        let terrain = self.level.surface_at(x, y);
        if let Some(engulfer) = self.hero.stuck_to
            && self.hero.swallowed
            && self.hero.is_at(x, y)
        {
            let t = self.monsters.monster_type_of(&self.catalog, engulfer);
            if t.is_animal() {
                return if t.digests() { "maw" } else { "husk" };
            }
        }
        let hero_level = self.hero.level;
        if matches!(terrain, Terrain::Air | Terrain::Cloud) {
            if self.topology.is_named(hero_level, "water") {
                "air bubble"
            } else if terrain == Terrain::Cloud {
                "cloud"
            } else {
                "air"
            }
        } else if self.is_pool(x, y) {
            if self.underwater() && !self.topology.is_named(hero_level, "water") {
                "bottom"
            } else {
                self.hero
                    .hallucination_liquid(&self.program, &mut self.rng, "water")
            }
        } else if self.level.is_ice(x, y) {
            "ice"
        } else if self.level.is_lava(x, y) {
            self.hero
                .hallucination_liquid(&self.program, &mut self.rng, "lava")
        } else if self.level.terrain_at(x, y) == Terrain::DrawbridgeDown {
            "bridge"
        } else if terrain == Terrain::Altar {
            "altar"
        } else if terrain == Terrain::Grave {
            "headstone"
        } else if terrain == Terrain::Fountain {
            "fountain"
        } else if self
            .level
            .stairs
            .iter()
            .any(|s| s.position == nethack_data::support::coord::Coord { x, y })
        {
            "stairs"
        } else if terrain.is_wall() || terrain == Terrain::SecretDoor {
            // The surface while passing through walls.
            "wall"
        } else if terrain == Terrain::Door {
            // Even a closed door.
            "doorway"
        } else if terrain.is_room() && !self.topology.is_named(hero_level, "earth") {
            "floor"
        } else {
            "ground"
        }
    }

    /// C: dbridge.c:is_moat()
    pub(crate) fn is_moat(&self, x: i16, y: i16) -> bool {
        if !is_on_map(x, y) {
            return false;
        }
        let terrain = self.level.terrain_at(x, y);
        !self.topology.is_named(self.hero.level, "juiblex")
            && (terrain == Terrain::Moat
                || (terrain == Terrain::DrawbridgeUp
                    && self.level.door_flags_at(x, y) & DB_UNDER == DB_MOAT))
    }

    /// C: dbridge.c:is_pool_or_lava()
    pub(crate) fn is_pool_or_lava(&self, x: i16, y: i16) -> bool {
        self.is_pool(x, y) || self.level.is_lava(x, y)
    }
}

impl Level {
    /// C: mklev.c:count_level_features()
    pub(crate) fn count_level_features(&mut self) {
        let (mut fountains, mut sinks) = (0u8, 0u8);
        for y in 0..ROWNO as i16 {
            for x in 1..COLNO as i16 {
                match self
                    .cell(Coord { x, y })
                    .expect("the loops stay on the map")
                    .terrain
                {
                    Terrain::Fountain => fountains = fountains.wrapping_add(1),
                    Terrain::Sink => sinks = sinks.wrapping_add(1),
                    _ => {}
                }
            }
        }
        self.fountain_count = fountains;
        self.sink_count = sinks;
    }

    /// The door flags (or wall information) of (`x`, `y`).
    pub(crate) fn door_flags_at(&self, x: i16, y: i16) -> u8 {
        self.cell(Coord { x, y }).map_or(0, |c| c.door_flags)
    }

    /// Whether (`x`, `y`) is ice, or a raised drawbridge over ice.
    /// C: dbridge.c:is_ice()
    pub(crate) fn is_ice(&self, x: i16, y: i16) -> bool {
        let Ok(cell) = self.cell(nethack_data::support::coord::Coord { x, y }) else {
            return false;
        };
        cell.terrain == crate::dungeon::level::Terrain::Ice
            || (cell.terrain == crate::dungeon::level::Terrain::DrawbridgeUp
                && cell.door_flags & DB_UNDER == DB_ICE)
    }

    /// C: dbridge.c:is_lava()
    pub fn is_lava(&self, x: i16, y: i16) -> bool {
        if !is_on_map(x, y) {
            return false;
        }
        let terrain = self.terrain_at(x, y);
        matches!(terrain, Terrain::LavaPool | Terrain::LavaWall)
            || (terrain == Terrain::DrawbridgeUp && self.door_flags_at(x, y) & DB_UNDER == DB_LAVA)
    }

    /// The monster at (`x`, `y`).
    /// C macro: rm.h:m_at()
    pub fn monster_at_position(&self, x: i16, y: i16) -> Option<crate::game::MonsterId> {
        if x < 0 || y < 0 || x as usize >= COLNO || y as usize >= ROWNO {
            return None;
        }
        self.monster_at[x as usize * ROWNO + y as usize]
    }

    /// The terrain at (`x`, `y`).
    pub fn terrain_at(&self, x: i16, y: i16) -> Terrain {
        self.cell(nethack_data::support::coord::Coord { x, y })
            .map_or(Terrain::Stone, |c| c.terrain)
    }

    /// Whether a creature can stand at (`x`, `y`).
    /// C: monmove.c:accessible()
    pub fn accessible(&self, x: i16, y: i16) -> bool {
        self.surface_at(x, y) >= Terrain::Door && !self.closed_door(x, y)
    }

    /// C: monmove.c:closed_door()
    pub(crate) fn closed_door(&self, x: i16, y: i16) -> bool {
        self.terrain_at(x, y) == Terrain::Door
            && self.door_flags_at(x, y) & (D_LOCKED | D_CLOSED) != 0
    }

    /// C: dbridge.c:is_waterwall()
    pub(crate) fn is_water_wall(&self, x: i16, y: i16) -> bool {
        is_on_map(x, y) && self.terrain_at(x, y) == Terrain::Water
    }

    /// C: hack.c:may_passwall()
    pub(crate) fn may_pass_wall(&self, x: i16, y: i16) -> bool {
        !(self.terrain_at(x, y) <= Terrain::DrawbridgeWall
            && self.door_flags_at(x, y) & W_NONPASSWALL != 0)
    }

    /// The C index of the first room of kind `kind`, or of any shop with
    /// `None`.
    /// C: mkroom.c:search_special()
    /// C macro: mkroom.h:ANY_SHOP
    pub(crate) fn search_special(&self, kind: Option<RoomKind>) -> Option<usize> {
        let matches = |k: RoomKind| match kind {
            Some(kind) => k == kind,
            None => k >= RoomKind::Shop,
        };
        let rooms = self.rooms.len();
        (0..rooms)
            .find(|&i| self.room_by_c_index(i).is_some_and(|r| matches(r.kind)))
            .or_else(|| {
                self.subrooms
                    .iter()
                    .position(|r| matches(r.kind))
                    .map(|i| crate::dungeon::level::SUBROOM_BASE + i)
            })
    }

    /// The stairway at (`x`, `y`), by index in `level.stairs`.
    /// C: stairs.c:stairway_at()
    /// C: stairs.c:On_stairs()
    /// C: stairs.c:On_ladder()
    pub(crate) fn stairway_at(&self, x: i16, y: i16) -> Option<usize> {
        self.stairs
            .iter()
            .position(|s| s.position == nethack_data::support::coord::Coord { x, y })
    }

    /// The terrain, or what is under a raised drawbridge.
    /// C macro: rm.h:SURFACE_AT()
    /// C: dbridge.c:db_under_typ()
    pub(crate) fn surface_at(&self, x: i16, y: i16) -> Terrain {
        let terrain = self.terrain_at(x, y);
        if terrain != Terrain::DrawbridgeUp {
            return terrain;
        }
        match self.door_flags_at(x, y) & DB_UNDER {
            DB_ICE => Terrain::Ice,
            DB_LAVA => Terrain::LavaPool,
            DB_MOAT => Terrain::Moat,
            _ => Terrain::Stone,
        }
    }
}

/// Kept in a wall's flags.
/// C: W_NONDIGGABLE, W_NONPASSWALL
pub(crate) const W_NONDIGGABLE: u8 = 0x08;
pub(crate) const W_NONPASSWALL: u8 = 0x10;

impl Level {
    /// `which` if (`x`, `y`) means an unfinished exterior (rock, a
    /// corridor, off the map), otherwise 0.
    /// C: display.c:check_pos()
    fn check_position(&self, x: i16, y: i16, which: u8) -> u8 {
        if !crate::dungeon::level::is_on_map(x, y) {
            return which;
        }
        let terrain = self
            .cell(Coord { x, y })
            .expect("is_on_map() was checked above")
            .terrain;
        if terrain <= Terrain::DrawbridgeWall
            || matches!(
                terrain,
                Terrain::Corridor | Terrain::SecretCorridor | Terrain::SecretDoor
            )
        {
            which
        } else {
            0
        }
    }

    /// C: display.c:more_than_one()
    fn more_than_one(a: u8, b: u8, c: u8) -> bool {
        (a != 0 && (b | c) != 0) || (b != 0 && (a | c) != 0) || (c != 0 && (a | b) != 0)
    }

    /// C: display.c:set_twall()
    fn set_t_wall(&self, p1: (i16, i16), p2: (i16, i16), p3: (i16, i16)) -> u8 {
        let is_1 = self.check_position(p1.0, p1.1, 1); // WM_T_LONG
        let is_2 = self.check_position(p2.0, p2.1, 2); // WM_T_BL
        let is_3 = self.check_position(p3.0, p3.1, 3); // WM_T_BR
        if Self::more_than_one(is_1, is_2, is_3) {
            0
        } else {
            is_1 + is_2 + is_3
        }
    }

    /// C: display.c:set_wall()
    fn set_wall(&self, x: i16, y: i16, horizontal: bool) -> u8 {
        let (is_1, is_2) = if horizontal {
            (
                self.check_position(x, y - 1, 1),
                self.check_position(x, y + 1, 2),
            )
        } else {
            (
                self.check_position(x - 1, y, 1),
                self.check_position(x + 1, y, 2),
            )
        };
        if Self::more_than_one(is_1, is_2, 0) {
            0
        } else {
            is_1 + is_2
        }
    }

    /// The mode of a corner; `p4` is the inner position.
    /// C: display.c:set_corn()
    fn set_corner(&self, p1: (i16, i16), p2: (i16, i16), p3: (i16, i16), p4: (i16, i16)) -> u8 {
        use crate::display::{WM_C_INNER, WM_C_OUTER};
        let is_1 = self.check_position(p1.0, p1.1, 1);
        let is_2 = self.check_position(p2.0, p2.1, 1);
        let is_3 = self.check_position(p3.0, p3.1, 1);
        let is_4 = self.check_position(p4.0, p4.1, 1);
        if is_4 != 0 {
            WM_C_INNER
        } else if is_1 != 0 && is_2 != 0 && is_3 != 0 {
            WM_C_OUTER
        } else {
            // Finished walls on all sides.
            0
        }
    }

    /// C: display.c:set_crosswall()
    fn set_cross_wall(&self, x: i16, y: i16) -> u8 {
        let is_1 = self.check_position(x - 1, y - 1, 1);
        let is_2 = self.check_position(x + 1, y - 1, 1);
        let is_3 = self.check_position(x + 1, y + 1, 1);
        let is_4 = self.check_position(x - 1, y + 1, 1);
        let wall_mode = is_1 + is_2 + is_3 + is_4;
        if wall_mode > 1 {
            if is_1 != 0 && is_3 != 0 && is_2 + is_4 == 0 {
                5 // WM_X_TLBR
            } else if is_2 != 0 && is_4 != 0 && is_1 + is_3 == 0 {
                6 // WM_X_BLTR
            } else {
                0
            }
        } else if is_1 != 0 {
            1 // WM_X_TL
        } else if is_2 != 0 {
            2 // WM_X_TR
        } else if is_3 != 0 {
            4 // WM_X_BR
        } else if is_4 != 0 {
            3 // WM_X_BL
        } else {
            0
        }
    }

    /// Sets the display mode of the wall at (`x`, `y`): which of its sides
    /// face unfinished rock.
    /// C: display.c:xy_set_wall_state()
    pub(crate) fn set_wall_state_at(&mut self, x: i16, y: i16) {
        let cell = *self
            .cell(Coord { x, y })
            .expect("callers pass a position on the map, as C indexes levl[x][y] unchecked");
        let wall_mode = match cell.terrain {
            Terrain::SecretDoor => self.set_wall(x, y, cell.horizontal),
            Terrain::VerticalWall => self.set_wall(x, y, false),
            Terrain::HorizontalWall => self.set_wall(x, y, true),
            Terrain::TDownWall => self.set_t_wall((x, y - 1), (x - 1, y + 1), (x + 1, y + 1)),
            Terrain::TUpWall => self.set_t_wall((x, y + 1), (x + 1, y - 1), (x - 1, y - 1)),
            Terrain::TLeftWall => self.set_t_wall((x + 1, y), (x - 1, y - 1), (x - 1, y + 1)),
            Terrain::TRightWall => self.set_t_wall((x - 1, y), (x + 1, y + 1), (x + 1, y - 1)),
            Terrain::TopLeftCorner => {
                self.set_corner((x - 1, y - 1), (x, y - 1), (x - 1, y), (x + 1, y + 1))
            }
            Terrain::TopRightCorner => {
                self.set_corner((x, y - 1), (x + 1, y - 1), (x + 1, y), (x - 1, y + 1))
            }
            Terrain::BottomLeftCorner => {
                self.set_corner((x, y + 1), (x - 1, y + 1), (x - 1, y), (x + 1, y - 1))
            }
            Terrain::BottomRightCorner => {
                self.set_corner((x + 1, y), (x + 1, y + 1), (x, y + 1), (x - 1, y - 1))
            }
            Terrain::CrossWall => self.set_cross_wall(x, y),
            _ => return,
        };
        let cell = self
            .cell_mut(Coord { x, y })
            .expect("read at the same position above");
        cell.door_flags = (cell.door_flags & !0x07) | wall_mode;
    }

    /// C: display.c:set_wall_state()
    pub(crate) fn set_wall_state(&mut self) {
        for x in 0..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                self.set_wall_state_at(x, y);
            }
        }
    }

    /// The edges of what is not solid rock: (left, top, right, bottom).
    /// C: mkmaze.c:get_level_extends()
    pub(crate) fn extents(&self) -> (i16, i16, i16, i16) {
        let terrain = |x: i16, y: i16| {
            self.cell(Coord { x, y })
                .map_or(Terrain::Stone, |cell| cell.terrain)
        };
        let margin = |non_wall: bool| if non_wall || !self.is_maze { 2 } else { 1 };
        let scan_column = |x: i16| {
            let (mut found, mut non_wall) = (false, false);
            for y in 0..ROWNO as i16 {
                let t = terrain(x, y);
                if t != Terrain::Stone {
                    found = true;
                    if !t.is_wall() {
                        non_wall = true;
                    }
                }
            }
            (found, non_wall)
        };
        let mut min_x = 0;
        let mut non_wall;
        loop {
            let (found, wall_count) = scan_column(min_x);
            min_x += 1;
            if found || min_x > COLNO as i16 {
                non_wall = wall_count;
                break;
            }
        }
        let min_x = (min_x - margin(non_wall)).max(0);
        let mut max_x = COLNO as i16 - 1;
        loop {
            let (found, wall_count) = scan_column(max_x);
            max_x -= 1;
            if found || max_x < 0 {
                non_wall = wall_count;
                break;
            }
        }
        let max_x = (max_x + margin(non_wall)).min(COLNO as i16 - 1);
        let scan_row = |y: i16| {
            let (mut found, mut non_wall) = (false, false);
            for x in min_x..=max_x {
                let t = terrain(x, y);
                if t != Terrain::Stone {
                    found = true;
                    if !t.is_wall() {
                        non_wall = true;
                    }
                }
            }
            (found, non_wall)
        };
        let mut min_y = 0;
        loop {
            let (found, wall_count) = scan_row(min_y);
            min_y += 1;
            if found || min_y > ROWNO as i16 {
                non_wall = wall_count;
                break;
            }
        }
        let min_y = min_y - margin(non_wall);
        let mut max_y = ROWNO as i16 - 1;
        loop {
            let (found, wall_count) = scan_row(max_y);
            max_y -= 1;
            if found || max_y < 0 {
                non_wall = wall_count;
                break;
            }
        }
        let max_y = max_y + margin(non_wall);
        (min_x, min_y, max_x, max_y)
    }

    /// The C room numbers of the rooms (of kind `kind_wanted`, or any; any
    /// shop for `Shop`) that (`x`, `y`) is in or on the wall of, in C's
    /// order.
    /// C: hack.c:in_rooms()
    pub(crate) fn in_rooms(&self, x: i16, y: i16, kind_wanted: Option<RoomKind>) -> Vec<u8> {
        const SHARED: u8 = 1;
        const SHARED_PLUS: u8 = 2;
        let wanted_type = |room_number: u8| match kind_wanted {
            None => true,
            Some(wanted) => self
                .room_by_c_index(usize::from(room_number - ROOM_OFFSET))
                .is_some_and(|room| {
                    room.kind == wanted || (wanted == RoomKind::Shop && room.kind > RoomKind::Shop)
                }),
        };
        let room_letter = |x: i16, y: i16| self.cell(Coord { x, y }).map_or(0, |cell| cell.room_no);
        let mut found = Vec::new();
        let step = match room_letter(x, y) {
            0 => return found,
            SHARED => 2,
            SHARED_PLUS => 1,
            room_number => {
                if wanted_type(room_number) {
                    found.push(room_number);
                }
                return found;
            }
        };
        let (mut min_x, mut max_x) = (x - 1, x + 1);
        if x < 1 {
            min_x += step;
        } else if x >= crate::dungeon::level::COLNO as i16 {
            max_x -= step;
        }
        let mut min_y = y - 1;
        let mut max_y_offset = 2;
        if min_y < 0 {
            min_y += step;
            max_y_offset -= step;
        } else if min_y + max_y_offset >= crate::dungeon::level::ROWNO as i16 {
            max_y_offset -= step;
        }
        let mut x = min_x;
        while x <= max_x {
            let mut y = 0;
            while y <= max_y_offset {
                let room_number = room_letter(x, min_y + y);
                // C builds its list backwards in a buffer and returns its
                // start, so the last room found comes first.
                if room_number >= ROOM_OFFSET
                    && !found.contains(&room_number)
                    && wanted_type(room_number)
                {
                    found.insert(0, room_number);
                }
                y += step;
            }
            x += step;
        }
        found
    }
}

/// Inside the map (column 0 is not used).
/// C: cmd.c:isok()
pub fn is_on_map(x: i16, y: i16) -> bool {
    x >= 1 && (x as usize) < COLNO && y >= 0 && (y as usize) < ROWNO
}

impl DungeonTopology {
    /// C: dungeon.c:has_ceiling()
    pub(crate) fn has_ceiling(&self, level: crate::dungeon::LevelAddress) -> bool {
        !(self.in_endgame(level) && !self.is_named(level, "earth"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C: mkmaze.c:fix_wall_spines()
    #[test]
    #[should_panic(expected = "wall_extends: bad bounds (78,19) to (80,20)")]
    fn wall_spines_outside_the_map_end_the_game_as_in_c() {
        Level::default().fix_wall_spines(78, 19, COLNO as i16, 20);
    }

    #[test]
    fn terrain_values_match_c() {
        // Values from `enum levl_typ_types` in the pinned rm.h.
        let expected = [
            (Terrain::Stone, 0),
            (Terrain::VerticalWall, 1),
            (Terrain::HorizontalWall, 2),
            (Terrain::TopLeftCorner, 3),
            (Terrain::TopRightCorner, 4),
            (Terrain::BottomLeftCorner, 5),
            (Terrain::BottomRightCorner, 6),
            (Terrain::CrossWall, 7),
            (Terrain::TUpWall, 8),
            (Terrain::TDownWall, 9),
            (Terrain::TLeftWall, 10),
            (Terrain::TRightWall, 11),
            (Terrain::DrawbridgeWall, 12),
            (Terrain::Tree, 13),
            (Terrain::SecretDoor, 14),
            (Terrain::SecretCorridor, 15),
            (Terrain::Pool, 16),
            (Terrain::Moat, 17),
            (Terrain::Water, 18),
            (Terrain::DrawbridgeUp, 19),
            (Terrain::LavaPool, 20),
            (Terrain::LavaWall, 21),
            (Terrain::IronBars, 22),
            (Terrain::Door, 23),
            (Terrain::Corridor, 24),
            (Terrain::Room, 25),
            (Terrain::Stairs, 26),
            (Terrain::Ladder, 27),
            (Terrain::Fountain, 28),
            (Terrain::Throne, 29),
            (Terrain::Sink, 30),
            (Terrain::Grave, 31),
            (Terrain::Altar, 32),
            (Terrain::Ice, 33),
            (Terrain::DrawbridgeDown, 34),
            (Terrain::Air, 35),
            (Terrain::Cloud, 36),
        ];
        for (terrain, value) in expected {
            assert_eq!(terrain as u8, value, "{terrain:?}");
            assert_eq!(Terrain::from_c(value), Some(terrain));
        }
        assert_eq!(Terrain::from_c(expected.len() as u8), None);
    }

    #[test]
    fn wall_predicates_match_c() {
        for wall in [
            Terrain::VerticalWall,
            Terrain::TopLeftCorner,
            Terrain::BottomRightCorner,
            Terrain::CrossWall,
            Terrain::TRightWall,
            Terrain::DrawbridgeWall,
        ] {
            assert!(wall.is_wall(), "{wall:?} is IS_WALL");
            assert!(wall.is_obstructed(), "{wall:?} is IS_OBSTRUCTED");
        }
        assert!(!Terrain::Stone.is_wall());
        assert!(!Terrain::Tree.is_wall());

        for obstructed in [
            Terrain::Stone,
            Terrain::Tree,
            Terrain::SecretDoor,
            Terrain::SecretCorridor,
        ] {
            assert!(obstructed.is_obstructed(), "{obstructed:?}");
        }
        for open in [
            Terrain::Pool,
            Terrain::Door,
            Terrain::Corridor,
            Terrain::Room,
        ] {
            assert!(!open.is_obstructed(), "{open:?}");
        }
    }

    #[test]
    fn terrain_predicates_hold_for_every_byte() {
        for value in 0..=u8::MAX {
            let terrain = Terrain::from_c(value);
            assert_eq!(terrain.is_some(), value <= Terrain::Cloud as u8, "{value}");
            if let Some(terrain) = terrain {
                assert_eq!(terrain as u8, value);
                // rm.h: IS_WALL is STONE < typ <= DBWALL; IS_OBSTRUCTED is typ < POOL.
                assert_eq!(terrain.is_wall(), (1..=12).contains(&value), "{terrain:?}");
                assert_eq!(terrain.is_obstructed(), value < 16, "{terrain:?}");
            }
        }
    }

    /// rm.h's IS_ROOM(), IS_POOL() and IS_FURNITURE(): room is ROOM and
    /// everything after it, pools run from POOL to DRAWBRIDGE_UP, and
    /// furniture from STAIRS to ALTAR.
    #[test]
    fn room_pool_and_furniture_kinds_match_c() {
        for value in 0..=36u8 {
            let terrain = Terrain::from_c(value).expect("every value to CLOUD is a terrain");
            assert_eq!(terrain.is_room(), value >= 25, "{terrain:?}");
            assert_eq!(
                terrain.is_pool_type(),
                (16..=19).contains(&value),
                "{terrain:?}"
            );
            assert_eq!(
                terrain.is_furniture(),
                (26..=32).contains(&value),
                "{terrain:?}"
            );
        }
    }

    /// C's SURFACE_AT() in rm.h with db_under_typ() in dbridge.c, and
    /// accessible() and closed_door() in monmove.c: a raised drawbridge
    /// stands for what is under it (DB_FLOOR counts as stone), and a
    /// creature can stand on a door or anything after it unless the door is
    /// closed or locked.
    #[test]
    fn what_is_under_a_drawbridge_decides_whether_one_can_stand_there() {
        let at = Coord { x: 10, y: 5 };
        let cases = [
            (Terrain::DrawbridgeUp, DB_MOAT, Terrain::Moat, false),
            (Terrain::DrawbridgeUp, DB_ICE | 3, Terrain::Ice, true),
            (Terrain::DrawbridgeUp, DB_LAVA | 1, Terrain::LavaPool, false),
            (Terrain::DrawbridgeUp, 16, Terrain::Stone, false), // DB_FLOOR
            (
                Terrain::DrawbridgeDown,
                DB_ICE,
                Terrain::DrawbridgeDown,
                true,
            ),
            (Terrain::Room, 0, Terrain::Room, true),
            (Terrain::Corridor, 0, Terrain::Corridor, true),
            (Terrain::IronBars, 0, Terrain::IronBars, false),
            (Terrain::Door, D_ISOPEN, Terrain::Door, true),
            (Terrain::Door, D_BROKEN, Terrain::Door, true),
            (Terrain::Door, D_CLOSED, Terrain::Door, false),
            (Terrain::Door, D_LOCKED, Terrain::Door, false),
            (Terrain::Tree, 0, Terrain::Tree, false),
        ];
        for (terrain, flags, surface, accessible) in cases {
            let mut level = Level::default();
            let cell = level.cell_mut(at).expect("on the map");
            cell.terrain = terrain;
            cell.door_flags = flags;
            assert_eq!(
                level.surface_at(at.x, at.y),
                surface,
                "{terrain:?} {flags:#x}"
            );
            assert_eq!(
                level.accessible(at.x, at.y),
                accessible,
                "{terrain:?} {flags:#x}"
            );
        }
    }

    /// C's is_ice() and is_lava() in dbridge.c: ice, lava and lava walls,
    /// and a raised drawbridge over either; nothing off the map.
    #[test]
    fn ice_and_lava_include_what_lies_under_a_drawbridge() {
        let at = Coord { x: 10, y: 5 };
        let cases = [
            (Terrain::Ice, 0, true, false),
            (Terrain::LavaPool, 0, false, true),
            (Terrain::LavaWall, 0, false, true),
            (Terrain::DrawbridgeUp, DB_ICE, true, false),
            (Terrain::DrawbridgeUp, DB_LAVA | 2, false, true),
            (Terrain::DrawbridgeUp, DB_MOAT, false, false),
            (Terrain::DrawbridgeDown, DB_LAVA, false, false),
            (Terrain::Pool, 0, false, false),
        ];
        for (terrain, flags, ice, lava) in cases {
            let mut level = Level::default();
            let cell = level.cell_mut(at).expect("on the map");
            cell.terrain = terrain;
            cell.door_flags = flags;
            assert_eq!(level.is_ice(at.x, at.y), ice, "{terrain:?} {flags:#x}");
            assert_eq!(level.is_lava(at.x, at.y), lava, "{terrain:?} {flags:#x}");
        }
        let level = Level::default();
        assert!(!level.is_lava(COLNO as i16, 5));
        assert!(!level.is_ice(-1, 5));
    }

    /// C's may_passwall() in hack.c: stone and walls up to the drawbridge
    /// wall (IS_STWALL) refuse a phasing creature only when they carry
    /// W_NONPASSWALL; anything else lets it pass whatever its flags.
    #[test]
    fn only_marked_stone_and_walls_stop_passing_through_walls() {
        let at = Coord { x: 10, y: 5 };
        let cases = [
            (Terrain::Stone, W_NONPASSWALL, false),
            (Terrain::Stone, 0, true),
            (Terrain::VerticalWall, W_NONPASSWALL | W_NONDIGGABLE, false),
            (Terrain::VerticalWall, W_NONDIGGABLE, true),
            (Terrain::DrawbridgeWall, W_NONPASSWALL, false),
            (Terrain::Tree, W_NONPASSWALL, true),
            (Terrain::Room, W_NONPASSWALL, true),
        ];
        for (terrain, flags, passes) in cases {
            let mut level = Level::default();
            let cell = level.cell_mut(at).expect("on the map");
            cell.terrain = terrain;
            cell.door_flags = flags;
            assert_eq!(
                level.may_pass_wall(at.x, at.y),
                passes,
                "{terrain:?} {flags:#x}"
            );
        }
    }

    /// C's search_special() in mkroom.c: the first room of the kind, rooms
    /// before subrooms; ANY_SHOP takes any kind from SHOPBASE on.
    #[test]
    fn special_rooms_are_found_rooms_first() {
        let mut level = Level::default();
        let room = |kind: RoomKind| Room {
            kind,
            ..Room::ordinary(2, 4, 2, 4)
        };
        level.rooms = vec![
            room(RoomKind::Ordinary),
            room(RoomKind::Zoo),
            room(RoomKind::ArmorShop),
            room(RoomKind::Zoo),
        ];
        level.subrooms = vec![room(RoomKind::Temple), room(RoomKind::Shop)];
        let cases = [
            (Some(RoomKind::Zoo), Some(1)),
            (None, Some(2)),
            (Some(RoomKind::Shop), Some(SUBROOM_BASE + 1)),
            (Some(RoomKind::Temple), Some(SUBROOM_BASE)),
            (Some(RoomKind::Morgue), None),
            (Some(RoomKind::Ordinary), Some(0)),
        ];
        for (kind, index) in cases {
            assert_eq!(level.search_special(kind), index, "{kind:?}");
        }
    }

    /// C's xy_set_wall_state() in display.c, with check_pos(), set_wall(),
    /// set_twall(), set_corn() and set_crosswall(): a wall's mode names the
    /// one side that faces stone, walls, a corridor or a secret door or
    /// corridor (not a tree), or is 0 when more than one does; a corner's
    /// inner side wins over its outer ones. Other bits of the wall's flags
    /// stay.
    #[test]
    fn wall_modes_name_the_side_that_faces_rock() {
        use Terrain::*;
        let (x, y) = (10, 5);
        let mode = |wall: Terrain, horizontal: bool, rock: &[(i16, i16, Terrain)]| {
            let mut level = Level::default();
            for column in x - 2..=x + 2 {
                for row in y - 2..=y + 2 {
                    level
                        .cell_mut(Coord { x: column, y: row })
                        .expect("on the map")
                        .terrain = Room;
                }
            }
            for &(dx, dy, terrain) in rock {
                level
                    .cell_mut(Coord {
                        x: x + dx,
                        y: y + dy,
                    })
                    .expect("on the map")
                    .terrain = terrain;
            }
            let cell = level.cell_mut(Coord { x, y }).expect("on the map");
            cell.terrain = wall;
            cell.horizontal = horizontal;
            cell.door_flags = W_NONDIGGABLE | W_NONPASSWALL | 0x07;
            level.set_wall_state_at(x, y);
            let flags = level.door_flags_at(x, y);
            assert_eq!(flags & 0x18, 0x18, "{wall:?} keeps its other flags");
            flags & 0x07
        };
        // The squares around the wall that are rock, as (dx, dy, terrain).
        type Rock = &'static [(i16, i16, Terrain)];
        let cases: [(Terrain, bool, Rock, u8); 38] = [
            (VerticalWall, false, &[], 0),
            (VerticalWall, false, &[(-1, 0, Stone)], 1),
            (VerticalWall, false, &[(1, 0, Corridor)], 2),
            (VerticalWall, false, &[(-1, 0, Stone), (1, 0, Stone)], 0),
            (VerticalWall, false, &[(-1, 0, Tree)], 0),
            (HorizontalWall, false, &[(0, -1, HorizontalWall)], 1),
            (HorizontalWall, false, &[(0, 1, SecretCorridor)], 2),
            (SecretDoor, true, &[(0, -1, Stone)], 1),
            (SecretDoor, false, &[(1, 0, SecretDoor)], 2),
            (SecretDoor, false, &[(0, -1, Stone)], 0),
            (TDownWall, false, &[(0, -1, Stone)], 1),
            (TDownWall, false, &[(-1, 1, Stone)], 2),
            (TDownWall, false, &[(1, 1, Stone)], 3),
            (TDownWall, false, &[(-1, 1, Stone), (1, 1, Stone)], 0),
            (TUpWall, false, &[(0, 1, Stone)], 1),
            (TUpWall, false, &[(1, -1, Stone)], 2),
            (TUpWall, false, &[(-1, -1, Stone)], 3),
            (TLeftWall, false, &[(1, 0, Stone)], 1),
            (TLeftWall, false, &[(-1, -1, Stone)], 2),
            (TRightWall, false, &[(-1, 0, Stone)], 1),
            (TRightWall, false, &[(1, -1, Stone)], 3),
            (
                TopLeftCorner,
                false,
                &[(-1, -1, Stone), (0, -1, Stone), (-1, 0, Stone)],
                1,
            ),
            (TopLeftCorner, false, &[(-1, -1, Stone), (0, -1, Stone)], 0),
            (
                TopLeftCorner,
                false,
                &[
                    (-1, -1, Stone),
                    (0, -1, Stone),
                    (-1, 0, Stone),
                    (1, 1, Stone),
                ],
                2,
            ),
            (TopRightCorner, false, &[(-1, 1, Stone)], 2),
            (
                BottomLeftCorner,
                false,
                &[(0, 1, Stone), (-1, 1, Stone), (-1, 0, Stone)],
                1,
            ),
            (BottomRightCorner, false, &[(-1, -1, Stone)], 2),
            (
                BottomRightCorner,
                false,
                &[(1, 0, Stone), (1, 1, Stone), (0, 1, Stone)],
                1,
            ),
            (CrossWall, false, &[], 0),
            (CrossWall, false, &[(-1, -1, Stone)], 1),
            (CrossWall, false, &[(1, -1, Stone)], 2),
            (CrossWall, false, &[(1, 1, Stone)], 4),
            (CrossWall, false, &[(-1, 1, Stone)], 3),
            (CrossWall, false, &[(-1, -1, Stone), (1, 1, Stone)], 5),
            (CrossWall, false, &[(1, -1, Stone), (-1, 1, Stone)], 6),
            (CrossWall, false, &[(-1, -1, Stone), (1, -1, Stone)], 0),
            (
                CrossWall,
                false,
                &[(-1, -1, Stone), (1, 1, Stone), (1, -1, Stone)],
                0,
            ),
            (CrossWall, false, &[(0, -1, Stone), (-1, 0, Stone)], 0),
        ];
        for (wall, horizontal, rock, expected) in cases {
            assert_eq!(mode(wall, horizontal, rock), expected, "{wall:?} {rock:?}");
        }
        // Off the map counts as rock: column 0 is not on it.
        let mut level = Level::default();
        for column in 1..=3 {
            level
                .cell_mut(Coord { x: column, y: 5 })
                .expect("on the map")
                .terrain = Room;
        }
        level
            .cell_mut(Coord { x: 1, y: 5 })
            .expect("on the map")
            .terrain = VerticalWall;
        level.set_wall_state_at(1, 5);
        assert_eq!(level.door_flags_at(1, 5) & 0x07, 1);
        // Anything not a wall keeps its flags.
        let mut level = Level::default();
        let cell = level.cell_mut(Coord { x, y }).expect("on the map");
        cell.terrain = Door;
        cell.door_flags = D_LOCKED;
        level.set_wall_state_at(x, y);
        assert_eq!(level.door_flags_at(x, y), D_LOCKED);
    }

    proptest::proptest! {
        #![proptest_config(crate::proptest_config())]

        /// somexy() and somexyspace() pick a spot inside the room.
        #[test]
        fn random_room_spots_are_inside_the_room(
            low_x in 1_i16..70,
            low_y in 1_i16..15,
            width in 0_i16..8,
            height in 0_i16..4,
            seed in proptest::prelude::any::<u64>(),
        ) {
            let mut level = Level::default();
            level.add_room(Room::ordinary(low_x, low_x + width, low_y, low_y + height));
            let inside = |p: Coord| {
                (low_x..=low_x + width).contains(&p.x) && (low_y..=low_y + height).contains(&p.y)
            };
            let mut rng = GameRng::new(seed, 0);
            let spot = level.random_room_spot_by_index(0, &mut rng).expect("an ordinary room always has a spot");
            proptest::prop_assert!(inside(spot), "{spot:?}");
            if let Some(spot) = level.random_room_free_spot_by_index(0, &mut rng) {
                proptest::prop_assert!(inside(spot), "{spot:?}");
            }
        }
    }

    /// A 10x10 room that is all wall except (5, 5), with one subroom
    /// elsewhere so `random_room_spot` takes its subroom-avoiding path.
    fn walled_room_with_subroom() -> Level {
        let mut level = Level::default();
        level.add_room(Room::ordinary(1, 10, 1, 10));
        for x in 1..=10 {
            for y in 1..=10 {
                if (x, y) != (5, 5) {
                    level.cell_mut(Coord { x, y }).expect("room cell").terrain =
                        Terrain::VerticalWall;
                }
            }
        }
        level.subrooms.push(Room::ordinary(30, 32, 10, 12));
        level.rooms[0].subrooms.push(0);
        level
    }

    /// Asserts that `rng` has consumed exactly `calls` core RNG values.
    fn assert_rng_calls(seed: u64, mut rng: GameRng, calls: usize) {
        let mut expected = GameRng::new(seed, 0);
        for _ in 0..calls {
            expected.below(2);
        }
        assert_eq!(rng.below(1_000_000), expected.below(1_000_000));
    }

    #[test]
    fn random_position_rejects_a_spot_found_on_the_hundredth_try() {
        // C somexy() tests `try_cnt >= 100` after its loop, so a spot found
        // on the 100th and last try still reports failure.
        const SEED: u64 = 1113;
        let mut trial = GameRng::new(SEED, 0);
        let first_hit = (1..=100).find(|_| (trial.range(10, 1), trial.range(10, 1)) == (5, 5));
        assert_eq!(
            first_hit,
            Some(100),
            "seed must first hit (5, 5) on try 100"
        );

        let mut level = walled_room_with_subroom();
        assert_eq!(
            level.random_room_spot_by_index(0, &mut GameRng::new(SEED, 0)),
            None
        );
    }

    #[test]
    fn random_free_position_retries_101_times_like_c() {
        // C loops `do { ... } while (trycnt++ < 100 && !okay)`, which is up
        // to 101 somexy() calls, and keeps going when somexy() fails. Each
        // failing somexy() here makes 100 tries of two RNG calls each.
        const SEED: u64 = 7;
        let mut level = walled_room_with_subroom();
        level
            .cell_mut(Coord { x: 5, y: 5 })
            .expect("room cell")
            .terrain = Terrain::VerticalWall;
        let mut rng = GameRng::new(SEED, 0);

        assert_eq!(level.random_room_free_spot_by_index(0, &mut rng), None);
        assert_rng_calls(SEED, rng, 101 * 100 * 2);
    }
}

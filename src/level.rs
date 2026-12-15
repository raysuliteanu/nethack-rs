//! Active-level terrain, rooms, and stair placement.

use crate::Coordxy;
use crate::dungeon::LevelAddress;
use crate::game::{MonsterId, ObjectId};
use crate::rng::GameRng;

pub const COLNO: usize = 80;
pub const ROWNO: usize = 21;
/// C `ROOMOFFSET`: `roomno - ROOM_OFFSET` is the room's index in C `svr.rooms`.
pub(crate) const ROOM_OFFSET: u8 = 3;
/// C `LA_UP` and `LA_DOWN`: a stairway's direction, which C stores in the
/// location's flags (`rm.ladder`, the same bits as `rm.door_flags`).
pub(crate) const LA_UP: u8 = 1;
pub(crate) const LA_DOWN: u8 = 2;
/// C `MAXNROFROOMS`.
pub(crate) const MAX_ROOMS: usize = 40;
/// C `gs.subrooms` points at `svr.rooms[MAXNROFROOMS + 1]`, so subroom `i`
/// has C room index `SUBROOM_BASE + i`.
pub const SUBROOM_BASE: usize = MAX_ROOMS + 1;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Coord {
    pub x: Coordxy,
    pub y: Coordxy,
}

/// Location types; the original C type is `enum levl_typ_types` in `rm.h`.
///
/// Discriminants are the exact C values: upstream predicates compare them
/// with `<`/`>=`, and saves and oracle dumps store them numerically. The
/// derived ordering follows the discriminants.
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
    /// C `IS_ROOM()`: floor, stairs, furniture and beyond.
    pub fn is_room(self) -> bool {
        self >= Self::Room
    }

    /// C `IS_POOL()` on a location type: pool, moat, water or a raised
    /// drawbridge's water.
    pub fn is_pool_type(self) -> bool {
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

    /// C `IS_WALL`: every wall shape, corner and T-wall, but not stone.
    pub fn is_wall(self) -> bool {
        self != Self::Stone && self <= Self::DrawbridgeWall
    }

    /// C `IS_OBSTRUCTED`: everything ordered before `POOL`, which includes
    /// trees, secret doors and secret corridors.
    pub fn is_obstructed(self) -> bool {
        self < Self::Pool
    }

    /// C `IS_FURNITURE()`: stairs, ladders, fountains, thrones, sinks,
    /// graves and altars.
    pub fn is_furniture(self) -> bool {
        (Self::Stairs..=Self::Altar).contains(&self)
    }
}

/// A map location; the original C type is `struct rm`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cell {
    pub terrain: Terrain,
    /// C stores this in a 6-bit bitfield, so values of 64 and above wrap.
    pub room_no: u8,
    pub edge: bool,
    pub horizontal: bool,
    pub lit: bool,
    /// C: doormask
    pub door_flags: u8,
    /// C `candig`, also `arboreal_sdoor`: a secret door in a garden that
    /// looks like a tree.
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

/// A room's special type, in C value order; the original C type is
/// `enum roomtype_types`. Every type from `Shop` (C `SHOPBASE`) on is a shop.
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

    /// The name level scripts use for this type (C `room_types[]`).
    /// C: sp_lev.c:get_mkroom_name()
    pub fn name(self) -> &'static std::ffi::CStr {
        ROOM_TYPE_NAMES
            .iter()
            .find(|(_, kind)| *kind == self)
            .map(|(name, _)| *name)
            .expect("every room type has a name")
    }

    /// The room type a level script names, ignoring case.
    /// C: sp_lev.c:get_table_roomtype_opt()
    pub fn from_name(name: &[u8]) -> Option<Self> {
        ROOM_TYPE_NAMES
            .iter()
            .find(|(candidate, _)| {
                crate::util::compare_ignore_case(candidate.to_bytes(), name) == 0
            })
            .map(|&(_, kind)| kind)
    }
}

/// C `room_types[]` in `sp_lev.c`, in its order.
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
pub enum RoomRef {
    Room(usize),
    Subroom(usize),
}

/// C `struct exclusion_zone`: an area a level script keeps teleports or
/// monster generation out of. C saves it field by field
/// (`save_exclusions()`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExclusionZone {
    /// One of the `LR_*` level region types.
    /// C: zonetype
    pub zone_type: i16,
    /// C: lx
    pub low_x: Coordxy,
    /// C: ly
    pub low_y: Coordxy,
    /// C: hx
    pub high_x: Coordxy,
    /// C: hy
    pub high_y: Coordxy,
}

/// Rectangular room data corresponding to C `struct mkroom`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Room {
    /// C: lx
    pub low_x: Coordxy,
    /// C: hx
    pub high_x: Coordxy,
    /// C: ly
    pub low_y: Coordxy,
    /// C: hy
    pub high_y: Coordxy,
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
    pub room_index: usize,
    /// C: rlit
    pub lit: bool,
    /// C: doorct
    pub door_count: usize,
    /// C: fdoor
    pub first_door: usize,
    /// C `sbrooms`: indices into [`Level::subrooms`].
    pub subrooms: Vec<usize>,
}

impl Room {
    pub fn ordinary(lx: Coordxy, hx: Coordxy, ly: Coordxy, hy: Coordxy) -> Self {
        Self {
            low_x: lx,
            high_x: hx,
            low_y: ly,
            high_y: hy,
            kind: RoomKind::Ordinary,
            original_kind: RoomKind::Ordinary,
            fill: 0,
            needs_joining: true,
            irregular: false,
            room_index: 0,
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

/// A stairway; the original C type is `stairway`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Stairway {
    pub position: Coord,
    pub destination: LevelAddress,
    pub up: bool,
    pub is_ladder: bool,
    pub traversed: bool,
}

/// C `MAX_BMASK`: the most rows a bubble has.
pub const MAX_BMASK: usize = 4;

/// A bubble of air in the Plane of Water, or a cloud in the Plane of
/// Air; the original C type is `struct bubble`. Bubbles hold nothing
/// while a level is made, so C's `cons` has no counterpart yet.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Bubble {
    /// The upper left corner.
    pub x: i16,
    pub y: i16,
    /// The general direction it moves in.
    pub dx: i8,
    pub dy: i8,
    /// Its width, height, then a bit mask for each row.
    /// C: bm
    pub bitmap: [u8; MAX_BMASK + 2],
}

/// Damage a shopkeeper will repair; the original C type is
/// `struct damage`.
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
    pub kind: ObjectKind,
    pub position: Coord,
}

/// Object types needed by corridor generation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObjectKind {
    Boulder,
}

/// What the hero remembers of one map position: the display fields of C
/// `struct rm`, and C `svl.lastseentyp[x][y]`.
///
/// In the context of porting vision and display, facing C's `struct rm`
/// that mixes real terrain with what the hero remembers of it, we decided
/// for a separate per-level memory grid beside `Level::cells` and
/// neglected adding the fields to `Cell`, to keep terrain and presentation
/// apart (upstream-architecture §13.10), accepting that the save codec
/// (Phase 10) must merge the two back into C's `struct rm` layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MapMemory {
    /// C `glyph`: what the hero remembers seeing there.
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
    /// A new level's memory: unexplored (C `zerorm` in `mklev.c`).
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
    pub(crate) rects: crate::room_generation::RectList,
    pub rooms: Vec<Room>,
    /// C `gv.vault_x`, `gv.vault_y`: the room-sized hole reserved by
    /// `makerooms()` for a vault, before `generate_level()` fills it.
    pub vault_position: Option<Coord>,
    /// C `gs.subrooms`: every subroom on the level, in creation order.
    pub subrooms: Vec<Room>,
    pub stairs: Vec<Stairway>,
    /// C `gf.ftrap`, in newest-first `ntrap` order.
    pub traps: Vec<crate::trap::Trap>,
    /// C `head_engr`: the level's engravings, newest first.
    pub engravings: Vec<crate::engrave::Engraving>,
    pub doors: Vec<Coord>,
    pub objects: Vec<LevelObject>,
    /// The first object at each location,
    /// linked by `next_here`, indexed like `cells`.
    /// C: svl.level.objects[x][y]
    pub objects_at: Vec<Option<ObjectId>>,
    /// The monster at each location.
    /// C: svl.level.monsters[x][y]
    pub monster_at: Vec<Option<MonsterId>>,
    /// C `fobj` (`svl.level.objlist`): the floor objects, linked by `next`.
    /// C: objlist
    pub floor_objects: Option<ObjectId>,
    /// C: svl.level.buriedobjlist
    pub buried_objects: Option<ObjectId>,
    /// C `fmon` (`svl.level.monlist`): the monsters, linked by `next`. Dead
    /// monsters stay on it until C `dmonsfree()` removes them.
    /// C: monlist
    pub monsters: Option<MonsterId>,
    /// The level's long worm tails.
    pub worms: crate::worm::Worms,
    /// C `svl.level.flags.temperature`: +1 hot, -1 cold, 0 neither.
    pub temperature: i8,
    /// Teleporting is blocked.
    /// C: svl.level.flags.noteleport
    pub no_teleport: bool,
    /// C `svl.level.flags.stasis_until`: a wand of stasis blocks teleports
    /// until this turn.
    pub stasis_until: i64,
    /// C `svl.level.flags.has_vault` and the other special-room flags.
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
    /// C `svb.bbubbles` to `ge.ebubbles`: the bubbles of the Plane of
    /// Water, or the clouds of the Plane of Air, in list order.
    pub bubbles: Vec<Bubble>,
    /// C `svx.xmin`, `svy.ymin`, `svx.xmax`, `svy.ymax`: the area the
    /// bubbles move in, with a border of one.
    pub bubble_area: [i16; 4],
    /// Repairs a shopkeeper will make, newest
    /// first.
    /// C: svl.level.damagelist
    pub damage: Vec<Damage>,
    /// C `gb.bughack.inarea` while Baalzebub's lair is fixed up: an area
    /// whose walls wallification keeps (the insect's legs).
    /// C: bughack
    pub kept_walls_area: Option<[i16; 4]>,
    /// C `svi.inv_pos` on the invocation level: where the vibrating square
    /// is, which no other feature may take.
    /// C: invocation_pos
    pub invocation_position: Option<Coord>,
    /// C `sve.exclusion_zones`, newest first.
    pub exclusion_zones: Vec<ExclusionZone>,
    /// C `gr.regions`: gas clouds and other areas with effects.
    pub regions: Vec<crate::region::Region>,
    /// C `svl.level.flags.arboreal`: the level is outdoors, among trees.
    pub arboreal: bool,
    /// The floor cannot be dug through.
    /// C: svl.level.flags.hardfloor
    pub hard_floor: bool,
    /// C `svl.level.flags.nfountains`, `nsinks`.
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
    /// C `svl.level.flags.hero_memory`: the hero remembers what was seen.
    pub hero_memory: bool,
    /// Monsters can't see far.
    /// C: svl.level.flags.shortsighted
    pub short_sighted: bool,
    /// C `svl.level.flags.sokoban_rules`.
    pub sokoban_rules: bool,
    /// C `svl.level.flags.has_town`.
    pub has_town: bool,
    /// Dying monsters leave objects.
    /// C: svl.level.flags.deathdrops
    pub death_drops: bool,
    /// C: svl.level.flags.noautosearch
    pub no_auto_search: bool,
    /// C `svl.level.flags.fumaroles`.
    pub fumaroles: bool,
    /// C `svl.level.flags.stormy`.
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
            rects: crate::room_generation::RectList::default(),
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
            worms: crate::worm::Worms::default(),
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
            bubbles: Vec::new(),
            bubble_area: [0; 4],
            damage: Vec::new(),
            kept_walls_area: None,
            invocation_position: None,
            exclusion_zones: Vec::new(),
            regions: Vec::new(),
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
    pub fn room(&self, reference: RoomRef) -> &Room {
        match reference {
            RoomRef::Room(index) => &self.rooms[index],
            RoomRef::Subroom(index) => &self.subrooms[index],
        }
    }

    pub fn room_mut(&mut self, reference: RoomRef) -> &mut Room {
        match reference {
            RoomRef::Room(index) => &mut self.rooms[index],
            RoomRef::Subroom(index) => &mut self.subrooms[index],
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

    pub fn room_no(&self, reference: RoomRef) -> u8 {
        let index = match reference {
            RoomRef::Room(index) => index,
            RoomRef::Subroom(index) => SUBROOM_BASE + index,
        };
        index as u8 + ROOM_OFFSET
    }

    /// Sets the room numbers of a room, its walls and its subrooms, unless
    /// it is irregular or already done.
    /// C: mklev.c:topologize()
    pub(crate) fn topologize_by_reference(&mut self, reference: RoomRef) {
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
                    .expect("room interior in bounds");
                cell.room_no = room_no;
            }
        }
        for x in room.low_x - 1..=room.high_x + 1 {
            for y in [room.low_y - 1, room.high_y + 1] {
                let cell = self.cell_mut(Coord { x, y }).expect("room edge in bounds");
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
                let cell = self.cell_mut(Coord { x, y }).expect("room edge in bounds");
                cell.edge = true;
                if cell.room_no != 0 {
                    cell.room_no = 1;
                } else {
                    cell.room_no = room_no;
                }
            }
        }
        for subroom in room.subrooms {
            self.topologize_by_reference(RoomRef::Subroom(subroom));
        }
    }

    pub fn add_room(&mut self, room: Room) {
        let room_no = (self.rooms.len() as u8) + ROOM_OFFSET;
        for x in room.low_x..=room.high_x {
            for y in room.low_y..=room.high_y {
                let cell = self.cell_mut(Coord { x, y }).expect("room is in bounds");
                cell.terrain = Terrain::Room;
                cell.room_no = room_no;
            }
        }
        self.rooms.push(room);
    }

    pub fn cell(&self, position: Coord) -> Result<&Cell, LevelError> {
        self.index(position).map(|index| &self.cells[index])
    }

    /// C `levl[x][y].seenv`.
    pub fn seen_angles_at(&self, position: Coord) -> u8 {
        self.memory[cell_index(position.x, position.y)].seen_angles
    }

    pub fn set_seen_angles(&mut self, position: Coord, seenv: u8) {
        self.memory[cell_index(position.x, position.y)].seen_angles = seenv;
    }

    /// C `levl[x][y].waslit`.
    pub fn was_lit_at(&self, position: Coord) -> bool {
        self.memory[cell_index(position.x, position.y)].was_lit
    }

    pub fn set_was_lit(&mut self, position: Coord, waslit: bool) {
        self.memory[cell_index(position.x, position.y)].was_lit = waslit;
    }

    /// The level in the text format of the C oracle's level dump
    /// (`oracle/patches/0003-oracle-dump-level.patch`), for comparison.
    pub fn dump(&self, address: LevelAddress) -> String {
        use std::fmt::Write as _;

        let mut text = String::new();
        let mut line = |args: std::fmt::Arguments| {
            text.write_fmt(args).expect("writing to a String");
            text.push('\n');
        };
        line(format_args!("level {} {}", address.dungeon, address.level));
        for y in 0..ROWNO {
            for x in 0..COLNO {
                let cell = &self.cells[x * ROWNO + y];
                if cell.terrain == Terrain::Stone
                    && cell.room_no == 0
                    && cell.door_flags == 0
                    && !cell.lit
                    && !cell.horizontal
                    && !cell.edge
                {
                    continue;
                }
                line(format_args!(
                    "cell {x} {y} typ={} roomno={} flags={} lit={} horizontal={} edge={}",
                    cell.terrain as u8,
                    cell.room_no,
                    cell.door_flags,
                    u8::from(cell.lit),
                    u8::from(cell.horizontal),
                    u8::from(cell.edge)
                ));
            }
        }
        let rooms = self.rooms.iter().enumerate().map(|room| ("room", room));
        let subrooms = self
            .subrooms
            .iter()
            .enumerate()
            .map(|room| ("subroom", room));
        for (label, (index, room)) in rooms.chain(subrooms) {
            let rtype = room.kind as u8;
            line(format_args!(
                "{label} {index} lx={} ly={} hx={} hy={} rtype={rtype} rlit={} \
                 needjoining={} doorct={} fdoor={} irregular={} roomnoidx={} nsubrooms={}",
                room.low_x,
                room.low_y,
                room.high_x,
                room.high_y,
                u8::from(room.lit),
                u8::from(room.needs_joining),
                room.door_count,
                room.first_door,
                u8::from(room.irregular),
                room.room_index,
                room.subrooms.len()
            ));
        }
        for (index, door) in self.doors.iter().enumerate() {
            line(format_args!("door {index} {} {}", door.x, door.y));
        }
        for stairway in &self.stairs {
            line(format_args!(
                "stairs {} {} up={} ladder={} to={},{}",
                stairway.position.x,
                stairway.position.y,
                u8::from(stairway.up),
                u8::from(stairway.is_ladder),
                stairway.destination.dungeon,
                stairway.destination.level
            ));
        }
        // C walks fobj, newest object first.
        for object in self.objects.iter().rev() {
            let name = match object.kind {
                ObjectKind::Boulder => "boulder",
            };
            line(format_args!(
                "object {name} {} {}",
                object.position.x, object.position.y
            ));
        }
        text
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

    /// C: mklev.c:mkstairs()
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
            .expect("stair position is in bounds");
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
        const DB_UNDER: u8 = 28;
        const DB_MOAT: u8 = 0;
        const DB_LAVA: u8 = 4;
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
    pub(crate) fn random_x(&self, reference: RoomRef, rng: &mut GameRng) -> i16 {
        let r = self.room(reference);
        rng.range(i32::from(r.high_x - r.low_x + 1), i32::from(r.low_x)) as i16
    }

    /// A random row of room `reference`'s floor.
    /// C: mkroom.c:somey()
    pub(crate) fn random_y(&self, reference: RoomRef, rng: &mut GameRng) -> i16 {
        let r = self.room(reference);
        rng.range(i32::from(r.high_y - r.low_y + 1), i32::from(r.low_y)) as i16
    }

    /// A random free floor spot in a room or subroom; on failure, the last
    /// spot tried, which C callers go on to use.
    /// C: mkroom.c:somexyspace()
    pub(crate) fn random_room_free_spot(
        &self,
        reference: RoomRef,
        rng: &mut GameRng,
    ) -> (bool, Coord) {
        let mut last = Coord::default();
        for _ in 0..=100 {
            let (found, position) = self.random_room_spot(reference, rng);
            last = position;
            let okay = found
                && crate::teleport::is_on_map(position.x, position.y)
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
        let (found, position) = self.random_room_spot(RoomRef::Room(room), rng);
        found.then_some(position)
    }

    /// A random spot in a room or subroom, outside its subrooms. On failure
    /// the coordinate is the last one C left in its `coord`, which some
    /// callers go on to use.
    /// C: mkroom.c:somexy()
    pub(crate) fn random_room_spot(&self, reference: RoomRef, rng: &mut GameRng) -> (bool, Coord) {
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
        // C `while (try_cnt++ < 100)`, then `if (try_cnt >= 100) fail`: a
        // spot found on the hundredth try still fails.
        let mut try_cnt = 0;
        while try_cnt < 100 {
            try_cnt += 1;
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
        (try_cnt < 100, position)
    }

    fn random_room_position(&self, room: &Room, rng: &mut GameRng) -> Coord {
        Coord {
            x: rng.range((room.high_x - room.low_x + 1) as i32, i32::from(room.low_x)) as i16,
            y: rng.range((room.high_y - room.low_y + 1) as i32, i32::from(room.low_y)) as i16,
        }
    }

    /// C: mkroom.c:inside_room()
    pub(crate) fn inside_ref(&self, reference: RoomRef, position: Coord) -> bool {
        let c_index = match reference {
            RoomRef::Room(index) => index,
            RoomRef::Subroom(index) => SUBROOM_BASE + index,
        };
        self.inside(self.room(reference), c_index, position)
    }

    /// Whether `position` is in the level's town: inside a room with
    /// subrooms, or anywhere when no room has any.
    /// C: hack.c:in_town()
    pub(crate) fn in_town(&self, position: Coord) -> bool {
        if !self.has_town {
            return false;
        }
        let mut has_subrooms = false;
        for (index, room) in self.rooms.iter().enumerate() {
            if !room.subrooms.is_empty() {
                has_subrooms = true;
                if self.inside_room(index, position) {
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
    fn is_wall_or_stone(&self, x: i16, y: i16) -> bool {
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

    /// C's `gb.bughack` area is only set for the Baalzebub level, so it is
    /// not modelled; levels made here leave it at (0,0)-(0,0), where C
    /// treats the single corner cell specially. That cell is never a wall
    /// on the levels generated so far.
    /// C: mkmaze.c:wall_cleanup()
    /// C `within_bounded_area()` of `gb.bughack.inarea`.
    fn in_kept_walls_area(&self, x: i16, y: i16) -> bool {
        self.kept_walls_area
            .is_some_and(|[x1, y1, x2, y2]| x >= x1 && x <= x2 && y >= y1 && y <= y2)
    }

    fn wall_cleanup(&mut self, x1: i16, y1: i16, x2: i16, y2: i16) {
        for x in x1..=x2 {
            for y in y1..=y2 {
                if self.in_kept_walls_area(x, y) {
                    continue;
                }
                let terrain = self
                    .cell(Coord { x, y })
                    .expect("wall cleanup cell")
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
                        .expect("wall cleanup cell")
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
        for x in x1..=x2 {
            for y in y1..=y2 {
                let terrain = self.cell(Coord { x, y }).expect("wall spine cell").terrain;
                if !(terrain.is_wall() && terrain != Terrain::DrawbridgeWall) {
                    continue;
                }
                // Indexed like C's locale[x][y]: locale[1][0] is north.
                let mut locale = [[false; 3]; 3];
                for (i, column) in locale.iter_mut().enumerate() {
                    for (j, entry) in column.iter_mut().enumerate() {
                        if (i, j) != (1, 1) {
                            let (lx, ly) = (x - 1 + i as i16, y - 1 + j as i16);
                            // The baalz insect's legs stand in stone.
                            *entry = if self.in_kept_walls_area(x, y) {
                                self.is_wall_for_spine(lx, ly)
                            } else {
                                self.is_wall_or_stone(lx, ly)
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
                        .expect("wall spine cell")
                        .terrain = SPINES[bits];
                }
            }
        }
    }

    /// C: mkmaze.c:wallification()
    pub fn wallify(&mut self, x1: i16, y1: i16, x2: i16, y2: i16) {
        self.wall_cleanup(x1, y1, x2, y2);
        self.fix_wall_spines(x1, y1, x2, y2);
    }

    /// Sets the room number of the area of (`sx`, `sy`)'s terrain around
    /// it, growing `bounds` to it and counting each fill (C
    /// `gn.n_loc_filled`, which counts a location filled twice twice).
    /// C: mkmap.c:flood_fill_rm()
    // C's own parameter list.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn flood_fill_room(
        &mut self,
        mut sx: i16,
        sy: i16,
        room_no: u8,
        lit: bool,
        anyroom: bool,
        bounds: &mut crate::room_generation::Rect,
        n_loc_filled: &mut i32,
    ) {
        let fg_typ = self
            .cell(Coord { x: sx, y: sy })
            .expect("flood seed")
            .terrain;
        while sx > 0 {
            let cell = self.cell(Coord { x: sx, y: sy }).expect("flood seed");
            // C IS_ROOM()
            let matches = if anyroom {
                cell.terrain >= Terrain::Room
            } else {
                cell.terrain == fg_typ
            };
            if !matches || cell.room_no == room_no {
                break;
            }
            sx -= 1;
        }
        sx += 1;
        bounds.low_x = bounds.low_x.min(sx);
        bounds.low_y = bounds.low_y.min(sy);

        let mut i = sx;
        while i <= COLNO as i16 - 2 {
            let cell = self.cell(Coord { x: i, y: sy }).expect("flood row");
            if cell.terrain != fg_typ {
                break;
            }
            let cell = self.cell_mut(Coord { x: i, y: sy }).expect("flood row");
            cell.room_no = room_no;
            cell.lit = lit;
            if anyroom {
                for ii in if i == sx { i - 1 } else { i }..=i + 1 {
                    for jj in sy - 1..=sy + 1 {
                        let Ok(cell) = self.cell_mut(Coord { x: ii, y: jj }) else {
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
            *n_loc_filled += 1;
            i += 1;
        }
        let nx = i;

        for dy in [sy - 1, sy + 1] {
            if self.cell(Coord { x: sx, y: dy }).is_err() {
                continue;
            }
            for i in sx..nx {
                if self
                    .cell(Coord { x: i, y: dy })
                    .expect("flood neighbor")
                    .terrain
                    == fg_typ
                {
                    if self
                        .cell(Coord { x: i, y: dy })
                        .expect("flood neighbor")
                        .room_no
                        != room_no
                    {
                        self.flood_fill_room(i, dy, room_no, lit, anyroom, bounds, n_loc_filled);
                    }
                } else {
                    if (i > sx || self.cell(Coord { x: i - 1, y: dy }).is_ok())
                        && self
                            .cell(Coord { x: i - 1, y: dy })
                            .expect("flood neighbor")
                            .terrain
                            == fg_typ
                        && self
                            .cell(Coord { x: i - 1, y: dy })
                            .expect("flood neighbor")
                            .room_no
                            != room_no
                    {
                        self.flood_fill_room(
                            i - 1,
                            dy,
                            room_no,
                            lit,
                            anyroom,
                            bounds,
                            n_loc_filled,
                        );
                    }
                    if (i < nx - 1 || self.cell(Coord { x: i + 1, y: dy }).is_ok())
                        && self
                            .cell(Coord { x: i + 1, y: dy })
                            .expect("flood neighbor")
                            .terrain
                            == fg_typ
                        && self
                            .cell(Coord { x: i + 1, y: dy })
                            .expect("flood neighbor")
                            .room_no
                            != room_no
                    {
                        self.flood_fill_room(
                            i + 1,
                            dy,
                            room_no,
                            lit,
                            anyroom,
                            bounds,
                            n_loc_filled,
                        );
                    }
                }
            }
        }
        bounds.high_x = bounds.high_x.max(nx - 1);
        bounds.high_y = bounds.high_y.max(sy);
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

/// C `SET_LIT_RANDOM` and `SET_LIT_NOCHANGE` for `set_terrain_and_lit_if_allowed()`.
pub(crate) const SET_LIT_RANDOM: i8 = -1;
pub(crate) const SET_LIT_NOCHANGE: i8 = -2;

const D_CLOSED: u8 = 4;

impl crate::game::Game {
    /// C: mklev.c:count_level_features()
    pub(crate) fn count_level_features(&mut self) {
        let (mut fountains, mut sinks) = (0u8, 0u8);
        for y in 0..ROWNO as i16 {
            for x in 1..COLNO as i16 {
                match self.level.cell(Coord { x, y }).expect("in bounds").terrain {
                    Terrain::Fountain => fountains = fountains.wrapping_add(1),
                    Terrain::Sink => sinks = sinks.wrapping_add(1),
                    _ => {}
                }
            }
        }
        self.level.fountain_count = fountains;
        self.level.sink_count = sinks;
    }

    /// Sets the terrain at `(x, y)` unless it is stairs or a ladder. `terrain`
    /// is a C location type; values outside `STONE..MAX_TYPE` are refused.
    /// C: mkmaze.c:set_levltyp()
    pub(crate) fn set_terrain_if_allowed(&mut self, x: i16, y: i16, terrain: i8) -> bool {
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
        let was_ice = self.is_ice(x, y);
        let cell = self.level.cell_mut(Coord { x, y }).expect("checked above");
        cell.terrain = new;
        if matches!(new, Terrain::LavaPool | Terrain::LavaWall) {
            cell.lit = true;
        }
        if was_ice && new != Terrain::Ice {
            // Frozen corpses resume rotting; no more ice to melt away.
            self.object_ice_effects(x, y, true);
            self.spot_stop_timers(x, y, crate::timer::MELT_ICE_AWAY);
        }
        if (old == Terrain::Fountain) != (new == Terrain::Fountain)
            || (old == Terrain::Sink) != (new == Terrain::Sink)
        {
            self.count_level_features();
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
            self.level.cell_mut(Coord { x, y }).expect("set above").lit = lit;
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
        let cell = self.level.cell_mut(Coord { x, y }).expect("set above");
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
                if let Some(coder) = &self.level_script
                    && coder.init_present
                {
                    cell.door_flags = if coder.iced_pools { 8 } else { 16 };
                }
            }
            Terrain::Cloud => {
                // Clouds cannot have engravings.
                self.delete_engraving_at(x, y);
            }
            _ => {}
        }
    }
}

/// C `W_NONDIGGABLE` and `W_NONPASSWALL`, kept in a wall's flags.
pub(crate) const W_NONDIGGABLE: u8 = 0x08;
pub(crate) const W_NONPASSWALL: u8 = 0x10;

impl Level {
    /// `which` if (`x`, `y`) means an unfinished exterior (rock, a
    /// corridor, off the map), otherwise 0.
    /// C: display.c:check_pos()
    fn check_position(&self, x: i16, y: i16, which: u8) -> u8 {
        if !crate::teleport::is_on_map(x, y) {
            return which;
        }
        let terrain = self.cell(Coord { x, y }).expect("isok").terrain;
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
    fn set_wall(&self, x: i16, y: i16, horiz: bool) -> u8 {
        let (is_1, is_2) = if horiz {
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
    fn set_corn(&self, p1: (i16, i16), p2: (i16, i16), p3: (i16, i16), p4: (i16, i16)) -> u8 {
        const WM_C_OUTER: u8 = 1;
        const WM_C_INNER: u8 = 2;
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
        let wmode = is_1 + is_2 + is_3 + is_4;
        if wmode > 1 {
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
        let cell = *self.cell(Coord { x, y }).expect("on the map");
        let wmode = match cell.terrain {
            Terrain::SecretDoor => self.set_wall(x, y, cell.horizontal),
            Terrain::VerticalWall => self.set_wall(x, y, false),
            Terrain::HorizontalWall => self.set_wall(x, y, true),
            Terrain::TDownWall => self.set_t_wall((x, y - 1), (x - 1, y + 1), (x + 1, y + 1)),
            Terrain::TUpWall => self.set_t_wall((x, y + 1), (x + 1, y - 1), (x - 1, y - 1)),
            Terrain::TLeftWall => self.set_t_wall((x + 1, y), (x - 1, y - 1), (x - 1, y + 1)),
            Terrain::TRightWall => self.set_t_wall((x - 1, y), (x + 1, y + 1), (x + 1, y - 1)),
            Terrain::TopLeftCorner => {
                self.set_corn((x - 1, y - 1), (x, y - 1), (x - 1, y), (x + 1, y + 1))
            }
            Terrain::TopRightCorner => {
                self.set_corn((x, y - 1), (x + 1, y - 1), (x + 1, y), (x - 1, y + 1))
            }
            Terrain::BottomLeftCorner => {
                self.set_corn((x, y + 1), (x - 1, y + 1), (x - 1, y), (x + 1, y - 1))
            }
            Terrain::BottomRightCorner => {
                self.set_corn((x + 1, y), (x + 1, y + 1), (x, y + 1), (x - 1, y - 1))
            }
            Terrain::CrossWall => self.set_cross_wall(x, y),
            _ => return,
        };
        let cell = self.cell_mut(Coord { x, y }).expect("on the map");
        cell.door_flags = (cell.door_flags & !0x07) | wmode;
    }

    /// C: display.c:set_wall_state()
    pub fn set_wall_state(&mut self) {
        for x in 0..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                self.set_wall_state_at(x, y);
            }
        }
    }

    /// The edges of what is not solid rock: (left, top, right, bottom).
    /// C: mkmaze.c:get_level_extends()
    pub(crate) fn level_extents(&self) -> (i16, i16, i16, i16) {
        let terrain = |x: i16, y: i16| {
            self.cell(Coord { x, y })
                .map_or(Terrain::Stone, |cell| cell.terrain)
        };
        let margin = |nonwall: bool| if nonwall || !self.is_maze { 2 } else { 1 };
        let scan_column = |x: i16| {
            let (mut found, mut nonwall) = (false, false);
            for y in 0..ROWNO as i16 {
                let t = terrain(x, y);
                if t != Terrain::Stone {
                    found = true;
                    if !t.is_wall() {
                        nonwall = true;
                    }
                }
            }
            (found, nonwall)
        };
        let mut xmin = 0;
        let mut nonwall;
        loop {
            let (found, nw) = scan_column(xmin);
            xmin += 1;
            if found || xmin > COLNO as i16 {
                nonwall = nw;
                break;
            }
        }
        let xmin = (xmin - margin(nonwall)).max(0);
        let mut xmax = COLNO as i16 - 1;
        loop {
            let (found, nw) = scan_column(xmax);
            xmax -= 1;
            if found || xmax < 0 {
                nonwall = nw;
                break;
            }
        }
        let xmax = (xmax + margin(nonwall)).min(COLNO as i16 - 1);
        let scan_row = |y: i16| {
            let (mut found, mut nonwall) = (false, false);
            for x in xmin..=xmax {
                let t = terrain(x, y);
                if t != Terrain::Stone {
                    found = true;
                    if !t.is_wall() {
                        nonwall = true;
                    }
                }
            }
            (found, nonwall)
        };
        let mut ymin = 0;
        loop {
            let (found, nw) = scan_row(ymin);
            ymin += 1;
            if found || ymin > ROWNO as i16 {
                nonwall = nw;
                break;
            }
        }
        let ymin = ymin - margin(nonwall);
        let mut ymax = ROWNO as i16 - 1;
        loop {
            let (found, nw) = scan_row(ymax);
            ymax -= 1;
            if found || ymax < 0 {
                nonwall = nw;
                break;
            }
        }
        let ymax = ymax + margin(nonwall);
        (xmin, ymin, xmax, ymax)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terrain_values_match_c_levl_typ_types() {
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
    fn wall_predicates_match_c_rm_h() {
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

    proptest::proptest! {
        #![proptest_config(crate::proptest_config())]

        /// somexy() and somexyspace() pick a spot inside the room.
        #[test]
        fn random_room_spots_are_inside_the_room(
            lx in 1_i16..70,
            ly in 1_i16..15,
            width in 0_i16..8,
            height in 0_i16..4,
            seed in proptest::prelude::any::<u64>(),
        ) {
            let mut level = Level::default();
            level.add_room(Room::ordinary(lx, lx + width, ly, ly + height));
            let inside = |p: Coord| {
                (lx..=lx + width).contains(&p.x) && (ly..=ly + height).contains(&p.y)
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
    fn somexy_rejects_a_spot_found_on_the_hundredth_try() {
        // C somexy() tests `try_cnt >= 100` after its loop, so a spot found
        // on the 100th and last try still reports failure.
        const SEED: u64 = 1113;
        let mut probe = GameRng::new(SEED, 0);
        let first_hit = (1..=100).find(|_| (probe.range(10, 1), probe.range(10, 1)) == (5, 5));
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
    fn somexyspace_retries_101_times_like_c() {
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

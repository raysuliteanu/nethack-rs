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
/// location's flags (`rm.ladder`, the same bits as `rm.doormask`).
const LA_UP: u8 = 1;
const LA_DOWN: u8 = 2;
/// C `MAXNROFROOMS`.
pub(crate) const MAX_ROOMS: usize = 40;
/// C `gs.subrooms` points at `svr.rooms[MAXNROFROOMS + 1]`, so subroom `i`
/// has C room index `SUBROOM_BASE + i`.
const SUBROOM_BASE: usize = MAX_ROOMS + 1;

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
}

/// A map location; the original C type is `struct rm`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cell {
    pub terrain: Terrain,
    /// C stores this in a 6-bit bitfield, so values of 64 and above wrap.
    pub room_no: u8,
    pub edge: bool,
    pub occupied: bool,
    pub horizontal: bool,
    pub lit: bool,
    pub doormask: u8,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            terrain: Terrain::Stone,
            room_no: 0,
            edge: false,
            occupied: false,
            horizontal: false,
            lit: false,
            doormask: 0,
        }
    }
}

/// The room types needed by `generate_stairs`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RoomKind {
    Ordinary,
    Themed,
}

/// Rectangular room data corresponding to C `struct mkroom`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Room {
    pub lx: Coordxy,
    pub hx: Coordxy,
    pub ly: Coordxy,
    pub hy: Coordxy,
    pub kind: RoomKind,
    pub needjoining: bool,
    pub irregular: bool,
    pub roomnoidx: usize,
    pub rlit: bool,
    pub doorct: usize,
    pub fdoor: usize,
    /// C `sbrooms`: indices into [`Level::subrooms`].
    pub subrooms: Vec<usize>,
}

impl Room {
    pub fn ordinary(lx: Coordxy, hx: Coordxy, ly: Coordxy, hy: Coordxy) -> Self {
        Self {
            lx,
            hx,
            ly,
            hy,
            kind: RoomKind::Ordinary,
            needjoining: true,
            irregular: false,
            roomnoidx: 0,
            rlit: false,
            doorct: 0,
            fdoor: 0,
            subrooms: Vec::new(),
        }
    }

    fn contains(&self, x: i16, y: i16) -> bool {
        x >= self.lx - 1 && x <= self.hx + 1 && y >= self.ly - 1 && y <= self.hy + 1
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

/// Active-level state corresponding to the relevant parts of `dlevel_t`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Level {
    pub(crate) cells: Vec<Cell>,
    pub(crate) rects: crate::roomgen::RectList,
    pub rooms: Vec<Room>,
    /// C `gs.subrooms`: every subroom on the level, in creation order.
    pub subrooms: Vec<Room>,
    pub stairs: Vec<Stairway>,
    pub doors: Vec<Coord>,
    pub objects: Vec<LevelObject>,
    /// C `svl.level.objects[x][y]`: the first object at each location,
    /// linked by `nexthere`, indexed like `cells`.
    pub obj_at: Vec<Option<ObjectId>>,
    /// C `svl.level.monsters[x][y]`: the monster at each location.
    pub mon_at: Vec<Option<MonsterId>>,
    /// C `fobj` (`svl.level.objlist`): the floor objects, linked by `nobj`.
    pub objlist: Option<ObjectId>,
    /// C `svl.level.buriedobjlist`.
    pub buriedobjlist: Option<ObjectId>,
    /// C `fmon` (`svl.level.monlist`): the monsters, linked by `nmon`. Dead
    /// monsters stay on it until C `dmonsfree()` removes them.
    pub monlist: Option<MonsterId>,
    /// The level's long worm tails.
    pub worms: crate::worm::Worms,
    /// C `svl.level.flags.temperature`: +1 hot, -1 cold, 0 neither.
    pub temperature: i8,
    /// C `svl.level.flags.noteleport`: teleporting is blocked.
    pub noteleport: bool,
    /// C `svl.level.flags.stasis_until`: a wand of stasis blocks teleports
    /// until this turn.
    pub stasis_until: i64,
    /// C `svl.level.flags.is_maze_lev`: the level is a maze.
    pub is_maze_lev: bool,
    /// C `svl.level.flags.rndmongen`: random monsters may be made; C sets
    /// it when it starts making a level (`clear_level_structures()`).
    pub rndmongen: bool,
    /// C `gs.smeq`: for each room, the lowest room it is known to connect to.
    pub smeq: [usize; MAX_ROOMS + 1],
}

impl Default for Level {
    fn default() -> Self {
        Self {
            cells: vec![Cell::default(); COLNO * ROWNO],
            rects: crate::roomgen::RectList::default(),
            rooms: Vec::new(),
            subrooms: Vec::new(),
            stairs: Vec::new(),
            doors: Vec::new(),
            objects: Vec::new(),
            obj_at: vec![None; COLNO * ROWNO],
            mon_at: vec![None; COLNO * ROWNO],
            objlist: None,
            buriedobjlist: None,
            monlist: None,
            worms: crate::worm::Worms::default(),
            temperature: 0,
            noteleport: false,
            stasis_until: 0,
            is_maze_lev: false,
            rndmongen: false,
            smeq: [0; MAX_ROOMS + 1],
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
    pub fn add_room(&mut self, room: Room) {
        let room_no = (self.rooms.len() as u8) + ROOM_OFFSET;
        for x in room.lx..=room.hx {
            for y in room.ly..=room.hy {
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
                    && cell.doormask == 0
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
                    cell.doormask,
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
            let rtype = match room.kind {
                RoomKind::Ordinary => 0,
                RoomKind::Themed => 1,
            };
            line(format_args!(
                "{label} {index} lx={} ly={} hx={} hy={} rtype={rtype} rlit={} \
                 needjoining={} doorct={} fdoor={} irregular={} roomnoidx={} nsubrooms={}",
                room.lx,
                room.ly,
                room.hx,
                room.hy,
                u8::from(room.rlit),
                u8::from(room.needjoining),
                room.doorct,
                room.fdoor,
                u8::from(room.irregular),
                room.roomnoidx,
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
            let position = self.some_xy_space(room, rng).unwrap_or_else(|| {
                let room = &self.rooms[room];
                self.random_room_position(room, rng)
            });
            self.make_stairs(address, dungeon_levels, position, false);
        }
        if address.level != 1 {
            let room = self.find_stairs_room(rng)?;
            let position = self.some_xy_space(room, rng).unwrap_or_else(|| {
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
                x: rng.rn1((COLNO - 1) as i32, 1) as i16,
                y: rng.rn1(ROWNO as i32, 0) as i16,
            };
            let cell = self.cell(position)?;
            if !cell.occupied && cell.terrain == Terrain::Room {
                return Ok(position);
            }
        }
        for x in 1..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let position = Coord { x, y };
                let cell = self.cell(position)?;
                if !cell.occupied && cell.terrain == Terrain::Room {
                    return Ok(position);
                }
            }
        }
        Err(LevelError::NoUpstairs)
    }

    /// C: mklev.c:generate_stairs_find_room()
    fn find_stairs_room(&mut self, rng: &mut GameRng) -> Result<usize, LevelError> {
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
                return Ok(candidates[rng.rn2(candidates.len() as i32) as usize]);
            }
        }
        Ok(rng.rn2(self.rooms.len() as i32) as usize)
    }

    /// C: mklev.c:generate_stairs_room_good()
    fn stairs_room_good(&self, index: usize, room: &Room, phase: i32) -> bool {
        (room.needjoining || phase < 0)
            && ((!self.has_downstairs(index) && !self.has_upstairs(index)) || phase < 1)
            && (room.kind == RoomKind::Ordinary || (phase < 2 && room.kind == RoomKind::Themed))
    }

    /// C: mkroom.c:has_upstairs()
    fn has_upstairs(&self, room: usize) -> bool {
        self.stairs
            .iter()
            .any(|stairway| stairway.up && self.inside_room(room, stairway.position))
    }

    /// C: mkroom.c:has_dnstairs()
    fn has_downstairs(&self, room: usize) -> bool {
        self.stairs
            .iter()
            .any(|stairway| !stairway.up && self.inside_room(room, stairway.position))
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
            .expect("stair position is in bounds");
        cell.terrain = Terrain::Stairs;
        cell.doormask = if up { LA_UP } else { LA_DOWN };
        debug_assert!(dungeon_levels >= 1);
    }

    /// C: mkroom.c:somexyspace()
    fn some_xy_space(&mut self, room: usize, rng: &mut GameRng) -> Option<Coord> {
        // C `do { ... } while (trycnt++ < 100 && !okay)` makes up to 101
        // attempts and keeps going when somexy() itself fails.
        for _ in 0..=100 {
            let found = self.some_xy(room, rng).filter(|&position| {
                self.cell(position).is_ok_and(|cell| {
                    !cell.occupied
                        && matches!(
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
    fn some_xy(&mut self, room: usize, rng: &mut GameRng) -> Option<Coord> {
        let room_index = room;
        let room = &self.rooms[room];
        if room.irregular {
            for _ in 0..100 {
                let position = self.random_room_position(room, rng);
                if self.inside_room(room_index, position) {
                    return Some(position);
                }
            }
            for x in room.lx..=room.hx {
                for y in room.ly..=room.hy {
                    let position = Coord { x, y };
                    if self.inside_room(room_index, position) {
                        return Some(position);
                    }
                }
            }
            return None;
        }
        if room.subrooms.is_empty() {
            return Some(self.random_room_position(room, rng));
        }
        for attempt in 1..=100 {
            let position = self.random_room_position(room, rng);
            if self.cell(position).ok()?.terrain.is_wall() {
                continue;
            }
            if !room
                .subrooms
                .iter()
                .any(|&subroom| self.inside_subroom(subroom, position))
            {
                // C checks `try_cnt >= 100` after the loop, so a spot found
                // on the last try still fails.
                return (attempt < 100).then_some(position);
            }
        }
        None
    }

    fn random_room_position(&self, room: &Room, rng: &mut GameRng) -> Coord {
        Coord {
            x: rng.rn1((room.hx - room.lx + 1) as i32, i32::from(room.lx)) as i16,
            y: rng.rn1((room.hy - room.ly + 1) as i32, i32::from(room.ly)) as i16,
        }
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
            let spot = level.some_xy(0, &mut rng).expect("an ordinary room always has a spot");
            proptest::prop_assert!(inside(spot), "{spot:?}");
            if let Some(spot) = level.some_xy_space(0, &mut rng) {
                proptest::prop_assert!(inside(spot), "{spot:?}");
            }
        }
    }

    /// A 10x10 room that is all wall except (5, 5), with one subroom
    /// elsewhere so `somexy` takes its subroom-avoiding path.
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
            expected.rn2(2);
        }
        assert_eq!(rng.rn2(1_000_000), expected.rn2(1_000_000));
    }

    #[test]
    fn somexy_rejects_a_spot_found_on_the_hundredth_try() {
        // C somexy() tests `try_cnt >= 100` after its loop, so a spot found
        // on the 100th and last try still reports failure.
        const SEED: u64 = 1113;
        let mut probe = GameRng::new(SEED, 0);
        let first_hit = (1..=100).find(|_| (probe.rn1(10, 1), probe.rn1(10, 1)) == (5, 5));
        assert_eq!(
            first_hit,
            Some(100),
            "seed must first hit (5, 5) on try 100"
        );

        let mut level = walled_room_with_subroom();
        assert_eq!(level.some_xy(0, &mut GameRng::new(SEED, 0)), None);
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

        assert_eq!(level.some_xy_space(0, &mut rng), None);
        assert_rng_calls(SEED, rng, 101 * 100 * 2);
    }
}

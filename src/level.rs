//! Active-level terrain, rooms, and stair placement.

use crate::dungeon::{DungeonTopology, LevelAddress};
use crate::rng::GameRng;

pub const COLNO: usize = 80;
pub const ROWNO: usize = 21;
const ROOM_OFFSET: u8 = 3;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Coord {
    pub x: i16,
    pub y: i16,
}

/// Terrain values needed by the initial room/stair implementation.
/// Original C constants are in `enum levl_typ_types` in `rm.h`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Terrain {
    Stone,
    VerticalWall,
    HorizontalWall,
    TopLeftCorner,
    TopRightCorner,
    BottomLeftCorner,
    BottomRightCorner,
    Door,
    SecretDoor,
    SecretCorridor,
    Room,
    Corridor,
    Ice,
    Stairs,
}

impl Terrain {
    fn is_wall(self) -> bool {
        matches!(self, Self::VerticalWall | Self::HorizontalWall)
    }
}

/// A map location; the original C type is `struct rm`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cell {
    pub terrain: Terrain,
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
    pub lx: i16,
    pub hx: i16,
    pub ly: i16,
    pub hy: i16,
    pub kind: RoomKind,
    pub needjoining: bool,
    pub irregular: bool,
    pub roomnoidx: usize,
    pub rlit: bool,
    pub doorct: usize,
    pub fdoor: usize,
    pub subrooms: Vec<Room>,
}

impl Room {
    pub fn ordinary(lx: i16, hx: i16, ly: i16, hy: i16) -> Self {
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
    pub stairs: Vec<Stairway>,
    pub doors: Vec<Coord>,
    pub objects: Vec<LevelObject>,
    pub smeq: Vec<usize>,
}

impl Default for Level {
    fn default() -> Self {
        Self {
            cells: vec![Cell::default(); COLNO * ROWNO],
            rects: crate::roomgen::RectList::default(),
            rooms: Vec::new(),
            stairs: Vec::new(),
            doors: Vec::new(),
            objects: Vec::new(),
            smeq: Vec::new(),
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

    pub fn cell_mut(&mut self, position: Coord) -> Result<&mut Cell, LevelError> {
        self.index(position).map(|index| &mut self.cells[index])
    }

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

    fn random_spot(&self, rng: &mut GameRng) -> Result<Coord, LevelError> {
        for _ in 0..200 {
            let position = Coord {
                x: rng.rn1((COLNO - 1) as u32, 1) as i16,
                y: rng.rn1(ROWNO as u32, 0) as i16,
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
                return Ok(candidates[rng.rn2(candidates.len() as u32) as usize]);
            }
        }
        Ok(rng.rn2(self.rooms.len() as u32) as usize)
    }

    fn stairs_room_good(&self, index: usize, room: &Room, phase: i32) -> bool {
        (room.needjoining || phase < 0)
            && ((!self.has_downstairs(index) && !self.has_upstairs(index)) || phase < 1)
            && (room.kind == RoomKind::Ordinary || (phase < 2 && room.kind == RoomKind::Themed))
    }

    fn has_upstairs(&self, room: usize) -> bool {
        self.stairs
            .iter()
            .any(|stairway| stairway.up && self.inside_room(room, stairway.position))
    }

    fn has_downstairs(&self, room: usize) -> bool {
        self.stairs
            .iter()
            .any(|stairway| !stairway.up && self.inside_room(room, stairway.position))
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
        debug_assert!(dungeon_levels >= 1);
    }

    fn some_xy_space(&mut self, room: usize, rng: &mut GameRng) -> Option<Coord> {
        let mut attempts = 0;
        loop {
            let position = self.some_xy(room, rng)?;
            let cell = self.cell(position).ok()?;
            if !cell.occupied
                && matches!(
                    cell.terrain,
                    Terrain::Room | Terrain::Corridor | Terrain::Ice
                )
            {
                return Some(position);
            }
            attempts += 1;
            if attempts >= 100 {
                return None;
            }
        }
    }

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
        for _ in 0..100 {
            let position = self.random_room_position(room, rng);
            if self.cell(position).ok()?.terrain.is_wall() {
                continue;
            }
            if !room
                .subrooms
                .iter()
                .any(|subroom| subroom.contains(position.x, position.y))
            {
                return Some(position);
            }
        }
        None
    }

    fn random_room_position(&self, room: &Room, rng: &mut GameRng) -> Coord {
        Coord {
            x: rng.rn1((room.hx - room.lx + 1) as u32, i32::from(room.lx)) as i16,
            y: rng.rn1((room.hy - room.ly + 1) as u32, i32::from(room.ly)) as i16,
        }
    }

    fn inside_room(&self, room: usize, position: Coord) -> bool {
        let room_index = room;
        let room = &self.rooms[room_index];
        if room.irregular {
            self.cell(position)
                .is_ok_and(|cell| !cell.edge && cell.room_no == (room_index as u8) + ROOM_OFFSET)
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

/// Mutable game state with topology and the active level.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GameState {
    pub topology: DungeonTopology,
    pub current_address: LevelAddress,
    pub level: Level,
    pub hero_position: Coord,
}

impl GameState {
    pub fn new(
        topology: DungeonTopology,
        mut level: Level,
        rng: &mut GameRng,
    ) -> Result<Self, LevelError> {
        let current_address = LevelAddress {
            dungeon: 0,
            level: 1,
        };
        level.generate_stairs(current_address, topology.dungeons[0].num_levels, rng)?;
        let hero_position = level.place_hero_upstairs(current_address, rng)?;
        Ok(Self {
            topology,
            current_address,
            level,
            hero_position,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dungeon::DungeonTopology;
    use crate::lua::LuaEngine;
    use std::path::Path;

    #[test]
    fn ordinary_upstairs_is_used_when_present() {
        let mut level = Level::default();
        level.add_room(Room::ordinary(2, 7, 2, 7));
        level.add_room(Room::ordinary(10, 15, 3, 8));
        let address = LevelAddress {
            dungeon: 0,
            level: 2,
        };
        level
            .generate_stairs(address, 29, &mut GameRng::new(1, 1))
            .expect("generate both stairs");

        assert_eq!(level.stairs[0].position, Coord { x: 7, y: 3 });
        assert!(level.stairs[0].up);
        assert_eq!(
            level
                .place_hero_upstairs(address, &mut GameRng::new(1, 1))
                .expect("place hero on upstairs"),
            Coord { x: 7, y: 3 }
        );
        assert_eq!(level.stairs[1].position, Coord { x: 12, y: 3 });
        assert!(!level.stairs[1].up);
    }

    #[test]
    fn stairs_and_hero_match_c_sequence() {
        let mut engine = LuaEngine::new(1, 1).expect("create Lua engine");
        engine
            .load_baseline_data(Path::new("target/reference/NetHack-5.0.0/dat"))
            .expect("load baseline data");
        let topology = DungeonTopology::from_lua(&mut engine, false, "Arc")
            .expect("initialize dungeon topology");
        let mut level = Level::default();
        level.add_room(Room::ordinary(2, 7, 2, 7));
        level.add_room(Room::ordinary(10, 15, 3, 8));

        let state = GameState::new(topology, level, &mut GameRng::new(1, 1))
            .expect("create initial game state");

        assert_eq!(state.level.stairs.len(), 1);
        assert_eq!(state.level.stairs[0].position, Coord { x: 12, y: 3 });
        assert!(!state.level.stairs[0].up);
        assert_eq!(
            state.level.stairs[0].destination,
            LevelAddress {
                dungeon: 0,
                level: 2
            }
        );
        assert_eq!(state.hero_position, Coord { x: 5, y: 3 });
        assert_eq!(
            state.current_address,
            LevelAddress {
                dungeon: 0,
                level: 1
            }
        );
        assert_eq!(
            state
                .level
                .cell(Coord { x: 12, y: 3 })
                .expect("downstairs cell")
                .terrain,
            Terrain::Stairs
        );
    }
}

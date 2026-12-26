// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mklev.c and sp_lev.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Alex Smith, 2017.
// Copyright (c) 1989 by Jean-Christophe Collet
// NetHack may be freely redistributed.  See license for details.

//! Corridor and door generation.

use crate::dungeon::level::{
    COLNO, D_CLOSED, D_ISOPEN, D_LOCKED, D_NODOOR, D_TRAPPED, Level, ROOM_OFFSET, ROWNO, Room,
    Terrain,
};
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::GenerationFlags;

/// How much C's room for doors grows at a time.
/// C: DOORINC
const DOOR_ROOM_INCREMENT: usize = 20;

/// What C `dosdoor()` reads from outside the level.
pub(crate) struct DoorContext {
    /// C `depth(&u.uz)`.
    pub(crate) depth: i32,
    /// C `level_difficulty()`.
    pub(crate) difficulty: i32,
    /// C `Is_rogue_level(&u.uz)`.
    pub(crate) rogue_level: bool,
    /// Whether all three mimic species are genocided or extinct.
    pub(crate) mimics_gone: bool,
}

/// The parts of corridor and door generation that need more than the level.
pub(crate) trait CorridorHooks {
    /// C `mksobj_at(BOULDER, ...)` in `dig_corridor()`.
    fn boulder(&mut self, level: &mut Level, rng: &mut GameRng, position: Coord);
    fn door_context(&self) -> DoorContext;
    /// C `dosdoor()` making a mimic in place of a trapped door.
    fn door_mimic(&mut self, level: &mut Level, rng: &mut GameRng, position: Coord);
}

/// Level 1 of the Dungeons of Doom, with boulders kept in the legacy
/// `Level::objects` list; `rnd(2)` stands for the draw `make_object()` makes.
struct LevelOneHooks;

impl CorridorHooks for LevelOneHooks {
    fn boulder(&mut self, level: &mut Level, rng: &mut GameRng, position: Coord) {
        rng.roll(2);
        level.objects.push(crate::dungeon::level::LevelObject {
            kind: nethack_data::tables::ids::BOULDER,
            position,
        });
    }

    fn door_context(&self) -> DoorContext {
        DoorContext {
            depth: 1,
            difficulty: 1,
            rogue_level: false,
            mimics_gone: false,
        }
    }

    fn door_mimic(&mut self, _: &mut Level, _: &mut GameRng, _: Coord) {
        unreachable!("this context's difficulty is 1, and door mimics need 9");
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Direction {
    North,
    South,
    West,
    East,
}

impl Direction {
    fn dx(self) -> i16 {
        match self {
            Self::West => -1,
            Self::East => 1,
            _ => 0,
        }
    }

    fn dy(self) -> i16 {
        match self {
            Self::North => -1,
            Self::South => 1,
            _ => 0,
        }
    }

    fn opposite(self) -> Self {
        match self {
            Self::North => Self::South,
            Self::South => Self::North,
            Self::West => Self::East,
            Self::East => Self::West,
        }
    }
}

impl Level {
    /// Create random corridors between ordinary rooms.
    /// C: mklev.c:makecorridors()
    pub fn make_corridors(&mut self, rng: &mut GameRng) {
        self.make_corridors_with(rng, &mut LevelOneHooks);
    }

    /// C: mklev.c:makecorridors()
    pub(super) fn make_corridors_with(&mut self, rng: &mut GameRng, hooks: &mut dyn CorridorHooks) {
        for a in 0..self.rooms.len().saturating_sub(1) {
            self.join_with(a, a + 1, false, rng, hooks);
            if rng.below(50) == 0 {
                break;
            }
        }
        for a in 0..self.rooms.len().saturating_sub(2) {
            if self.connected_room[a] != self.connected_room[a + 2] {
                self.join_with(a, a + 2, false, rng, hooks);
            }
        }
        for a in 0..self.rooms.len() {
            let mut any = true;
            for b in 0..self.rooms.len() {
                if self.connected_room[a] != self.connected_room[b] {
                    self.join_with(a, b, false, rng, hooks);
                    any = true;
                }
            }
            let _ = any;
        }
        if self.rooms.len() > 2 {
            for _ in 0..(rng.below(self.rooms.len() as i32) + 4) {
                let a = rng.below(self.rooms.len() as i32) as usize;
                let mut b = rng.below((self.rooms.len() - 2) as i32) as usize;
                if b >= a {
                    b += 2;
                }
                self.join_with(a, b, true, rng, hooks);
            }
        }
    }

    /// C: mklev.c:join()
    pub fn join(&mut self, a: usize, b: usize, may_dead_end: bool, rng: &mut GameRng) -> bool {
        self.join_with(a, b, may_dead_end, rng, &mut LevelOneHooks)
    }

    /// C: mklev.c:join()
    pub(super) fn join_with(
        &mut self,
        a: usize,
        b: usize,
        may_dead_end: bool,
        rng: &mut GameRng,
        hooks: &mut dyn CorridorHooks,
    ) -> bool {
        let room = self.rooms[a].clone();
        let second_room = self.rooms[b].clone();
        if !room.needs_joining || !second_room.needs_joining {
            return false;
        }

        let (cc_dir, tt_dir) = if second_room.low_x > room.high_x {
            (Direction::East, Direction::West)
        } else if second_room.high_y < room.low_y {
            (Direction::North, Direction::South)
        } else if second_room.high_x < room.low_x {
            (Direction::West, Direction::East)
        } else {
            (Direction::South, Direction::North)
        };
        let Some(spot) = self.find_door_position(a, &room, cc_dir, rng) else {
            return false;
        };
        let Some(trap_type) = self.find_door_position(b, &second_room, tt_dir, rng) else {
            return false;
        };
        let dx = cc_dir.dx();
        let dy = cc_dir.dy();
        if may_dead_end
            && self
                .cell(Coord {
                    x: spot.x + dx,
                    y: spot.y + dy,
                })
                .is_ok_and(|cell| cell.terrain != Terrain::Stone)
        {
            return false;
        }

        let origin = Coord {
            x: spot.x + dx,
            y: spot.y + dy,
        };
        let destination = Coord {
            x: trap_type.x - dx,
            y: trap_type.y - dy,
        };
        let (dig_result, point_count) = self.dig_corridor(
            origin,
            destination,
            may_dead_end,
            Terrain::Corridor,
            Terrain::Stone,
            rng,
            hooks,
        );
        if point_count > 0 && (self.door_ok(spot) || !may_dead_end) {
            self.add_door(a, spot, rng, hooks);
        }
        if !dig_result {
            return false;
        }
        if self.door_ok(trap_type) || !may_dead_end {
            self.add_door(b, trap_type, rng, hooks);
        }
        let minimum = self.connected_room[a].min(self.connected_room[b]);
        self.connected_room[a] = minimum;
        self.connected_room[b] = minimum;
        true
    }

    /// C: sp_lev.c:dig_corridor()
    // C's own parameter list.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dig_corridor(
        &mut self,
        origin: Coord,
        destination: Coord,
        may_dead_end: bool,
        corridor_terrain: Terrain,
        boundary_terrain: Terrain,
        rng: &mut GameRng,
        hooks: &mut dyn CorridorHooks,
    ) -> (bool, usize) {
        let mut xx = origin.x;
        let mut yy = origin.y;
        let target_x = destination.x;
        let target_y = destination.y;
        if xx <= 0
            || yy <= 0
            || target_x <= 0
            || target_y <= 0
            || xx >= COLNO as i16
            || target_x >= COLNO as i16
            || yy >= ROWNO as i16
            || target_y >= ROWNO as i16
        {
            return (false, 0);
        }
        // One axis only: east, else south, else west, else north.
        let (mut dx, mut dy) = if target_x > xx {
            (1, 0)
        } else if target_y > yy {
            (0, 1)
        } else if target_x < xx {
            (-1, 0)
        } else {
            (0, -1)
        };
        xx -= dx;
        yy -= dy;
        let mut point_count = 0;
        let mut tries = 0;

        while xx != target_x || yy != target_y {
            tries += 1;
            if tries > 500 || (may_dead_end && rng.below(35) == 0) {
                return (false, point_count);
            }
            xx += dx;
            yy += dy;
            if xx >= COLNO as i16 - 1 || xx <= 0 || yy <= 0 || yy >= ROWNO as i16 - 1 {
                return (false, point_count);
            }

            let terrain = self
                .cell(Coord { x: xx, y: yy })
                .expect("the check above keeps the corridor inside the map's edges")
                .terrain;
            if terrain == boundary_terrain {
                point_count += 1;
                if corridor_terrain == Terrain::Corridor
                    && Self::maybe_secret_door(100, hooks.door_context().depth, rng)
                {
                    self.cell_mut(Coord { x: xx, y: yy })
                        .expect("the check above keeps the corridor inside the map's edges")
                        .terrain = Terrain::SecretCorridor;
                } else {
                    self.cell_mut(Coord { x: xx, y: yy })
                        .expect("the check above keeps the corridor inside the map's edges")
                        .terrain = corridor_terrain;
                    if may_dead_end && rng.below(50) == 0 {
                        hooks.boulder(self, rng, Coord { x: xx, y: yy });
                    }
                }
            } else if terrain != corridor_terrain && terrain != Terrain::SecretCorridor {
                return (false, point_count);
            }

            let mut distance_x = (xx - target_x).abs();
            let mut distance_y = (yy - target_y).abs();
            if distance_x > distance_y
                && distance_y != 0
                && rng.below((distance_x - distance_y + 1) as i32) == 0
            {
                distance_x = 0;
            } else if distance_y > distance_x
                && distance_x != 0
                && rng.below((distance_y - distance_x + 1) as i32) == 0
            {
                distance_y = 0;
            }

            if dy != 0 && distance_x > distance_y {
                let step_x = if xx > target_x { -1 } else { 1 };
                let next = Coord {
                    x: xx + step_x,
                    y: yy,
                };
                if self.cell(next).is_ok_and(|cell| {
                    cell.terrain == boundary_terrain
                        || cell.terrain == corridor_terrain
                        || cell.terrain == Terrain::SecretCorridor
                }) {
                    dx = step_x;
                    dy = 0;
                    continue;
                }
            } else if dx != 0 && distance_y > distance_x {
                let step_y = if yy > target_y { -1 } else { 1 };
                let next = Coord {
                    x: xx,
                    y: yy + step_y,
                };
                if self.cell(next).is_ok_and(|cell| {
                    cell.terrain == boundary_terrain
                        || cell.terrain == corridor_terrain
                        || cell.terrain == Terrain::SecretCorridor
                }) {
                    dy = step_y;
                    dx = 0;
                    continue;
                }
            }

            let next = Coord {
                x: xx + dx,
                y: yy + dy,
            };
            if self.cell(next).is_ok_and(|cell| {
                cell.terrain == boundary_terrain
                    || cell.terrain == corridor_terrain
                    || cell.terrain == Terrain::SecretCorridor
            }) {
                continue;
            }
            if dx != 0 {
                dx = 0;
                dy = if target_y < yy { -1 } else { 1 };
            } else {
                dy = 0;
                dx = if target_x < xx { -1 } else { 1 };
            }
            let next = Coord {
                x: xx + dx,
                y: yy + dy,
            };
            if self.cell(next).is_ok_and(|cell| {
                cell.terrain == boundary_terrain
                    || cell.terrain == corridor_terrain
                    || cell.terrain == Terrain::SecretCorridor
            }) {
                continue;
            }
            dy = -dy;
            dx = -dx;
        }
        (true, point_count)
    }

    /// C: mklev.c:finddpos()
    fn find_door_position(
        &self,
        room_index: usize,
        room: &Room,
        direction: Direction,
        rng: &mut GameRng,
    ) -> Option<Coord> {
        let (x1, x2, y1, y2) = match direction {
            Direction::North => (room.low_x, room.high_x, room.low_y - 1, room.low_y - 1),
            Direction::South => (room.low_x, room.high_x, room.high_y + 1, room.high_y + 1),
            Direction::West => (room.low_x - 1, room.low_x - 1, room.low_y, room.high_y),
            Direction::East => (room.high_x + 1, room.high_x + 1, room.low_y, room.high_y),
        };
        for _ in 0..20 {
            let x = if x2 > x1 {
                rng.range((x2 - x1 + 1) as i32, i32::from(x1)) as i16
            } else {
                x1
            };
            let y = if y2 > y1 {
                rng.range((y2 - y1 + 1) as i32, i32::from(y1)) as i16
            } else {
                y1
            };
            if let Some(position) =
                self.find_door_position_shifted(room_index, room, direction, Coord { x, y })
            {
                return Some(position);
            }
        }
        for x in x1..=x2 {
            for y in y1..=y2 {
                if let Some(position) =
                    self.find_door_position_shifted(room_index, room, direction, Coord { x, y })
                {
                    return Some(position);
                }
            }
        }
        None
    }

    /// C: mklev.c:finddpos_shift()
    fn find_door_position_shifted(
        &self,
        room_index: usize,
        room: &Room,
        direction: Direction,
        position: Coord,
    ) -> Option<Coord> {
        let direction = direction.opposite();
        if self.good_room_wall_door_position(room_index, room, direction, position) {
            return Some(position);
        }
        if !room.irregular {
            return None;
        }
        let (dx, dy) = (direction.dx(), direction.dy());
        let mut x = position.x;
        let mut y = position.y;
        loop {
            let Ok(cell) = self.cell(Coord { x, y }) else {
                return None;
            };
            if !matches!(cell.terrain, Terrain::Stone | Terrain::Corridor) {
                return None;
            }
            x += dx;
            y += dy;
            if self.good_room_wall_door_position(room_index, room, direction, Coord { x, y }) {
                return Some(Coord { x, y });
            }
            if x < room.low_x || x > room.high_x || y < room.low_y || y > room.high_y {
                return None;
            }
        }
    }

    /// C: mklev.c:good_rm_wall_doorpos()
    fn good_room_wall_door_position(
        &self,
        room_index: usize,
        room: &Room,
        direction: Direction,
        position: Coord,
    ) -> bool {
        if !room.needs_joining {
            return false;
        }
        let Ok(cell) = self.cell(position) else {
            return false;
        };
        if !matches!(
            cell.terrain,
            Terrain::HorizontalWall | Terrain::VerticalWall | Terrain::Door | Terrain::SecretDoor
        ) {
            return false;
        }
        if self.next_to_door(position) {
            return false;
        }
        let next = Coord {
            x: position.x + direction.dx(),
            y: position.y + direction.dy(),
        };
        let Ok(next_cell) = self.cell(next) else {
            return false;
        };
        if next_cell.terrain.is_obstructed() {
            return false;
        }
        next_cell.room_no == room_index as u8 + ROOM_OFFSET
    }

    /// C: mklev.c:bydoor()
    pub(super) fn next_to_door(&self, position: Coord) -> bool {
        [
            Coord {
                x: position.x - 1,
                y: position.y,
            },
            Coord {
                x: position.x + 1,
                y: position.y,
            },
            Coord {
                x: position.x,
                y: position.y - 1,
            },
            Coord {
                x: position.x,
                y: position.y + 1,
            },
        ]
        .into_iter()
        .any(|position| {
            self.cell(position)
                .is_ok_and(|cell| matches!(cell.terrain, Terrain::Door | Terrain::SecretDoor))
        })
    }

    /// C: mklev.c:okdoor()
    pub(crate) fn door_ok(&self, position: Coord) -> bool {
        let Ok(cell) = self.cell(position) else {
            return false;
        };
        if !matches!(
            cell.terrain,
            Terrain::HorizontalWall | Terrain::VerticalWall
        ) || self.next_to_door(position)
        {
            return false;
        }
        [
            Coord {
                x: position.x - 1,
                y: position.y,
            },
            Coord {
                x: position.x + 1,
                y: position.y,
            },
            Coord {
                x: position.x,
                y: position.y - 1,
            },
            Coord {
                x: position.x,
                y: position.y + 1,
            },
        ]
        .into_iter()
        .any(|position| {
            self.cell(position)
                .is_ok_and(|cell| !cell.terrain.is_obstructed())
        })
    }

    /// C: mklev.c:maybe_sdoor()
    fn maybe_secret_door(chance: i32, depth: i32, rng: &mut GameRng) -> bool {
        depth > 2 && rng.below(chance.max(2)) == 0
    }

    /// C: mklev.c:dodoor()
    pub(super) fn add_door(
        &mut self,
        room_index: usize,
        position: Coord,
        rng: &mut GameRng,
        hooks: &mut dyn CorridorHooks,
    ) {
        let context = hooks.door_context();
        let door_type = if Self::maybe_secret_door(8, context.depth, rng) {
            Terrain::SecretDoor
        } else {
            Terrain::Door
        };
        self.place_door(room_index, position, door_type, &context, rng, hooks);
    }

    /// C: mklev.c:dosdoor()
    fn place_door(
        &mut self,
        room_index: usize,
        position: Coord,
        mut door_type: Terrain,
        context: &DoorContext,
        rng: &mut GameRng,
        hooks: &mut dyn CorridorHooks,
    ) {
        let is_shop_door = !self
            .in_rooms(
                position.x,
                position.y,
                Some(crate::dungeon::level::RoomKind::Shop),
            )
            .is_empty();
        let cell = self
            .cell_mut(position)
            .expect("a door goes in a room's wall, which is on the map");
        // Avoid secret doors on already made doors.
        if !cell.terrain.is_wall() {
            door_type = Terrain::Door;
        }
        cell.terrain = door_type;
        if door_type == Terrain::Door {
            if rng.below(3) == 0 {
                cell.door_flags = if rng.below(5) == 0 {
                    D_ISOPEN
                } else if rng.below(6) == 0 {
                    D_LOCKED
                } else {
                    D_CLOSED
                };
                if cell.door_flags != D_ISOPEN
                    && !is_shop_door
                    && context.difficulty >= 5
                    && rng.below(25) == 0
                {
                    cell.door_flags |= D_TRAPPED;
                }
            } else {
                cell.door_flags = if is_shop_door { D_ISOPEN } else { D_NODOOR };
            }
            if context.rogue_level {
                cell.door_flags = D_NODOOR;
            }
            if cell.door_flags & D_TRAPPED != 0
                && context.difficulty >= 9
                && rng.below(5) == 0
                && !context.mimics_gone
            {
                cell.door_flags = D_NODOOR;
                hooks.door_mimic(self, rng, position);
            }
        } else {
            cell.door_flags = if is_shop_door || rng.below(5) == 0 {
                D_LOCKED
            } else {
                D_CLOSED
            };
            if !is_shop_door && context.difficulty >= 4 && rng.below(20) == 0 {
                cell.door_flags |= D_TRAPPED;
            }
        }
        self.add_door_record(
            crate::dungeon::level::RoomHandle::Room(room_index),
            position,
        );
    }

    /// C: mklev.c:add_door()
    /// C: mklev.c:alloc_doors()
    fn add_door_record(&mut self, reference: crate::dungeon::level::RoomHandle, position: Coord) {
        if self.doors.len() >= self.door_room {
            self.door_room += DOOR_ROOM_INCREMENT;
        }
        let room = self.room(reference).clone();
        if (0..room.door_count).any(|index| self.doors[room.first_door + index] == position) {
            return;
        }
        let first_door = if room.door_count == 0 {
            self.doors.len()
        } else {
            room.first_door
        };
        self.room_mut(reference).door_count += 1;
        self.doors.insert(first_door, position);
        self.room_mut(reference).first_door = first_door;
        for (index, other) in self.rooms.iter_mut().enumerate() {
            if crate::dungeon::level::RoomHandle::Room(index) != reference
                && other.door_count > 0
                && other.first_door >= first_door
            {
                other.first_door += 1;
            }
        }
        for (index, other) in self.subrooms.iter_mut().enumerate() {
            if crate::dungeon::level::RoomHandle::Subroom(index) != reference
                && other.door_count > 0
                && other.first_door >= first_door
            {
                other.first_door += 1;
            }
        }
    }

    /// Whether `position` is just outside `room`, next to its interior.
    /// C: sp_lev.c:shared_with_room()
    fn shared_with_room(
        &self,
        position: Coord,
        reference: crate::dungeon::level::RoomHandle,
    ) -> bool {
        let room_no = self.room_no(reference);
        let room = self.room(reference);
        let Ok(cell) = self.cell(position) else {
            return false;
        };
        if cell.room_no == room_no && !cell.edge {
            return false;
        }
        let in_room = |x: i16, y: i16| {
            self.cell(Coord { x, y })
                .is_ok_and(|cell| cell.room_no == room_no)
        };
        let Coord { x, y } = position;
        (in_room(x - 1, y) && x - 1 <= room.high_x)
            || (in_room(x + 1, y) && x + 1 >= room.low_x)
            || (in_room(x, y - 1) && y - 1 <= room.high_y)
            || (in_room(x, y + 1) && y + 1 >= room.low_y)
    }

    /// C: sp_lev.c:maybe_add_door()
    pub(super) fn maybe_add_door(
        &mut self,
        position: Coord,
        reference: crate::dungeon::level::RoomHandle,
    ) {
        let room_no = self.room_no(reference);
        let room = self.room(reference);
        let inside = !room.irregular && room.contains(position.x, position.y);
        if room.high_x >= 0
            && (inside
                || self
                    .cell(position)
                    .is_ok_and(|cell| cell.room_no == room_no)
                || self.shared_with_room(position, reference))
        {
            self.add_door_record(reference, position);
        }
    }

    /// C: sp_lev.c:add_doors_to_room()
    pub(crate) fn add_doors_to_room(&mut self, reference: crate::dungeon::level::RoomHandle) {
        let room = self.room(reference).clone();
        for x in room.low_x - 1..=room.high_x + 1 {
            for y in room.low_y - 1..=room.high_y + 1 {
                let position = Coord { x, y };
                if matches!(
                    self.cell(position)
                        .expect("a room's walls are on the map")
                        .terrain,
                    Terrain::Door | Terrain::SecretDoor
                ) {
                    self.maybe_add_door(position, reference);
                }
            }
        }
        for subroom in room.subrooms {
            self.add_doors_to_room(crate::dungeon::level::RoomHandle::Subroom(subroom));
        }
    }
}

impl Level {
    /// Whether a room square (not its edge) of room `room_index` is beside
    /// (`x`, `y`).
    /// C: mklev.c:cardinal_nextto_room()
    fn cardinal_next_to_room(&self, room_index: usize, x: i16, y: i16) -> bool {
        let room_number = room_index as u8 + ROOM_OFFSET;
        [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
            .into_iter()
            .any(|(x, y)| {
                crate::dungeon::level::is_on_map(x, y)
                    && self
                        .cell(Coord { x, y })
                        .is_ok_and(|cell| !cell.edge && cell.room_no == room_number)
            })
    }

    /// A spot for a niche in the top or bottom wall of room `room_index`:
    /// the wall position and the direction away from the room.
    /// C: mklev.c:place_niche()
    fn place_niche(&self, room_index: usize, rng: &mut GameRng) -> Option<(i16, Coord)> {
        let room = self.rooms[room_index].clone();
        let (dy, direction) = if rng.below(2) != 0 {
            (1, Direction::South)
        } else {
            (-1, Direction::North)
        };
        let far_door = self.find_door_position(room_index, &room, direction, rng)?;
        let (xx, yy) = (far_door.x, far_door.y);
        let terrain = |y: i16| {
            crate::dungeon::level::is_on_map(xx, y).then(|| {
                self.cell(Coord { x: xx, y })
                    .expect("is_on_map() was checked first")
                    .terrain
            })
        };
        let ok = terrain(yy + dy) == Some(Terrain::Stone)
            && terrain(yy - dy).is_some_and(|t| {
                // IS_POOL() and IS_FURNITURE()
                !t.is_pool_type() && !(Terrain::Stairs..=Terrain::Altar).contains(&t)
            })
            && self.cardinal_next_to_room(room_index, xx, yy);
        ok.then_some((dy, far_door))
    }
}

/// C `trap_engravings[]`: what is written in front of a trapped niche.
fn trap_engraving(trap_type: i32) -> Option<&'static str> {
    match trap_type {
        nethack_data::tables::ids::TRAPDOOR => Some("Vlad was here"),
        nethack_data::tables::ids::TELEP_TRAP | nethack_data::tables::ids::LEVEL_TELEP => {
            Some("ad aerarium")
        }
        _ => None,
    }
}

impl crate::game::Game {
    /// Runs `f` on the level and RNG taken out of the game, with the game as
    /// the corridor hooks.
    pub(super) fn with_corridor_hooks<R>(
        &mut self,
        f: impl FnOnce(&mut Level, &mut GameRng, &mut Self) -> R,
    ) -> R {
        let mut level = std::mem::take(&mut self.level);
        let mut rng = std::mem::replace(&mut self.rng, GameRng::new(0, 0));
        let result = f(&mut level, &mut rng, self);
        self.level = level;
        self.rng = rng;
        result
    }

    /// C: mklev.c:dosdoor()
    fn place_door_in_game(&mut self, room_index: usize, position: Coord, door_type: Terrain) {
        self.with_corridor_hooks(|level, rng, game| {
            let context = game.door_context();
            level.place_door(room_index, position, door_type, &context, rng, game);
        });
    }

    /// C: mklev.c:make_niches()
    pub(super) fn make_niches(&mut self) {
        let count = self.rng.roll((self.level.rooms.len() as i32 >> 1) + 1);
        let depth = self.topology.depth(self.hero.level);
        let mut may_place_teleporter = !self.level.no_teleport && depth > 15;
        let mut may_place_vampire = depth > 5 && depth < 25;
        for _ in 0..count {
            if may_place_teleporter && self.rng.below(6) == 0 {
                may_place_teleporter = false;
                self.make_niche(nethack_data::tables::ids::LEVEL_TELEP);
            } else if may_place_vampire && self.rng.below(6) == 0 {
                may_place_vampire = false;
                self.make_niche(nethack_data::tables::ids::TRAPDOOR);
            } else {
                self.make_niche(nethack_data::tables::ids::NO_TRAP);
            }
        }
    }

    /// A vault teleporter: a niche with a teleport trap.
    /// C: mklev.c:makevtele()
    pub(super) fn make_vault_teleporter(&mut self) {
        self.make_niche(nethack_data::tables::ids::TELEP_TRAP);
    }

    /// Makes a niche off an ordinary room, with a trap of `trap_type` (or
    /// none for `NO_TRAP`).
    /// C: mklev.c:makeniche()
    fn make_niche(&mut self, mut trap_type: i32) {
        use nethack_data::tables::ids::{
            CORPSTAT_FEMALE, NO_TRAP, RANDOM_CLASS, ROCKTRAP, S_HUMAN, SCR_TELEPORTATION,
        };
        for _ in 0..8 {
            let room_index = self.rng.below(self.level.rooms.len() as i32) as usize;
            let room = &self.level.rooms[room_index];
            if room.kind != crate::dungeon::level::RoomKind::Ordinary {
                continue;
            }
            if room.door_count == 1 && self.rng.below(5) != 0 {
                continue;
            }
            let Some((dy, Coord { x: xx, y: yy })) =
                self.level.place_niche(room_index, &mut self.rng)
            else {
                continue;
            };
            let niche = Coord { x: xx, y: yy + dy };
            if trap_type != NO_TRAP || self.rng.below(4) == 0 {
                self.level
                    .cell_mut(niche)
                    .expect("place_niche() found stone there, on the map")
                    .terrain = Terrain::SecretCorridor;
                if trap_type != NO_TRAP {
                    if matches!(
                        trap_type,
                        nethack_data::tables::ids::HOLE | nethack_data::tables::ids::TRAPDOOR
                    ) && !self.level.can_fall_through(&self.topology, self.hero.level)
                    {
                        trap_type = ROCKTRAP;
                    }
                    if let Some(index) = self.make_trap(niche, trap_type) {
                        if trap_type != ROCKTRAP {
                            self.level.traps[index].once = true;
                        }
                        if let Some(text) = trap_engraving(trap_type) {
                            self.make_engraving_at(
                                xx,
                                yy - dy,
                                text,
                                None,
                                0,
                                crate::action::engrave::DUST,
                            );
                            // Age it a little.
                            self.level
                                .wipe_engraving_at(&mut self.rng, xx, yy - dy, 5, false);
                        }
                    }
                }
                self.place_door_in_game(room_index, Coord { x: xx, y: yy }, Terrain::SecretDoor);
            } else {
                self.level
                    .cell_mut(niche)
                    .expect("place_niche() found stone there, on the map")
                    .terrain = Terrain::Corridor;
                if self.rng.below(7) != 0 {
                    let door = if self.rng.below(5) != 0 {
                        Terrain::SecretDoor
                    } else {
                        Terrain::Door
                    };
                    self.place_door_in_game(room_index, Coord { x: xx, y: yy }, door);
                } else {
                    // Inaccessible niches occasionally have iron bars.
                    if self.rng.below(5) == 0
                        && self
                            .level
                            .cell(Coord { x: xx, y: yy })
                            .is_ok_and(|cell| cell.terrain.is_wall())
                    {
                        self.set_terrain_if_allowed(xx, yy, Terrain::IronBars as i8);
                        if self.rng.below(3) != 0 {
                            let monster_type =
                                self.random_species_of_class(S_HUMAN, GenerationFlags::empty());
                            // Upstream bug UB-011 (docs/upstream-bugs.md):
                            // bug-compatible with C, which passes TRUE, that
                            // is CORPSTAT_FEMALE rather than CORPSTAT_INIT.
                            self.make_corpse_or_statue(
                                nethack_data::tables::ids::CORPSE,
                                monster_type,
                                xx,
                                yy + dy,
                                CORPSTAT_FEMALE,
                            );
                        }
                    }
                    if !self.level.no_teleport {
                        self.make_object_at(SCR_TELEPORTATION, xx, yy + dy, true, false);
                    }
                    if self.rng.below(3) == 0 {
                        self.make_random_object_at(RANDOM_CLASS, xx, yy + dy, true);
                    }
                }
            }
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's trap_engravings[] in mklev.c: a trap door's niche says "Vlad
    /// was here", a teleporter's "ad aerarium", and other traps' nothing.
    #[test]
    fn only_trap_doors_and_teleporters_have_niche_engravings() {
        for kind in 0..=25 {
            let expected = match kind {
                14 => Some("Vlad was here"),
                15 | 16 => Some("ad aerarium"),
                _ => None,
            };
            assert_eq!(trap_engraving(kind), expected, "trap {kind}");
        }
    }

    /// C's cardinal_nextto_room() in mklev.c: one of the four squares
    /// beside the spot is on the map, not an edge, and in the room.
    #[test]
    fn a_niche_must_be_beside_a_square_of_its_room() {
        let at = (10, 5);
        let cases = [
            ((11, 5), 3, false, true),
            ((10, 4), 3, false, true),
            ((9, 5), 3, false, true),
            ((10, 6), 3, false, true),
            ((11, 6), 3, false, false), // diagonal
            ((11, 5), 3, true, false),  // the room's edge
            ((11, 5), 4, false, false), // the next room
        ];
        for ((x, y), room_no, edge, beside) in cases {
            let mut level = Level::default();
            let cell = level.cell_mut(Coord { x, y }).expect("on the map");
            cell.room_no = room_no;
            cell.edge = edge;
            assert_eq!(
                level.cardinal_next_to_room(0, at.0, at.1),
                beside,
                "({x}, {y})"
            );
        }
        // Column 0 is off the map even if it says it is in the room.
        let mut level = Level::default();
        level
            .cell_mut(Coord { x: 0, y: 5 })
            .expect("in the array")
            .room_no = 3;
        assert!(!level.cardinal_next_to_room(0, 1, 5));
    }

    /// C's place_niche() in mklev.c: the square inside the room behind the
    /// niche's wall may not be IS_POOL() (pool, moat, water or a raised
    /// drawbridge) or furniture. The room is one square, so finddpos()
    /// draws nothing and either wall puts that square behind the niche.
    #[test]
    fn a_niche_is_not_placed_behind_water_or_a_raised_drawbridge() {
        let cases = [
            (Terrain::Room, true),
            (Terrain::Pool, false),
            (Terrain::Moat, false),
            (Terrain::Water, false),
            (Terrain::DrawbridgeUp, false),
            (Terrain::LavaPool, true),
            (Terrain::Fountain, false),
        ];
        for (terrain, placed) in cases {
            for seed in 0..4 {
                let mut level = Level::default();
                level.add_generated_room(10, 5, 10, 5, true);
                level.topologize();
                level
                    .cell_mut(Coord { x: 10, y: 5 })
                    .expect("on the map")
                    .terrain = terrain;
                let niche = level.place_niche(0, &mut GameRng::new(seed, seed));
                assert_eq!(niche.is_some(), placed, "{terrain:?}, seed {seed}");
            }
        }
    }

    #[test]
    fn doors_may_not_replace_secret_corridors() {
        let mut level = Level::default();
        let wall = Coord { x: 10, y: 10 };
        level.cell_mut(wall).expect("wall in bounds").terrain = Terrain::HorizontalWall;
        level
            .cell_mut(Coord { x: 10, y: 9 })
            .expect("neighbor in bounds")
            .terrain = Terrain::SecretCorridor;

        // C IS_OBSTRUCTED is `typ < POOL`, which includes SCORR, so the
        // only non-stone neighbor does not make this a usable door spot.
        assert!(!level.door_ok(wall));

        level
            .cell_mut(Coord { x: 10, y: 9 })
            .expect("neighbor in bounds")
            .terrain = Terrain::Corridor;
        assert!(level.door_ok(wall));
    }

    #[test]
    fn join_connects_two_rooms() {
        let mut level = Level::default();
        level.add_generated_room(2, 2, 7, 7, true);
        level.add_generated_room(20, 3, 25, 8, true);
        level.topologize();
        level.connected_room[..2].copy_from_slice(&[0, 1]);
        let connected = level.join(0, 1, false, &mut GameRng::new(1, 1));
        assert!(connected);
        assert_eq!(level.doors.len(), 2);
        assert_eq!(level.rooms[0].door_count, 1);
        assert_eq!(level.rooms[1].door_count, 1);
    }
}

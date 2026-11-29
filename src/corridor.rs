//! Corridor and door generation.

use crate::level::{COLNO, Coord, Level, ObjectKind, ROOM_OFFSET, ROWNO, Room, Terrain};
use crate::rng::GameRng;

const D_NODOOR: u8 = 0;
const D_ISOPEN: u8 = 2;
const D_LOCKED: u8 = 8;
const D_CLOSED: u8 = 4;
const D_TRAPPED: u8 = 16;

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
    pub fn makecorridors(&mut self, rng: &mut GameRng) {
        for a in 0..self.rooms.len().saturating_sub(1) {
            self.join(a, a + 1, false, rng);
            if rng.rn2(50) == 0 {
                break;
            }
        }
        for a in 0..self.rooms.len().saturating_sub(2) {
            if self.smeq[a] != self.smeq[a + 2] {
                self.join(a, a + 2, false, rng);
            }
        }
        for a in 0..self.rooms.len() {
            let mut any = true;
            for b in 0..self.rooms.len() {
                if self.smeq[a] != self.smeq[b] {
                    self.join(a, b, false, rng);
                    any = true;
                }
            }
            let _ = any;
        }
        if self.rooms.len() > 2 {
            for _ in 0..(rng.rn2(self.rooms.len() as u32) + 4) {
                let a = rng.rn2(self.rooms.len() as u32) as usize;
                let mut b = rng.rn2((self.rooms.len() - 2) as u32) as usize;
                if b >= a {
                    b += 2;
                }
                self.join(a, b, true, rng);
            }
        }
    }

    /// C: mklev.c:join()
    fn join(&mut self, a: usize, b: usize, nxcor: bool, rng: &mut GameRng) -> bool {
        let croom = self.rooms[a].clone();
        let troom = self.rooms[b].clone();
        if !croom.needjoining || !troom.needjoining {
            return false;
        }

        let (cc_dir, tt_dir) = if troom.lx > croom.hx {
            (Direction::East, Direction::West)
        } else if troom.hy < croom.ly {
            (Direction::North, Direction::South)
        } else if troom.hx < croom.lx {
            (Direction::West, Direction::East)
        } else {
            (Direction::South, Direction::North)
        };
        let Some(cc) = self.finddpos(a, &croom, cc_dir, rng) else {
            return false;
        };
        let Some(tt) = self.finddpos(b, &troom, tt_dir, rng) else {
            return false;
        };
        let dx = cc_dir.dx();
        let dy = cc_dir.dy();
        if nxcor
            && self
                .cell(Coord {
                    x: cc.x + dx,
                    y: cc.y + dy,
                })
                .is_ok_and(|cell| cell.terrain != Terrain::Stone)
        {
            return false;
        }

        let origin = Coord {
            x: cc.x + dx,
            y: cc.y + dy,
        };
        let destination = Coord {
            x: tt.x - dx,
            y: tt.y - dy,
        };
        let (dig_result, npoints) = self.dig_corridor(origin, destination, nxcor, rng);
        if npoints > 0 && (self.okdoor(cc) || !nxcor) {
            self.dodoor(a, cc, 1, rng);
        }
        if !dig_result {
            return false;
        }
        if self.okdoor(tt) || !nxcor {
            self.dodoor(b, tt, 1, rng);
        }
        let minimum = self.smeq[a].min(self.smeq[b]);
        self.smeq[a] = minimum;
        self.smeq[b] = minimum;
        true
    }

    /// C: sp_lev.c:dig_corridor()
    fn dig_corridor(
        &mut self,
        origin: Coord,
        destination: Coord,
        nxcor: bool,
        rng: &mut GameRng,
    ) -> (bool, usize) {
        let mut xx = origin.x;
        let mut yy = origin.y;
        let tx = destination.x;
        let ty = destination.y;
        if xx <= 0
            || yy <= 0
            || tx <= 0
            || ty <= 0
            || xx >= COLNO as i16
            || tx >= COLNO as i16
            || yy >= ROWNO as i16
            || ty >= ROWNO as i16
        {
            return (false, 0);
        }
        let mut dx = if tx > xx || ty > yy { 1 } else { -1 };
        let mut dy = if ty > yy { 1 } else { -1 };
        xx -= dx;
        yy -= dy;
        let mut npoints = 0;
        let mut cct = 0;

        while xx != tx || yy != ty {
            cct += 1;
            if cct > 500 || (nxcor && rng.rn2(35) == 0) {
                return (false, npoints);
            }
            xx += dx;
            yy += dy;
            if xx >= COLNO as i16 || xx <= 0 || yy <= 0 || yy >= ROWNO as i16 {
                return (false, npoints);
            }

            let terrain = self
                .cell(Coord { x: xx, y: yy })
                .expect("corridor position in bounds")
                .terrain;
            if terrain == Terrain::Stone {
                if !self.maybe_sdoor(100, 1, rng) {
                    npoints += 1;
                    self.cell_mut(Coord { x: xx, y: yy })
                        .expect("corridor position in bounds")
                        .terrain = Terrain::Corridor;
                } else {
                    npoints += 1;
                    self.cell_mut(Coord { x: xx, y: yy })
                        .expect("corridor position in bounds")
                        .terrain = Terrain::SecretCorridor;
                }
                if nxcor && rng.rn2(50) == 0 {
                    self.objects.push(crate::level::LevelObject {
                        kind: ObjectKind::Boulder,
                        position: Coord { x: xx, y: yy },
                    });
                }
            } else if terrain != Terrain::Corridor && terrain != Terrain::SecretCorridor {
                return (false, npoints);
            }

            let mut dix = (xx - tx).abs();
            let mut diy = (yy - ty).abs();
            if dix > diy && diy != 0 && rng.rn2((dix - diy + 1) as u32) == 0 {
                dix = 0;
            } else if diy > dix && dix != 0 && rng.rn2((diy - dix + 1) as u32) == 0 {
                diy = 0;
            }

            if dy != 0 && dix > diy {
                let ddx = if xx > tx { -1 } else { 1 };
                let next = Coord { x: xx + ddx, y: yy };
                if self.cell(next).is_ok_and(|cell| {
                    matches!(
                        cell.terrain,
                        Terrain::Stone | Terrain::Corridor | Terrain::SecretCorridor
                    )
                }) {
                    dx = ddx;
                    dy = 0;
                    continue;
                }
            } else if dx != 0 && diy > dix {
                let ddy = if yy > ty { -1 } else { 1 };
                let next = Coord { x: xx, y: yy + ddy };
                if self.cell(next).is_ok_and(|cell| {
                    matches!(
                        cell.terrain,
                        Terrain::Stone | Terrain::Corridor | Terrain::SecretCorridor
                    )
                }) {
                    dy = ddy;
                    dx = 0;
                    continue;
                }
            }

            let next = Coord {
                x: xx + dx,
                y: yy + dy,
            };
            if self.cell(next).is_ok_and(|cell| {
                matches!(
                    cell.terrain,
                    Terrain::Stone | Terrain::Corridor | Terrain::SecretCorridor
                )
            }) {
                continue;
            }
            if dx != 0 {
                dx = 0;
                dy = if ty < yy { -1 } else { 1 };
            } else {
                dy = 0;
                dx = if tx < xx { -1 } else { 1 };
            }
            let next = Coord {
                x: xx + dx,
                y: yy + dy,
            };
            if self.cell(next).is_ok_and(|cell| {
                matches!(
                    cell.terrain,
                    Terrain::Stone | Terrain::Corridor | Terrain::SecretCorridor
                )
            }) {
                continue;
            }
            dy = -dy;
            dx = -dx;
        }
        (true, npoints)
    }

    /// C: mklev.c:finddpos()
    fn finddpos(
        &self,
        room_index: usize,
        room: &Room,
        direction: Direction,
        rng: &mut GameRng,
    ) -> Option<Coord> {
        let (x1, x2, y1, y2) = match direction {
            Direction::North => (room.lx, room.hx, room.ly - 1, room.ly - 1),
            Direction::South => (room.lx, room.hx, room.hy + 1, room.hy + 1),
            Direction::West => (room.lx - 1, room.lx - 1, room.ly, room.hy),
            Direction::East => (room.hx + 1, room.hx + 1, room.ly, room.hy),
        };
        for _ in 0..20 {
            let x = if x2 > x1 {
                rng.rn1((x2 - x1 + 1) as u32, i32::from(x1)) as i16
            } else {
                x1
            };
            let y = if y2 > y1 {
                rng.rn1((y2 - y1 + 1) as u32, i32::from(y1)) as i16
            } else {
                y1
            };
            if self.finddpos_shift(room_index, room, direction, Coord { x, y }) {
                return Some(Coord { x, y });
            }
        }
        for x in x1..=x2 {
            for y in y1..=y2 {
                if self.finddpos_shift(room_index, room, direction, Coord { x, y }) {
                    return Some(Coord { x, y });
                }
            }
        }
        None
    }

    /// C: mklev.c:finddpos_shift()
    fn finddpos_shift(
        &self,
        room_index: usize,
        room: &Room,
        direction: Direction,
        position: Coord,
    ) -> bool {
        let direction = direction.opposite();
        if self.good_rm_wall_doorpos(room_index, room, direction, position) {
            return true;
        }
        if !room.irregular {
            return false;
        }
        let (dx, dy) = (direction.dx(), direction.dy());
        let mut x = position.x;
        let mut y = position.y;
        loop {
            let Ok(cell) = self.cell(Coord { x, y }) else {
                return false;
            };
            if !matches!(cell.terrain, Terrain::Stone | Terrain::Corridor) {
                return false;
            }
            x += dx;
            y += dy;
            if self.good_rm_wall_doorpos(room_index, room, direction, Coord { x, y }) {
                return true;
            }
            if x < room.lx || x > room.hx || y < room.ly || y > room.hy {
                return false;
            }
        }
    }

    /// C: mklev.c:good_rm_wall_doorpos()
    fn good_rm_wall_doorpos(
        &self,
        room_index: usize,
        room: &Room,
        direction: Direction,
        position: Coord,
    ) -> bool {
        if !room.needjoining {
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
        if self.bydoor(position) {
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
        cell.room_no == room_index as u8 + ROOM_OFFSET
    }

    /// C: mklev.c:bydoor()
    fn bydoor(&self, position: Coord) -> bool {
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
    fn okdoor(&self, position: Coord) -> bool {
        let Ok(cell) = self.cell(position) else {
            return false;
        };
        if !matches!(
            cell.terrain,
            Terrain::HorizontalWall | Terrain::VerticalWall
        ) || self.bydoor(position)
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
    fn maybe_sdoor(&self, chance: u32, depth: i16, rng: &mut GameRng) -> bool {
        depth > 2 && rng.rn2(chance.max(2)) == 0
    }

    /// C: mklev.c:dodoor()
    /// C: mklev.c:dosdoor()
    fn dodoor(&mut self, room_index: usize, position: Coord, depth: i16, rng: &mut GameRng) {
        let secret = self.maybe_sdoor(8, depth, rng);
        let mut door_type = if secret {
            Terrain::SecretDoor
        } else {
            Terrain::Door
        };
        let cell = self.cell_mut(position).expect("door position in bounds");
        // C dosdoor(): avoid secret doors on already made doors.
        if !cell.terrain.is_wall() {
            door_type = Terrain::Door;
        }
        cell.terrain = door_type;
        if door_type == Terrain::Door {
            if rng.rn2(3) == 0 {
                if rng.rn2(5) == 0 {
                    cell.doormask = D_ISOPEN;
                } else if rng.rn2(6) == 0 {
                    cell.doormask = D_LOCKED;
                } else {
                    cell.doormask = D_CLOSED;
                }
                if cell.doormask != D_ISOPEN && depth >= 5 && rng.rn2(25) == 0 {
                    cell.doormask |= D_TRAPPED;
                }
            } else {
                cell.doormask = D_NODOOR;
            }
        }
        self.add_door_record(room_index, position);
    }

    /// C: mklev.c:add_door()
    fn add_door_record(&mut self, room_index: usize, position: Coord) {
        let room = &mut self.rooms[room_index];
        if (0..room.doorct).any(|index| self.doors[room.fdoor + index] == position) {
            return;
        }
        if room.doorct == 0 {
            room.fdoor = self.doors.len();
        }
        room.doorct += 1;
        self.doors.insert(room.fdoor, position);
        let fdoor = self.rooms[room_index].fdoor;
        for (index, other) in self.rooms.iter_mut().enumerate() {
            if index != room_index && other.doorct > 0 && other.fdoor >= fdoor {
                other.fdoor += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn okdoor_treats_secret_corridor_as_obstructed() {
        let mut level = Level::default();
        let wall = Coord { x: 10, y: 10 };
        level.cell_mut(wall).expect("wall in bounds").terrain = Terrain::HorizontalWall;
        level
            .cell_mut(Coord { x: 10, y: 9 })
            .expect("neighbor in bounds")
            .terrain = Terrain::SecretCorridor;

        // C IS_OBSTRUCTED is `typ < POOL`, which includes SCORR, so the
        // only non-stone neighbor does not make this a usable door spot.
        assert!(!level.okdoor(wall));

        level
            .cell_mut(Coord { x: 10, y: 9 })
            .expect("neighbor in bounds")
            .terrain = Terrain::Corridor;
        assert!(level.okdoor(wall));
    }

    #[test]
    fn makecorridors_produces_corridor_cells_and_doors() {
        let mut level = Level::default();
        level.add_generated_room(2, 2, 7, 7, true);
        level.add_generated_room(15, 3, 20, 8, true);
        level.add_generated_room(30, 3, 35, 8, true);
        level.topologize();
        level.smeq.extend([0, 1, 2]);
        level.makecorridors(&mut GameRng::new(1, 1));

        assert_eq!(level.doors.len(), 6);
        let masks: Vec<u8> = level
            .doors
            .iter()
            .map(|position| level.cell(*position).expect("door cell").doormask)
            .collect();
        dbg!(&masks);
        assert_eq!(masks, [4, 0, 4, 0, 4, 0]);
        assert!(
            level
                .cells
                .iter()
                .any(|cell| matches!(cell.terrain, Terrain::Corridor | Terrain::SecretCorridor))
        );
    }

    #[test]
    fn join_connects_two_rooms() {
        let mut level = Level::default();
        level.add_generated_room(2, 2, 7, 7, true);
        level.add_generated_room(20, 3, 25, 8, true);
        level.topologize();
        level.smeq.extend([0, 1]);
        let connected = level.join(0, 1, false, &mut GameRng::new(1, 1));
        assert!(connected);
        assert_eq!(level.doors.len(), 2);
        assert_eq!(level.rooms[0].doorct, 1);
        assert_eq!(level.rooms[1].doorct, 1);
    }
}

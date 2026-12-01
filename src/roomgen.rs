//! Ordinary room generation and free-rectangle management.

use crate::level::{
    COLNO, Coord, Level, LevelError, MAX_ROOMS, ROOM_OFFSET, ROWNO, Room, RoomKind, Terrain,
};
use crate::rng::GameRng;

const XLIM: i16 = 4;

/// C `sizeof(struct mkroom)`, the same on every lane; an oracle test checks
/// it against C.
pub const MKROOM_C_SIZE: usize = 224;

/// Orders rooms by `lx` alone, as C does.
/// C: mklev.c:mkroom_cmp()
fn mkroom_cmp(a: &Room, b: &Room) -> i32 {
    if a.lx < b.lx {
        -1
    } else {
        i32::from(a.lx > b.lx)
    }
}
const YLIM: i16 = 3;

/// A free rectangle; the original C type is `NhRect`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rect {
    pub lx: i16,
    pub ly: i16,
    pub hx: i16,
    pub hy: i16,
}

/// C `n_rects`: the capacity rect.c allocates.
const N_RECTS: usize = COLNO * ROWNO / 30;

/// The list of rectangles not yet consumed by room generation: C's `rect`
/// array and `rect_cnt`. Slots at and past `count` keep whatever they last
/// held, because C reads them (upstream bug UB-003).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RectList {
    rects: [Rect; N_RECTS],
    count: usize,
}

impl Default for RectList {
    /// C: rect.c:init_rect()
    fn default() -> Self {
        let empty = Rect {
            lx: 0,
            ly: 0,
            hx: 0,
            hy: 0,
        };
        let mut rects = [empty; N_RECTS];
        rects[0] = Rect {
            lx: 0,
            ly: 0,
            hx: (COLNO - 1) as i16,
            hy: (ROWNO - 1) as i16,
        };
        Self { rects, count: 1 }
    }
}

impl RectList {
    /// C: rect.c:rnd_rect()
    fn random(&mut self, rng: &mut GameRng) -> Option<Rect> {
        if self.count == 0 {
            return None;
        }
        Some(self.rects[rng.rn2(self.count as i32) as usize])
    }

    /// C: rect.c:get_rect()
    fn get_rect(&self, other: &Rect) -> Option<Rect> {
        self.rects[..self.count].iter().copied().find(|rect| {
            other.lx >= rect.lx && other.ly >= rect.ly && other.hx <= rect.hx && other.hy <= rect.hy
        })
    }

    /// C: rect.c:get_rect_ind()
    fn get_rect_ind(&self, other: &Rect) -> Option<usize> {
        self.rects[..self.count]
            .iter()
            .position(|rect| rect == other)
    }

    /// C: rect.c:remove_rect()
    fn remove_rect(&mut self, other: &Rect) {
        if let Some(index) = self.get_rect_ind(other) {
            // C leaves the moved rectangle in its old slot too.
            self.count -= 1;
            self.rects[index] = self.rects[self.count];
        }
    }

    /// C: rect.c:add_rect()
    fn add_rect(&mut self, other: Rect) {
        // C reports "n_rects may be too small" with impossible() and drops
        // the rectangle.
        if self.count >= N_RECTS {
            return;
        }
        if self.get_rect(&other).is_none() {
            self.rects[self.count] = other;
            self.count += 1;
        }
    }

    /// C: rect.c:split_rects()
    fn split_rects(&mut self, first: &Rect, second: &Rect) {
        let old = *first;
        self.remove_rect(first);
        // Upstream bug UB-003 (docs/upstream-bugs.md): bug-compatible with C,
        // whose loop index is fixed before the recursive calls shrink the
        // list, so it can read slots past `count`.
        for index in (0..self.count).rev() {
            if let Some(intersection) = intersect(self.rects[index], *second) {
                self.split_rects(&self.rects[index].clone(), &intersection);
            }
        }

        if second.ly - old.ly - 1
            > (if old.hy < ROWNO as i16 - 1 {
                2 * YLIM
            } else {
                YLIM + 1
            }) + 4
        {
            let mut rect = old;
            rect.hy = second.ly - 2;
            self.add_rect(rect);
        }
        if second.lx - old.lx - 1
            > (if old.hx < COLNO as i16 - 1 {
                2 * XLIM
            } else {
                XLIM + 1
            }) + 4
        {
            let mut rect = old;
            rect.hx = second.lx - 2;
            self.add_rect(rect);
        }
        if old.hy - second.hy - 1 > (if old.ly > 0 { 2 * YLIM } else { YLIM + 1 }) + 4 {
            let mut rect = old;
            rect.ly = second.hy + 2;
            self.add_rect(rect);
        }
        if old.hx - second.hx - 1 > (if old.lx > 0 { 2 * XLIM } else { XLIM + 1 }) + 4 {
            let mut rect = old;
            rect.lx = second.hx + 2;
            self.add_rect(rect);
        }
    }
}

/// C: rect.c:intersect()
fn intersect(first: Rect, second: Rect) -> Option<Rect> {
    if second.lx > first.hx || second.ly > first.hy || second.hx < first.lx || second.hy < first.ly
    {
        return None;
    }
    let result = Rect {
        lx: second.lx.max(first.lx),
        ly: second.ly.max(first.ly),
        hx: second.hx.min(first.hx),
        hy: second.hy.min(first.hy),
    };
    (result.lx <= result.hx && result.ly <= result.hy).then_some(result)
}

impl Level {
    /// Generate ordinary rooms, corresponding to the non-themed `makerooms`
    /// and `create_room` paths in `mklev.c` and `sp_lev.c`.
    /// C: mklev.c:makerooms()
    pub fn make_rooms(&mut self, rng: &mut GameRng) -> Result<(), LevelError> {
        while self.rooms.len() < MAX_ROOMS - 1 {
            if self.rects.random(rng).is_none() {
                break;
            }
            if !self.create_room(rng)? {
                break;
            }
        }
        self.sort_rooms();
        self.topologize();
        Ok(())
    }

    /// C: sp_lev.c:create_room()
    pub fn create_room(&mut self, rng: &mut GameRng) -> Result<bool, LevelError> {
        let lit = rng.rnd(2) < 11 && rng.rn2(77) != 0;
        let mut attempts = 0;
        let mut candidate = None;

        // C `do { ... } while (++trycnt <= 100 && !r1)` makes 101 attempts.
        while attempts <= 100 {
            attempts += 1;
            let rect = match self.rects.random(rng) {
                Some(rect) => rect,
                None => return Ok(false),
            };
            let width = 2 + rng.rn2(if rect.hx - rect.lx > 28 { 12 } else { 8 }) as i16;
            let height = 2 + rng.rn2(4) as i16;
            let height = if width * height > 50 {
                50 / width
            } else {
                height
            };
            let xborder = if rect.lx > 0 && rect.hx < COLNO as i16 - 1 {
                2 * XLIM
            } else {
                XLIM + 1
            };
            let yborder = if rect.ly > 0 && rect.hy < ROWNO as i16 - 1 {
                2 * YLIM
            } else {
                YLIM + 1
            };
            if rect.hx - rect.lx < width + 3 + xborder || rect.hy - rect.ly < height + 3 + yborder {
                continue;
            }
            let xbase = rect.lx + if rect.lx > 0 { XLIM } else { 3 };
            let xabs = xbase
                + rng.rn2(
                    (rect.hx - if rect.lx > 0 { rect.lx } else { 3 } - width - xborder + 1) as i32,
                ) as i16;
            let ybase = rect.ly + if rect.ly > 0 { YLIM } else { 2 };
            let yabs = ybase
                + rng.rn2(
                    (rect.hy - if rect.ly > 0 { rect.ly } else { 2 } - height - yborder + 1) as i32,
                ) as i16;
            let (mut xabs, mut width, mut yabs, mut height) = (xabs, width, yabs, height);
            if rect.ly == 0
                && rect.hy >= ROWNO as i16 - 1
                && (self.rooms.is_empty() || rng.rn2(self.rooms.len() as i32) == 0)
                && yabs + height > ROWNO as i16 / 2
            {
                yabs = rng.rn1(3, 2) as i16;
                if self.rooms.len() < 4 && height > 1 {
                    height -= 1;
                }
            }
            if !self.check_room(&mut xabs, &mut width, &mut yabs, &mut height, rng) {
                continue;
            }
            candidate = Some((xabs, width + 1, yabs, height + 1, rect));
            break;
        }

        let Some((xabs, width, yabs, height, first)) = candidate else {
            return Ok(false);
        };
        let second = Rect {
            lx: xabs - 1,
            ly: yabs - 1,
            hx: xabs + width,
            hy: yabs + height,
        };
        self.rects.split_rects(&first, &second);
        self.smeq[self.rooms.len()] = self.rooms.len();
        self.add_generated_room(xabs, yabs, xabs + width - 1, yabs + height - 1, lit);
        Ok(true)
    }

    /// C: sp_lev.c:check_room()
    fn check_room(
        &self,
        lowx: &mut i16,
        ddx: &mut i16,
        lowy: &mut i16,
        ddy: &mut i16,
        rng: &mut GameRng,
    ) -> bool {
        let mut hix = *lowx + *ddx;
        let mut hiy = *lowy + *ddy;
        let xlim = XLIM;
        let ylim = YLIM;
        if *lowx < 3 {
            *lowx = 3;
        }
        if *lowy < 2 {
            *lowy = 2;
        }
        if hix > COLNO as i16 - 3 {
            hix = COLNO as i16 - 3;
        }
        if hiy > ROWNO as i16 - 3 {
            hiy = ROWNO as i16 - 3;
        }

        loop {
            if hix <= *lowx || hiy <= *lowy {
                return false;
            }
            let mut changed = false;
            for x in (*lowx - xlim)..=(hix + xlim) {
                if x <= 0 || x >= COLNO as i16 {
                    continue;
                }
                let start_y = (*lowy - ylim).max(0);
                let end_y = (hiy + ylim).min(ROWNO as i16 - 1);
                for y in start_y..=end_y {
                    if self
                        .cell(Coord { x, y })
                        .expect("room check in bounds")
                        .terrain
                        != Terrain::Stone
                    {
                        if rng.rn2(3) == 0 {
                            return false;
                        }
                        if x < *lowx {
                            *lowx = x + xlim + 1;
                        } else {
                            hix = x - xlim - 1;
                        }
                        if y < *lowy {
                            *lowy = y + ylim + 1;
                        } else {
                            hiy = y - ylim - 1;
                        }
                        changed = true;
                        break;
                    }
                }
                if changed {
                    break;
                }
            }
            if !changed {
                break;
            }
        }
        *ddx = hix - *lowx;
        *ddy = hiy - *lowy;
        true
    }

    /// C: mklev.c:add_room()
    /// C: mklev.c:do_room_or_subroom()
    pub fn add_generated_room(&mut self, lowx: i16, lowy: i16, hix: i16, hiy: i16, lit: bool) {
        let roomnoidx = self.rooms.len();
        for x in lowx - 1..=hix + 1 {
            for y in lowy - 1..=hiy + 1 {
                if lit {
                    self.cell_mut(Coord { x, y })
                        .expect("room perimeter in bounds")
                        .lit = true;
                }
            }
        }
        for x in lowx - 1..=hix + 1 {
            for y in [lowy - 1, hiy + 1] {
                let cell = self.cell_mut(Coord { x, y }).expect("room wall in bounds");
                cell.terrain = Terrain::HorizontalWall;
                cell.horizontal = true;
            }
        }
        for x in [lowx - 1, hix + 1] {
            for y in lowy..=hiy {
                let cell = self.cell_mut(Coord { x, y }).expect("room wall in bounds");
                cell.terrain = Terrain::VerticalWall;
                cell.horizontal = false;
            }
        }
        for x in lowx..=hix {
            for y in lowy..=hiy {
                self.cell_mut(Coord { x, y })
                    .expect("room interior in bounds")
                    .terrain = Terrain::Room;
            }
        }
        for (position, terrain) in [
            (
                Coord {
                    x: lowx - 1,
                    y: lowy - 1,
                },
                Terrain::TopLeftCorner,
            ),
            (
                Coord {
                    x: hix + 1,
                    y: lowy - 1,
                },
                Terrain::TopRightCorner,
            ),
            (
                Coord {
                    x: lowx - 1,
                    y: hiy + 1,
                },
                Terrain::BottomLeftCorner,
            ),
            (
                Coord {
                    x: hix + 1,
                    y: hiy + 1,
                },
                Terrain::BottomRightCorner,
            ),
        ] {
            self.cell_mut(position)
                .expect("room corner in bounds")
                .terrain = terrain;
        }
        self.rooms.push(Room {
            lx: lowx,
            hx: hix,
            ly: lowy,
            hy: hiy,
            kind: RoomKind::Ordinary,
            needjoining: true,
            irregular: false,
            roomnoidx,
            rlit: lit,
            doorct: 0,
            fdoor: 0,
            subrooms: Vec::new(),
        });
    }

    /// C: mklev.c:topologize()
    pub fn topologize(&mut self) {
        for room_index in 0..self.rooms.len() {
            let room = self.rooms[room_index].clone();
            let room_no = room_index as u8 + ROOM_OFFSET;
            for x in room.lx..=room.hx {
                for y in room.ly..=room.hy {
                    let cell = self
                        .cell_mut(Coord { x, y })
                        .expect("room interior in bounds");
                    cell.room_no = room_no;
                }
            }
            for x in room.lx - 1..=room.hx + 1 {
                for y in [room.ly - 1, room.hy + 1] {
                    let cell = self.cell_mut(Coord { x, y }).expect("room edge in bounds");
                    cell.edge = true;
                    if cell.room_no != 0 {
                        cell.room_no = 1;
                    } else {
                        cell.room_no = room_no;
                    }
                }
            }
            for x in [room.lx - 1, room.hx + 1] {
                for y in room.ly..=room.hy {
                    let cell = self.cell_mut(Coord { x, y }).expect("room edge in bounds");
                    cell.edge = true;
                    if cell.room_no != 0 {
                        cell.room_no = 1;
                    } else {
                        cell.room_no = room_no;
                    }
                }
            }
        }
    }

    /// C: mklev.c:sort_rooms()
    pub fn sort_rooms(&mut self) {
        // Upstream bug UB-002 (docs/upstream-bugs.md): bug-compatible with
        // C, which qsort()s by lx alone, so rooms with equal lx come out in
        // the platform's qsort() order (ADR 0007).
        crate::c_qsort::c_qsort(&mut self.rooms, MKROOM_C_SIZE, mkroom_cmp);
        // ri[old index] = new index, as C builds it.
        let mut ri = [0_usize; MAX_ROOMS + 1];
        for (index, room) in self.rooms.iter().enumerate() {
            ri[room.roomnoidx] = index;
        }
        // C starts at x = 1; column 0 is never part of a room.
        for cell in &mut self.cells[ROWNO..] {
            if cell.room_no >= ROOM_OFFSET && (cell.room_no as usize) < MAX_ROOMS + 1 {
                cell.room_no = ri[(cell.room_no - ROOM_OFFSET) as usize] as u8 + ROOM_OFFSET;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(crate::proptest_config())]

        /// After room generation every free rectangle is on the map and well
        /// formed. They are not all clear of rooms: upstream bug UB-003 can
        /// leave a free rectangle over a room, in C as here (seed
        /// 9047000814714325194).
        #[test]
        fn free_rectangles_stay_on_the_map(seed in any::<u64>()) {
            let mut level = Level::default();
            level.make_rooms(&mut GameRng::new(seed, 0)).expect("make rooms");
            let rects = &level.rects;
            prop_assert!(rects.count <= N_RECTS);
            for rect in &rects.rects[..rects.count] {
                prop_assert!(0 <= rect.lx && rect.lx <= rect.hx && rect.hx < COLNO as i16);
                prop_assert!(0 <= rect.ly && rect.ly <= rect.hy && rect.hy < ROWNO as i16);
            }
        }
    }

    #[test]
    fn make_rooms_produces_sorted_topology() {
        let mut level = Level::default();
        level
            .make_rooms(&mut GameRng::new(1, 1))
            .expect("generate ordinary rooms");
        assert!(!level.rooms.is_empty());
        assert!(level.rooms.windows(2).all(|pair| pair[0].lx <= pair[1].lx));
        assert!(level.rooms.iter().enumerate().all(|(index, _room)| {
            level.cells.iter().any(|cell| {
                cell.room_no == index as u8 + ROOM_OFFSET && cell.terrain == Terrain::Room
            })
        }));
    }
}

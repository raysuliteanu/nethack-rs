// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mklev.c, rect.c, mkmap.c and sp_lev.c.
// The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Alex Smith, 2017.
// Copyright (c) 1990 by Jean-Christophe Collet
// Copyright (c) J. C. Collet, M. Stephenson and D. Cohrs, 1992
// Copyright (c) 1989 by Jean-Christophe Collet
// NetHack may be freely redistributed.  See license for details.

//! Ordinary room generation and free-rectangle management.

use crate::dungeon::level::{
    COLNO, Level, LevelError, MAX_ROOMS, ROOM_OFFSET, ROWNO, Room, RoomKind, Terrain,
};
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;

const XLIM: i16 = 4;

/// C `sizeof(struct mkroom)`, the same on every lane; an oracle test checks
/// it against C.
pub const MKROOM_C_SIZE: usize = 224;

/// Orders rooms by `low_x` alone, as C does.
/// C: mklev.c:mkroom_cmp()
fn room_order(a: &Room, b: &Room) -> i32 {
    if a.low_x < b.low_x {
        -1
    } else {
        i32::from(a.low_x > b.low_x)
    }
}
const YLIM: i16 = 3;

/// A free rectangle; the original C type is `NhRect`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rect {
    /// C: lx
    pub low_x: i16,
    /// C: ly
    pub low_y: i16,
    /// C: hx
    pub high_x: i16,
    /// C: hy
    pub high_y: i16,
}

/// C `n_rects`: the capacity rect.c allocates.
const N_RECTS: usize = COLNO * ROWNO / 30;

/// The list of rectangles not yet consumed by room generation: C's `rect`
/// array and `rect_cnt`. Slots at and past `count` keep whatever they last
/// held, because C reads them (upstream bug UB-003).
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RectList {
    rects: [Rect; N_RECTS],
    count: usize,
}

impl Default for RectList {
    /// C: rect.c:init_rect()
    fn default() -> Self {
        let empty = Rect {
            low_x: 0,
            low_y: 0,
            high_x: 0,
            high_y: 0,
        };
        let mut rects = [empty; N_RECTS];
        rects[0] = Rect {
            low_x: 0,
            low_y: 0,
            high_x: (COLNO - 1) as i16,
            high_y: (ROWNO - 1) as i16,
        };
        Self { rects, count: 1 }
    }
}

impl RectList {
    /// C: rect.c:rnd_rect()
    pub(super) fn random(&mut self, rng: &mut GameRng) -> Option<Rect> {
        if self.count == 0 {
            return None;
        }
        Some(self.rects[rng.below(self.count as i32) as usize])
    }

    /// C: rect.c:get_rect()
    fn get_rect(&self, other: &Rect) -> Option<Rect> {
        self.rects[..self.count].iter().copied().find(|rect| {
            other.low_x >= rect.low_x
                && other.low_y >= rect.low_y
                && other.high_x <= rect.high_x
                && other.high_y <= rect.high_y
        })
    }

    /// C: rect.c:get_rect_ind()
    fn index_of_rect(&self, other: &Rect) -> Option<usize> {
        self.rects[..self.count]
            .iter()
            .position(|rect| rect == other)
    }

    /// C: rect.c:remove_rect()
    fn remove_rect(&mut self, other: &Rect) {
        if let Some(index) = self.index_of_rect(other) {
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
    fn split_rectangles(&mut self, first: &Rect, second: &Rect) {
        let old = *first;
        self.remove_rect(first);
        // Upstream bug UB-003 (docs/upstream-bugs.md): bug-compatible with C,
        // whose loop index is fixed before the recursive calls shrink the
        // list, so it can read slots past `count`.
        for index in (0..self.count).rev() {
            if let Some(intersection) = intersect(self.rects[index], *second) {
                self.split_rectangles(&self.rects[index].clone(), &intersection);
            }
        }

        if second.low_y - old.low_y - 1
            > (if old.high_y < ROWNO as i16 - 1 {
                2 * YLIM
            } else {
                YLIM + 1
            }) + 4
        {
            let mut rect = old;
            rect.high_y = second.low_y - 2;
            self.add_rect(rect);
        }
        if second.low_x - old.low_x - 1
            > (if old.high_x < COLNO as i16 - 1 {
                2 * XLIM
            } else {
                XLIM + 1
            }) + 4
        {
            let mut rect = old;
            rect.high_x = second.low_x - 2;
            self.add_rect(rect);
        }
        if old.high_y - second.high_y - 1 > (if old.low_y > 0 { 2 * YLIM } else { YLIM + 1 }) + 4 {
            let mut rect = old;
            rect.low_y = second.high_y + 2;
            self.add_rect(rect);
        }
        if old.high_x - second.high_x - 1 > (if old.low_x > 0 { 2 * XLIM } else { XLIM + 1 }) + 4 {
            let mut rect = old;
            rect.low_x = second.high_x + 2;
            self.add_rect(rect);
        }
    }
}

/// C: rect.c:intersect()
fn intersect(first: Rect, second: Rect) -> Option<Rect> {
    if second.low_x > first.high_x
        || second.low_y > first.high_y
        || second.high_x < first.low_x
        || second.high_y < first.low_y
    {
        return None;
    }
    let result = Rect {
        low_x: second.low_x.max(first.low_x),
        low_y: second.low_y.max(first.low_y),
        high_x: second.high_x.min(first.high_x),
        high_y: second.high_y.min(first.high_y),
    };
    (result.low_x <= result.high_x && result.low_y <= result.high_y).then_some(result)
}

/// The parameters of C's `room` record used by `build_room()`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RoomSpec {
    pub(crate) x: i16,
    pub(crate) y: i16,
    /// C: w
    pub(crate) width: i16,
    /// C: h
    pub(crate) height: i16,
    /// C: xalign
    pub(crate) x_align: i16,
    /// C: yalign
    pub(crate) y_align: i16,
    pub(crate) kind: RoomKind,
    pub(crate) chance: i16,
    /// C: rlit
    pub(crate) lit: i16,
    /// C: needfill
    pub(crate) fill: i8,
    pub(crate) joined: bool,
}

impl Default for RoomSpec {
    fn default() -> Self {
        Self {
            x: -1,
            y: -1,
            width: -1,
            height: -1,
            x_align: -1,
            y_align: -1,
            kind: RoomKind::Ordinary,
            chance: 100,
            lit: -1,
            fill: 0,
            joined: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CreatedRoom {
    Room(usize),
    Vault(Coord),
}

/// C: mkmap.c:litstate_rnd()
pub(crate) fn random_lit_state(lit_request: i16, depth: i32, rng: &mut GameRng) -> bool {
    if lit_request < 0 {
        rng.roll(1 + depth.abs()) < 11 && rng.below(77) != 0
    } else {
        lit_request != 0
    }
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

    /// Creates a completely random ordinary room on a depth-1 level.
    /// C: sp_lev.c:create_room()
    pub fn create_room(&mut self, rng: &mut GameRng) -> Result<bool, LevelError> {
        self.create_room_at_depth(rng, 1)
    }

    /// C: sp_lev.c:create_room()
    pub(super) fn create_room_at_depth(
        &mut self,
        rng: &mut GameRng,
        depth: i32,
    ) -> Result<bool, LevelError> {
        Ok(matches!(
            self.create_room_inner(rng, RoomSpec::default(), depth, false, false)?,
            Some(CreatedRoom::Room(_))
        ))
    }

    /// C: sp_lev.c:build_room()
    pub(crate) fn build_room_in(
        &mut self,
        rng: &mut GameRng,
        mut spec: RoomSpec,
        depth: i32,
        themed: bool,
        parent: Option<crate::dungeon::level::RoomHandle>,
    ) -> Result<Option<crate::dungeon::level::RoomHandle>, LevelError> {
        if spec.chance != 0 && rng.below(100) >= i32::from(spec.chance) {
            spec.kind = RoomKind::Ordinary;
        }
        let reference = if let Some(parent) = parent {
            self.create_subroom(rng, parent, spec, depth)
        } else {
            let Some(CreatedRoom::Room(index)) =
                self.create_room_inner(rng, spec, depth, themed, false)?
            else {
                return Ok(None);
            };
            Some(crate::dungeon::level::RoomHandle::Room(index))
        };
        let Some(reference) = reference else {
            return Ok(None);
        };
        self.topologize_by_reference(reference);
        let room = self.room_mut(reference);
        room.fill = spec.fill;
        room.needs_joining = spec.joined;
        Ok(Some(reference))
    }

    /// C: sp_lev.c:create_subroom()
    /// C: mklev.c:add_subroom()
    fn create_subroom(
        &mut self,
        rng: &mut GameRng,
        parent: crate::dungeon::level::RoomHandle,
        spec: RoomSpec,
        depth: i32,
    ) -> Option<crate::dungeon::level::RoomHandle> {
        let parent_room = self.room(parent).clone();
        let width = parent_room.high_x - parent_room.low_x + 1;
        let height = parent_room.high_y - parent_room.low_y + 1;
        if width < 4 || height < 4 {
            return None;
        }
        let mut w = spec.width;
        let mut h = spec.height;
        let mut x = spec.x;
        let mut y = spec.y;
        if w == -1 {
            w = rng.roll(i32::from(width - 3)) as i16;
        }
        if h == -1 {
            h = rng.roll(i32::from(height - 3)) as i16;
        }
        if x == -1 {
            x = rng.roll(i32::from(width - w)) as i16;
        }
        if y == -1 {
            y = rng.roll(i32::from(height - h)) as i16;
        }
        if x == 1 {
            x = 0;
        }
        if y == 1 {
            y = 0;
        }
        if x + w + 1 == width {
            x += 1;
        }
        if y + h + 1 == height {
            y += 1;
        }
        let lit = random_lit_state(spec.lit, depth, rng);
        let (left, top) = (parent_room.low_x + x, parent_room.low_y + y);
        let (right, bottom) = (left + w - 1, top + h - 1);
        for xx in left - 1..=right + 1 {
            for yy in top - 1..=bottom + 1 {
                if lit {
                    self.cell_mut(Coord { x: xx, y: yy })
                        .expect("the level scripts fit a subroom in its parent room, on the map")
                        .lit = true;
                }
            }
        }
        for xx in left - 1..=right + 1 {
            for yy in [top - 1, bottom + 1] {
                let cell = self
                    .cell_mut(Coord { x: xx, y: yy })
                    .expect("the level scripts fit a subroom in its parent room, on the map");
                cell.terrain = Terrain::HorizontalWall;
                cell.horizontal = true;
            }
        }
        for xx in [left - 1, right + 1] {
            for yy in top..=bottom {
                let cell = self
                    .cell_mut(Coord { x: xx, y: yy })
                    .expect("the level scripts fit a subroom in its parent room, on the map");
                cell.terrain = Terrain::VerticalWall;
                cell.horizontal = false;
            }
        }
        for xx in left..=right {
            for yy in top..=bottom {
                self.cell_mut(Coord { x: xx, y: yy })
                    .expect("the level scripts fit a subroom in its parent room, on the map")
                    .terrain = Terrain::Room;
            }
        }
        let index = self.subrooms.len();
        self.subrooms.push(Room {
            low_x: left,
            high_x: right,
            low_y: top,
            high_y: bottom,
            kind: spec.kind,
            original_kind: RoomKind::Ordinary,
            fill: 0,
            needs_joining: true,
            irregular: false,
            index: crate::dungeon::level::MAX_ROOMS + 1 + index,
            lit,
            door_count: 0,
            first_door: self.doors.len(),
            subrooms: Vec::new(),
        });
        let parent_room = self.room_mut(parent);
        parent_room.subrooms.push(index);
        parent_room.irregular = true;
        self.wallify(left - 1, top - 1, right + 1, bottom + 1);
        Some(crate::dungeon::level::RoomHandle::Subroom(index))
    }

    /// Adds the metadata for an irregular region whose terrain already exists.
    /// C: mklev.c:add_room()
    pub(crate) fn add_irregular_room(
        &mut self,
        bounds: Rect,
        kind: RoomKind,
        lit: bool,
        needs_fill: i8,
        joined: bool,
    ) -> usize {
        let index = self.add_special_room(
            bounds.low_x,
            bounds.low_y,
            bounds.high_x,
            bounds.high_y,
            false,
            kind,
            needs_fill,
            joined,
        );
        self.rooms[index].lit = lit;
        self.rooms[index].irregular = true;
        index
    }

    /// Adds a room whose terrain the caller makes, so without walls. Like C,
    /// `fill` and `needs_joining` are the caller's.
    /// C: mklev.c:add_room()
    /// C: mklev.c:do_room_or_subroom()
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn add_special_room(
        &mut self,
        mut left: i16,
        mut top: i16,
        mut right: i16,
        mut bottom: i16,
        lit: bool,
        kind: RoomKind,
        needs_fill: i8,
        joined: bool,
    ) -> usize {
        // Locations might bump level edges in wall-less rooms.
        if left == 0 {
            left += 1;
        }
        if top == 0 {
            top += 1;
        }
        if right >= COLNO as i16 - 1 {
            right = COLNO as i16 - 2;
        }
        if bottom >= ROWNO as i16 - 1 {
            bottom = ROWNO as i16 - 2;
        }
        if lit {
            for x in left - 1..=right + 1 {
                for y in top - 1..=bottom + 1 {
                    self.cell_mut(Coord { x, y })
                        .expect("the clamps above keep the room and its walls on the map")
                        .lit = true;
                }
            }
        }
        let new_room = self.rooms.len();
        self.rooms.push(Room {
            low_x: left,
            high_x: right,
            low_y: top,
            high_y: bottom,
            kind,
            original_kind: RoomKind::Ordinary,
            fill: needs_fill,
            needs_joining: joined,
            irregular: false,
            index: new_room,
            lit,
            door_count: 0,
            first_door: self.doors.len(),
            subrooms: Vec::new(),
        });
        new_room
    }

    /// The `create_vault()` macro: reserve a 2 by 2 room, but do not add it
    /// to `rooms` until `generate_level()`'s vault step.
    /// C: sp_lev.c:create_room()
    pub(super) fn create_vault(
        &mut self,
        rng: &mut GameRng,
        depth: i32,
    ) -> Result<Option<Coord>, LevelError> {
        let spec = RoomSpec {
            width: 2,
            height: 2,
            lit: 1,
            ..RoomSpec::default()
        };
        let Some(CreatedRoom::Vault(position)) =
            self.create_room_inner(rng, spec, depth, false, true)?
        else {
            return Ok(None);
        };
        Ok(Some(position))
    }

    /// C: sp_lev.c:create_room()
    fn create_room_inner(
        &mut self,
        rng: &mut GameRng,
        spec: RoomSpec,
        depth: i32,
        themed: bool,
        vault: bool,
    ) -> Result<Option<CreatedRoom>, LevelError> {
        const SPLEV_LEFT: i16 = 1;
        const SPLEV_CENTER: i16 = 3;
        const SPLEV_RIGHT: i16 = 5;
        const TOP: i16 = 1;
        const BOTTOM: i16 = 5;

        let lit = random_lit_state(spec.lit, depth, rng);
        let limit_x = XLIM + i16::from(vault);
        let limit_y = YLIM + i16::from(vault);
        let mut candidate = None;

        // C `do { ... } while (++trycnt <= 100 && !r1)` makes 101 attempts.
        for _ in 0..=100 {
            let mut room_width = spec.width;
            let mut room_height = spec.height;
            let mut grid_x = spec.x;
            let mut grid_y = spec.y;
            let mut align_x = spec.x_align;
            let mut align_y = spec.y_align;
            let first;
            let second;
            let mut left;
            let mut top;

            if (grid_x < 0 && grid_y < 0 && room_width < 0 && align_x < 0 && align_y < 0) || vault {
                let Some(rect) = self.rects.random(rng) else {
                    return Ok(None);
                };
                first = rect;
                let (mut dx, mut dy) = if vault {
                    (1, 1)
                } else {
                    let dx =
                        2 + rng.below(if rect.high_x - rect.low_x > 28 { 12 } else { 8 }) as i16;
                    let mut dy = 2 + rng.below(4) as i16;
                    if dx * dy > 50 {
                        dy = 50 / dx;
                    }
                    (dx, dy)
                };
                let border_x = if rect.low_x > 0 && rect.high_x < COLNO as i16 - 1 {
                    2 * limit_x
                } else {
                    limit_x + 1
                };
                let border_y = if rect.low_y > 0 && rect.high_y < ROWNO as i16 - 1 {
                    2 * limit_y
                } else {
                    limit_y + 1
                };
                if rect.high_x - rect.low_x < dx + 3 + border_x
                    || rect.high_y - rect.low_y < dy + 3 + border_y
                {
                    continue;
                }
                left = rect.low_x
                    + if rect.low_x > 0 { limit_x } else { 3 }
                    + rng.below(
                        (rect.high_x - if rect.low_x > 0 { rect.low_x } else { 3 } - dx - border_x
                            + 1) as i32,
                    ) as i16;
                top = rect.low_y
                    + if rect.low_y > 0 { limit_y } else { 2 }
                    + rng.below(
                        (rect.high_y - if rect.low_y > 0 { rect.low_y } else { 2 } - dy - border_y
                            + 1) as i32,
                    ) as i16;
                if rect.low_y == 0
                    && rect.high_y >= ROWNO as i16 - 1
                    && (self.rooms.is_empty() || rng.below(self.rooms.len() as i32) == 0)
                    && top + dy > ROWNO as i16 / 2
                {
                    top = rng.range(3, 2) as i16;
                    if self.rooms.len() < 4 && dy > 1 {
                        dy -= 1;
                    }
                }
                if !self.check_room(&mut left, &mut dx, &mut top, &mut dy, rng, vault, themed) {
                    continue;
                }
                room_width = dx + 1;
                room_height = dy + 1;
                second = Rect {
                    low_x: left - 1,
                    low_y: top - 1,
                    high_x: left + room_width,
                    high_y: top + room_height,
                };
            } else {
                let mut place_at_random = 0;
                if grid_x < 0 && grid_y < 0 {
                    grid_x = rng.roll(5) as i16;
                    grid_y = rng.roll(5) as i16;
                    place_at_random = 1;
                }
                if room_width < 0 || room_height < 0 {
                    room_width = rng.range(15, 3) as i16;
                    room_height = rng.range(8, 2) as i16;
                }
                if align_x == -1 {
                    align_x = rng.roll(3) as i16;
                }
                if align_y == -1 {
                    align_y = rng.roll(3) as i16;
                }
                left = ((grid_x - 1) * COLNO as i16) / 5 + 1;
                top = ((grid_y - 1) * ROWNO as i16) / 5 + 1;
                match align_x {
                    SPLEV_RIGHT => left += COLNO as i16 / 5 - room_width,
                    SPLEV_CENTER => left += (COLNO as i16 / 5 - room_width) / 2,
                    SPLEV_LEFT => {}
                    _ => {}
                }
                match align_y {
                    BOTTOM => top += ROWNO as i16 / 5 - room_height,
                    SPLEV_CENTER => top += (ROWNO as i16 / 5 - room_height) / 2,
                    TOP => {}
                    _ => {}
                }
                if left + room_width - 1 > COLNO as i16 - 2 {
                    left = COLNO as i16 - room_width - 3;
                }
                left = left.max(2);
                if top + room_height - 1 > ROWNO as i16 - 2 {
                    top = ROWNO as i16 - room_height - 3;
                }
                top = top.max(2);
                second = Rect {
                    low_x: left - 1,
                    low_y: top - 1,
                    high_x: left + room_width + place_at_random,
                    high_y: top + room_height + place_at_random,
                };
                let Some(rect) = self.rects.get_rect(&second) else {
                    continue;
                };
                first = rect;
                let mut dx = room_width;
                let mut dy = room_height;
                if !self.check_room(&mut left, &mut dx, &mut top, &mut dy, rng, vault, themed) {
                    continue;
                }
            }
            candidate = Some((left, room_width, top, room_height, first, second));
            break;
        }

        let Some((left, width, top, height, first, second)) = candidate else {
            return Ok(None);
        };
        self.rects.split_rectangles(&first, &second);
        if vault {
            return Ok(Some(CreatedRoom::Vault(Coord { x: left, y: top })));
        }
        self.connected_room[self.rooms.len()] = self.rooms.len();
        let index = self.rooms.len();
        self.add_generated_room_of_kind(
            left,
            top,
            left + width - 1,
            top + height - 1,
            lit,
            spec.kind,
        );
        Ok(Some(CreatedRoom::Room(index)))
    }

    /// C: sp_lev.c:check_room()
    #[allow(clippy::too_many_arguments)]
    pub(super) fn check_room(
        &self,
        left: &mut i16,
        out_x: &mut i16,
        top: &mut i16,
        out_y: &mut i16,
        rng: &mut GameRng,
        vault: bool,
        themed: bool,
    ) -> bool {
        let original = (*left, *out_x, *top, *out_y);
        let mut right = *left + *out_x;
        let mut bottom = *top + *out_y;
        let limit_x = XLIM + i16::from(vault);
        let limit_y = YLIM + i16::from(vault);
        *left = (*left).max(3);
        *top = (*top).max(2);
        right = right.min(COLNO as i16 - 3);
        bottom = bottom.min(ROWNO as i16 - 3);
        let all_changed = |left, out_x, top, out_y| {
            original.0 != left && original.1 != out_x && original.2 != top && original.3 != out_y
        };

        'check: loop {
            if right <= *left || bottom <= *top {
                return false;
            }
            if themed && all_changed(*left, *out_x, *top, *out_y) {
                return false;
            }
            for x in (*left - limit_x)..=(right + limit_x) {
                if x <= 0 || x >= COLNO as i16 {
                    continue;
                }
                let start_y = (*top - limit_y).max(0);
                let end_y = (bottom + limit_y).min(ROWNO as i16 - 1);
                for y in start_y..=end_y {
                    if self
                        .cell(Coord { x, y })
                        .expect("the loop skips columns off the map and clamps the rows to it")
                        .terrain
                        != Terrain::Stone
                    {
                        if rng.below(3) == 0 || themed {
                            return false;
                        }
                        if x < *left {
                            *left = x + limit_x + 1;
                        } else {
                            right = x - limit_x - 1;
                        }
                        if y < *top {
                            *top = y + limit_y + 1;
                        } else {
                            bottom = y - limit_y - 1;
                        }
                        continue 'check;
                    }
                }
            }
            break;
        }
        if themed && all_changed(*left, *out_x, *top, *out_y) {
            return false;
        }
        *out_x = right - *left;
        *out_y = bottom - *top;
        true
    }

    /// C: mklev.c:add_room()
    /// C: mklev.c:do_room_or_subroom()
    pub fn add_generated_room(&mut self, left: i16, top: i16, right: i16, bottom: i16, lit: bool) {
        self.add_generated_room_of_kind(left, top, right, bottom, lit, RoomKind::Ordinary);
    }

    /// C: mklev.c:add_room()
    /// C: mklev.c:do_room_or_subroom()
    pub(super) fn add_generated_room_of_kind(
        &mut self,
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
        lit: bool,
        kind: RoomKind,
    ) {
        let new_room = self.rooms.len();
        for x in left - 1..=right + 1 {
            for y in top - 1..=bottom + 1 {
                if lit {
                    self.cell_mut(Coord { x, y })
                        .expect("check_room() kept the room and its walls on the map")
                        .lit = true;
                }
            }
        }
        for x in left - 1..=right + 1 {
            for y in [top - 1, bottom + 1] {
                let cell = self
                    .cell_mut(Coord { x, y })
                    .expect("check_room() kept the room and its walls on the map");
                cell.terrain = Terrain::HorizontalWall;
                cell.horizontal = true;
            }
        }
        for x in [left - 1, right + 1] {
            for y in top..=bottom {
                let cell = self
                    .cell_mut(Coord { x, y })
                    .expect("check_room() kept the room and its walls on the map");
                cell.terrain = Terrain::VerticalWall;
                cell.horizontal = false;
            }
        }
        for x in left..=right {
            for y in top..=bottom {
                self.cell_mut(Coord { x, y })
                    .expect("check_room() kept the room and its walls on the map")
                    .terrain = Terrain::Room;
            }
        }
        for (position, terrain) in [
            (
                Coord {
                    x: left - 1,
                    y: top - 1,
                },
                Terrain::TopLeftCorner,
            ),
            (
                Coord {
                    x: right + 1,
                    y: top - 1,
                },
                Terrain::TopRightCorner,
            ),
            (
                Coord {
                    x: left - 1,
                    y: bottom + 1,
                },
                Terrain::BottomLeftCorner,
            ),
            (
                Coord {
                    x: right + 1,
                    y: bottom + 1,
                },
                Terrain::BottomRightCorner,
            ),
        ] {
            self.cell_mut(position)
                .expect("check_room() kept the room and its walls on the map")
                .terrain = terrain;
        }
        self.rooms.push(Room {
            low_x: left,
            high_x: right,
            low_y: top,
            high_y: bottom,
            kind,
            original_kind: RoomKind::Ordinary,
            fill: 0,
            needs_joining: true,
            irregular: false,
            index: new_room,
            lit,
            door_count: 0,
            first_door: self.doors.len(),
            subrooms: Vec::new(),
        });
    }

    /// C: mklev.c:topologize()
    pub fn topologize(&mut self) {
        for room_index in 0..self.rooms.len() {
            self.topologize_room(room_index);
        }
    }

    /// C: mklev.c:topologize()
    fn topologize_room(&mut self, room_index: usize) {
        let room = self.rooms[room_index].clone();
        let room_no = room_index as u8 + ROOM_OFFSET;
        for x in room.low_x..=room.high_x {
            for y in room.low_y..=room.high_y {
                let cell = self
                    .cell_mut(Coord { x, y })
                    .expect("a new room and its walls are on the map");
                cell.room_no = room_no;
            }
        }
        for x in room.low_x - 1..=room.high_x + 1 {
            for y in [room.low_y - 1, room.high_y + 1] {
                let cell = self
                    .cell_mut(Coord { x, y })
                    .expect("a new room and its walls are on the map");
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
                    .expect("a new room and its walls are on the map");
                cell.edge = true;
                if cell.room_no != 0 {
                    cell.room_no = 1;
                } else {
                    cell.room_no = room_no;
                }
            }
        }
    }

    /// C: mklev.c:sort_rooms()
    pub fn sort_rooms(&mut self) {
        // Upstream bug UB-002 (docs/upstream-bugs.md): bug-compatible with
        // C, which qsort()s by lx alone, so rooms with equal lx come out in
        // the platform's qsort() order (ADR 0007).
        nethack_data::support::c_qsort::c_qsort(&mut self.rooms, MKROOM_C_SIZE, room_order);
        // ri[old index] = new index, as C builds it.
        let mut new_index = [0_usize; MAX_ROOMS + 1];
        for (index, room) in self.rooms.iter().enumerate() {
            new_index[room.index] = index;
        }
        // C starts at x = 1; column 0 is never part of a room.
        for cell in &mut self.cells[ROWNO..] {
            if cell.room_no >= ROOM_OFFSET && (cell.room_no as usize) < MAX_ROOMS + 1 {
                cell.room_no = new_index[(cell.room_no - ROOM_OFFSET) as usize] as u8 + ROOM_OFFSET;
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
                prop_assert!(0 <= rect.low_x && rect.low_x <= rect.high_x && rect.high_x < COLNO as i16);
                prop_assert!(0 <= rect.low_y && rect.low_y <= rect.high_y && rect.high_y < ROWNO as i16);
            }
        }
    }

    fn rect(low_x: i16, low_y: i16, high_x: i16, high_y: i16) -> Rect {
        Rect {
            low_x,
            low_y,
            high_x,
            high_y,
        }
    }

    /// C's intersect() in rect.c: the overlap of two rectangles, edges
    /// included, or none.
    #[test]
    fn rectangles_intersect_where_they_overlap() {
        let a = rect(10, 5, 20, 10);
        let cases = [
            (rect(15, 7, 25, 15), Some(rect(15, 7, 20, 10))),
            (rect(0, 0, 79, 20), Some(a)),
            (rect(12, 6, 13, 7), Some(rect(12, 6, 13, 7))),
            (rect(20, 10, 30, 12), Some(rect(20, 10, 20, 10))),
            (rect(21, 5, 30, 10), None),
            (rect(10, 11, 20, 12), None),
            (rect(0, 0, 9, 20), None),
            (rect(0, 0, 79, 4), None),
        ];
        for (other, overlap) in cases {
            assert_eq!(intersect(a, other), overlap, "{other:?}");
        }
    }

    /// C's add_rect(), get_rect() and remove_rect() in rect.c: a rectangle
    /// inside one already free is not added, and removing one moves the
    /// last into its place.
    #[test]
    fn free_rectangles_are_added_only_when_new_and_removed_by_swapping() {
        let mut list = RectList::default();
        assert_eq!(list.rects[..list.count], [rect(0, 0, 79, 20)]);
        list.add_rect(rect(10, 5, 20, 10));
        assert_eq!(list.count, 1, "inside the whole map");
        assert_eq!(list.get_rect(&rect(5, 5, 6, 6)), Some(rect(0, 0, 79, 20)));
        list.remove_rect(&rect(1, 1, 2, 2));
        assert_eq!(list.count, 1, "only an equal rectangle is removed");
        list.remove_rect(&rect(0, 0, 79, 20));
        assert_eq!(list.count, 0);
        assert_eq!(list.get_rect(&rect(5, 5, 6, 6)), None);
        for r in [rect(0, 0, 9, 9), rect(20, 0, 29, 9), rect(40, 0, 49, 9)] {
            list.add_rect(r);
        }
        list.add_rect(rect(21, 1, 22, 2));
        assert_eq!(list.count, 3);
        list.remove_rect(&rect(0, 0, 9, 9));
        assert_eq!(
            list.rects[..list.count],
            [rect(40, 0, 49, 9), rect(20, 0, 29, 9)]
        );
    }

    /// C's split_rects() in rect.c: taking a room out of a free rectangle
    /// leaves the parts above, left of, below and right of it that are
    /// big enough, with a smaller margin needed against the map's edge.
    #[test]
    fn splitting_free_rectangles_keeps_the_big_enough_parts() {
        let mut list = RectList::default();
        let whole = rect(0, 0, 79, 20);
        // Above: 5 - 0 - 1 = 4 rows is not more than YLIM + 1 + 4 = 8; left:
        // 9 columns is not more than XLIM + 1 + 4 = 9. Below: 9 rows, and
        // right: 58 columns, are kept.
        list.split_rectangles(&whole, &rect(10, 5, 20, 10));
        assert_eq!(
            list.rects[..list.count],
            [rect(0, 12, 79, 20), rect(22, 0, 79, 20)]
        );
        // From the right part: left 17 > 9, below 13 > 8, and right
        // 33 > 2 * XLIM + 4 = 12 since this part does not start at column 0.
        let right = rect(22, 0, 79, 20);
        list.split_rectangles(&right, &rect(40, 2, 45, 6));
        assert_eq!(
            list.rects[..list.count],
            [
                rect(0, 12, 79, 20),
                rect(22, 0, 38, 20),
                rect(22, 8, 79, 20),
                rect(47, 0, 79, 20),
            ]
        );
    }

    #[test]
    fn make_rooms_produces_sorted_topology() {
        let mut level = Level::default();
        level
            .make_rooms(&mut GameRng::new(1, 1))
            .expect("generate ordinary rooms");
        assert!(!level.rooms.is_empty());
        assert!(
            level
                .rooms
                .windows(2)
                .all(|pair| pair[0].low_x <= pair[1].low_x)
        );
        assert!(level.rooms.iter().enumerate().all(|(index, _room)| {
            level.cells.iter().any(|cell| {
                cell.room_no == index as u8 + ROOM_OFFSET && cell.terrain == Terrain::Room
            })
        }));
    }
}

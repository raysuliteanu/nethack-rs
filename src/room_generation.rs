//! Ordinary room generation and free-rectangle management.

use crate::level::{
    COLNO, Coord, Level, LevelError, MAX_ROOMS, ROOM_OFFSET, ROWNO, Room, RoomKind, Terrain,
};
use crate::rng::GameRng;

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
pub struct RectList {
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
    pub(crate) fn random(&mut self, rng: &mut GameRng) -> Option<Rect> {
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
    pub x: i16,
    pub y: i16,
    /// C: w
    pub width: i16,
    /// C: h
    pub height: i16,
    /// C: xalign
    pub x_align: i16,
    /// C: yalign
    pub y_align: i16,
    pub kind: RoomKind,
    pub chance: i16,
    /// C: rlit
    pub lit: i16,
    /// C: needfill
    pub fill: i8,
    pub joined: bool,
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
pub(crate) enum CreatedRoom {
    Room(usize),
    Vault(Coord),
}

/// C: mkmap.c:litstate_rnd()
pub(crate) fn random_lit_state(litstate: i16, depth: i32, rng: &mut GameRng) -> bool {
    if litstate < 0 {
        rng.roll(1 + depth.abs()) < 11 && rng.below(77) != 0
    } else {
        litstate != 0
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
    pub(crate) fn create_room_at_depth(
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
        parent: Option<crate::level::RoomRef>,
    ) -> Result<Option<crate::level::RoomRef>, LevelError> {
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
            Some(crate::level::RoomRef::Room(index))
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
        parent: crate::level::RoomRef,
        spec: RoomSpec,
        depth: i32,
    ) -> Option<crate::level::RoomRef> {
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
        let (lx, ly) = (parent_room.low_x + x, parent_room.low_y + y);
        let (hx, hy) = (lx + w - 1, ly + h - 1);
        for xx in lx - 1..=hx + 1 {
            for yy in ly - 1..=hy + 1 {
                if lit {
                    self.cell_mut(Coord { x: xx, y: yy })
                        .expect("subroom perimeter")
                        .lit = true;
                }
            }
        }
        for xx in lx - 1..=hx + 1 {
            for yy in [ly - 1, hy + 1] {
                let cell = self.cell_mut(Coord { x: xx, y: yy }).expect("subroom wall");
                cell.terrain = Terrain::HorizontalWall;
                cell.horizontal = true;
            }
        }
        for xx in [lx - 1, hx + 1] {
            for yy in ly..=hy {
                let cell = self.cell_mut(Coord { x: xx, y: yy }).expect("subroom wall");
                cell.terrain = Terrain::VerticalWall;
                cell.horizontal = false;
            }
        }
        for xx in lx..=hx {
            for yy in ly..=hy {
                self.cell_mut(Coord { x: xx, y: yy })
                    .expect("subroom interior")
                    .terrain = Terrain::Room;
            }
        }
        let index = self.subrooms.len();
        self.subrooms.push(Room {
            low_x: lx,
            high_x: hx,
            low_y: ly,
            high_y: hy,
            kind: spec.kind,
            original_kind: RoomKind::Ordinary,
            fill: 0,
            needs_joining: true,
            irregular: false,
            room_index: crate::level::MAX_ROOMS + 1 + index,
            lit,
            door_count: 0,
            first_door: self.doors.len(),
            subrooms: Vec::new(),
        });
        let parent_room = self.room_mut(parent);
        parent_room.subrooms.push(index);
        parent_room.irregular = true;
        self.wallify(lx - 1, ly - 1, hx + 1, hy + 1);
        Some(crate::level::RoomRef::Subroom(index))
    }

    /// Adds the metadata for an irregular region whose terrain already exists.
    /// C: mklev.c:add_room()
    pub(crate) fn add_irregular_room(
        &mut self,
        bounds: Rect,
        kind: RoomKind,
        lit: bool,
        needfill: i8,
        joined: bool,
    ) -> usize {
        let index = self.add_special_room(
            bounds.low_x,
            bounds.low_y,
            bounds.high_x,
            bounds.high_y,
            false,
            kind,
            needfill,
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
        mut lowx: i16,
        mut lowy: i16,
        mut hix: i16,
        mut hiy: i16,
        lit: bool,
        kind: RoomKind,
        needfill: i8,
        joined: bool,
    ) -> usize {
        // Locations might bump level edges in wall-less rooms.
        if lowx == 0 {
            lowx += 1;
        }
        if lowy == 0 {
            lowy += 1;
        }
        if hix >= COLNO as i16 - 1 {
            hix = COLNO as i16 - 2;
        }
        if hiy >= ROWNO as i16 - 1 {
            hiy = ROWNO as i16 - 2;
        }
        if lit {
            for x in lowx - 1..=hix + 1 {
                for y in lowy - 1..=hiy + 1 {
                    self.cell_mut(Coord { x, y }).expect("room in bounds").lit = true;
                }
            }
        }
        let roomnoidx = self.rooms.len();
        self.rooms.push(Room {
            low_x: lowx,
            high_x: hix,
            low_y: lowy,
            high_y: hiy,
            kind,
            original_kind: RoomKind::Ordinary,
            fill: needfill,
            needs_joining: joined,
            irregular: false,
            room_index: roomnoidx,
            lit,
            door_count: 0,
            first_door: self.doors.len(),
            subrooms: Vec::new(),
        });
        roomnoidx
    }

    /// The `create_vault()` macro: reserve a 2 by 2 room, but do not add it
    /// to `rooms` until `generate_level()`'s vault step.
    /// C: sp_lev.c:create_room()
    pub(crate) fn create_vault(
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
        let xlim = XLIM + i16::from(vault);
        let ylim = YLIM + i16::from(vault);
        let mut candidate = None;

        // C `do { ... } while (++trycnt <= 100 && !r1)` makes 101 attempts.
        for _ in 0..=100 {
            let mut wtmp = spec.width;
            let mut htmp = spec.height;
            let mut xtmp = spec.x;
            let mut ytmp = spec.y;
            let mut xaltmp = spec.x_align;
            let mut yaltmp = spec.y_align;
            let first;
            let second;
            let mut xabs;
            let mut yabs;

            if (xtmp < 0 && ytmp < 0 && wtmp < 0 && xaltmp < 0 && yaltmp < 0) || vault {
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
                let xborder = if rect.low_x > 0 && rect.high_x < COLNO as i16 - 1 {
                    2 * xlim
                } else {
                    xlim + 1
                };
                let yborder = if rect.low_y > 0 && rect.high_y < ROWNO as i16 - 1 {
                    2 * ylim
                } else {
                    ylim + 1
                };
                if rect.high_x - rect.low_x < dx + 3 + xborder
                    || rect.high_y - rect.low_y < dy + 3 + yborder
                {
                    continue;
                }
                xabs = rect.low_x
                    + if rect.low_x > 0 { xlim } else { 3 }
                    + rng.below(
                        (rect.high_x - if rect.low_x > 0 { rect.low_x } else { 3 } - dx - xborder
                            + 1) as i32,
                    ) as i16;
                yabs = rect.low_y
                    + if rect.low_y > 0 { ylim } else { 2 }
                    + rng.below(
                        (rect.high_y - if rect.low_y > 0 { rect.low_y } else { 2 } - dy - yborder
                            + 1) as i32,
                    ) as i16;
                if rect.low_y == 0
                    && rect.high_y >= ROWNO as i16 - 1
                    && (self.rooms.is_empty() || rng.below(self.rooms.len() as i32) == 0)
                    && yabs + dy > ROWNO as i16 / 2
                {
                    yabs = rng.range(3, 2) as i16;
                    if self.rooms.len() < 4 && dy > 1 {
                        dy -= 1;
                    }
                }
                if !self.check_room(&mut xabs, &mut dx, &mut yabs, &mut dy, rng, vault, themed) {
                    continue;
                }
                wtmp = dx + 1;
                htmp = dy + 1;
                second = Rect {
                    low_x: xabs - 1,
                    low_y: yabs - 1,
                    high_x: xabs + wtmp,
                    high_y: yabs + htmp,
                };
            } else {
                let mut rndpos = 0;
                if xtmp < 0 && ytmp < 0 {
                    xtmp = rng.roll(5) as i16;
                    ytmp = rng.roll(5) as i16;
                    rndpos = 1;
                }
                if wtmp < 0 || htmp < 0 {
                    wtmp = rng.range(15, 3) as i16;
                    htmp = rng.range(8, 2) as i16;
                }
                if xaltmp == -1 {
                    xaltmp = rng.roll(3) as i16;
                }
                if yaltmp == -1 {
                    yaltmp = rng.roll(3) as i16;
                }
                xabs = ((xtmp - 1) * COLNO as i16) / 5 + 1;
                yabs = ((ytmp - 1) * ROWNO as i16) / 5 + 1;
                match xaltmp {
                    SPLEV_RIGHT => xabs += COLNO as i16 / 5 - wtmp,
                    SPLEV_CENTER => xabs += (COLNO as i16 / 5 - wtmp) / 2,
                    SPLEV_LEFT => {}
                    _ => {}
                }
                match yaltmp {
                    BOTTOM => yabs += ROWNO as i16 / 5 - htmp,
                    SPLEV_CENTER => yabs += (ROWNO as i16 / 5 - htmp) / 2,
                    TOP => {}
                    _ => {}
                }
                if xabs + wtmp - 1 > COLNO as i16 - 2 {
                    xabs = COLNO as i16 - wtmp - 3;
                }
                xabs = xabs.max(2);
                if yabs + htmp - 1 > ROWNO as i16 - 2 {
                    yabs = ROWNO as i16 - htmp - 3;
                }
                yabs = yabs.max(2);
                second = Rect {
                    low_x: xabs - 1,
                    low_y: yabs - 1,
                    high_x: xabs + wtmp + rndpos,
                    high_y: yabs + htmp + rndpos,
                };
                let Some(rect) = self.rects.get_rect(&second) else {
                    continue;
                };
                first = rect;
                let mut dx = wtmp;
                let mut dy = htmp;
                if !self.check_room(&mut xabs, &mut dx, &mut yabs, &mut dy, rng, vault, themed) {
                    continue;
                }
            }
            candidate = Some((xabs, wtmp, yabs, htmp, first, second));
            break;
        }

        let Some((xabs, width, yabs, height, first, second)) = candidate else {
            return Ok(None);
        };
        self.rects.split_rectangles(&first, &second);
        if vault {
            return Ok(Some(CreatedRoom::Vault(Coord { x: xabs, y: yabs })));
        }
        self.connected_room[self.rooms.len()] = self.rooms.len();
        let index = self.rooms.len();
        self.add_generated_room_of_kind(
            xabs,
            yabs,
            xabs + width - 1,
            yabs + height - 1,
            lit,
            spec.kind,
        );
        Ok(Some(CreatedRoom::Room(index)))
    }

    /// C: sp_lev.c:check_room()
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn check_room(
        &self,
        lowx: &mut i16,
        ddx: &mut i16,
        lowy: &mut i16,
        ddy: &mut i16,
        rng: &mut GameRng,
        vault: bool,
        themed: bool,
    ) -> bool {
        let original = (*lowx, *ddx, *lowy, *ddy);
        let mut hix = *lowx + *ddx;
        let mut hiy = *lowy + *ddy;
        let xlim = XLIM + i16::from(vault);
        let ylim = YLIM + i16::from(vault);
        *lowx = (*lowx).max(3);
        *lowy = (*lowy).max(2);
        hix = hix.min(COLNO as i16 - 3);
        hiy = hiy.min(ROWNO as i16 - 3);
        let all_changed = |lowx, ddx, lowy, ddy| {
            original.0 != lowx && original.1 != ddx && original.2 != lowy && original.3 != ddy
        };

        'check: loop {
            if hix <= *lowx || hiy <= *lowy {
                return false;
            }
            if themed && all_changed(*lowx, *ddx, *lowy, *ddy) {
                return false;
            }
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
                        if rng.below(3) == 0 || themed {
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
                        continue 'check;
                    }
                }
            }
            break;
        }
        if themed && all_changed(*lowx, *ddx, *lowy, *ddy) {
            return false;
        }
        *ddx = hix - *lowx;
        *ddy = hiy - *lowy;
        true
    }

    /// C: mklev.c:add_room()
    /// C: mklev.c:do_room_or_subroom()
    pub fn add_generated_room(&mut self, lowx: i16, lowy: i16, hix: i16, hiy: i16, lit: bool) {
        self.add_generated_room_of_kind(lowx, lowy, hix, hiy, lit, RoomKind::Ordinary);
    }

    /// C: mklev.c:add_room()
    /// C: mklev.c:do_room_or_subroom()
    pub(crate) fn add_generated_room_of_kind(
        &mut self,
        lowx: i16,
        lowy: i16,
        hix: i16,
        hiy: i16,
        lit: bool,
        kind: RoomKind,
    ) {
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
            low_x: lowx,
            high_x: hix,
            low_y: lowy,
            high_y: hiy,
            kind,
            original_kind: RoomKind::Ordinary,
            fill: 0,
            needs_joining: true,
            irregular: false,
            room_index: roomnoidx,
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
    pub(crate) fn topologize_room(&mut self, room_index: usize) {
        let room = self.rooms[room_index].clone();
        let room_no = room_index as u8 + ROOM_OFFSET;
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
    }

    /// C: mklev.c:sort_rooms()
    pub fn sort_rooms(&mut self) {
        // Upstream bug UB-002 (docs/upstream-bugs.md): bug-compatible with
        // C, which qsort()s by lx alone, so rooms with equal lx come out in
        // the platform's qsort() order (ADR 0007).
        crate::c_qsort::c_qsort(&mut self.rooms, MKROOM_C_SIZE, room_order);
        // ri[old index] = new index, as C builds it.
        let mut ri = [0_usize; MAX_ROOMS + 1];
        for (index, room) in self.rooms.iter().enumerate() {
            ri[room.room_index] = index;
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
                prop_assert!(0 <= rect.low_x && rect.low_x <= rect.high_x && rect.high_x < COLNO as i16);
                prop_assert!(0 <= rect.low_y && rect.low_y <= rect.high_y && rect.high_y < ROWNO as i16);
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

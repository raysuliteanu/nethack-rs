// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from vision.c, display.c, detect.c, light.c
// and zap.c. The Git history records each change and its date.
//
// Copyright (c) Dean Luick, with acknowledgements to Dave Cohrs, 1990.
// Copyright (c) Dean Luick, with acknowledgements to Kevin Darcy and Dave
//     Cohrs, 1990.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Dean Luick, 1994
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! What the hero can see (`vision.c`): the clear/blocked map of the level,
//! the line-of-sight algorithm ("Algorithm C"), and the could-see and
//! in-sight tables that `recalculate_vision()` rebuilds.
//!
//! Positions are (row, column) inside the algorithm, as in C.
//! C: vision.c
//! C: display.c

use crate::display::Display;
use crate::dungeon::level::{COLNO, Level, ROWNO, Terrain};
use crate::end_of_game::game_panic;
use crate::game::Game;
use nethack_data::support::coord::Coord;
use nethack_data::tables::ids::*;

/// The could-see bits of one position.
/// C: seenV
pub type CouldSeeBits = u8;

/// C: COULD_SEE, IN_SIGHT, TEMP_LIT
pub(crate) const COULD_SEE: CouldSeeBits = 0x1;
pub(crate) const IN_SIGHT: CouldSeeBits = 0x2;
pub(crate) const TEMP_LIT: CouldSeeBits = 0x4;

/// The angles a wall was seen from.
/// C: SV0, SVALL
pub(super) const SV0: u8 = 0x01;
pub(super) const SV1: u8 = 0x02;
pub(super) const SV2: u8 = 0x04;
pub(super) const SV3: u8 = 0x08;
pub(super) const SV4: u8 = 0x10;
pub(super) const SV5: u8 = 0x20;
pub(super) const SV6: u8 = 0x40;
pub(super) const SV7: u8 = 0x80;
pub(crate) const SVALL: u8 = 0xFF;

/// How the hero perceives a monster.
/// C: MONSEEN_*
pub(crate) const MONSEEN_NORMAL: u32 = 0x0001;
pub(crate) const MONSEEN_SEEINVIS: u32 = 0x0002;
pub(crate) const MONSEEN_INFRAVIS: u32 = 0x0004;
pub(crate) const MONSEEN_TELEPAT: u32 = 0x0008;
pub(crate) const MONSEEN_XRAYVIS: u32 = 0x0010;
pub(crate) const MONSEEN_DETECT: u32 = 0x0020;
pub(crate) const MONSEEN_WARNMON: u32 = 0x0040;

/// The angle bit for a position seen from the hero, by the sign of (row,
/// column) offset plus one.
/// C: seenv_matrix[][]
pub(super) const SEENV_MATRIX: [[u8; 3]; 3] = [[SV2, SV1, SV0], [SV3, SVALL, SV7], [SV4, SV5, SV6]];

/// C: MAX_RADIUS
const VISION_MAX_RADIUS: i32 = 15;

/// For each radius, the column offsets reached on each row of a quadrant,
/// starting at `CIRCLE_START[radius]`.
/// C: circle_data[]
const CIRCLE_DATA: [i16; 137] = [
    0, 1, 1, 2, 2, 1, 3, 3, 2, 1, 4, 4, 4, 3, 2, 5, 5, 5, 4, 3, 2, 6, 6, 6, 5, 5, 4, 2, 7, 7, 7, 6,
    6, 5, 4, 2, 8, 8, 8, 7, 7, 6, 6, 4, 2, 9, 9, 9, 9, 8, 8, 7, 6, 5, 3, 10, 10, 10, 10, 9, 9, 8,
    7, 6, 5, 3, 11, 11, 11, 11, 10, 10, 9, 9, 8, 7, 5, 3, 12, 12, 12, 12, 11, 11, 10, 10, 9, 8, 7,
    5, 3, 13, 13, 13, 13, 12, 12, 12, 11, 10, 10, 9, 7, 6, 3, 14, 14, 14, 14, 13, 13, 13, 12, 12,
    11, 10, 9, 8, 6, 3, 15, 15, 15, 15, 14, 14, 14, 13, 13, 12, 11, 10, 9, 8, 6, 3, 16,
];

/// C: circle_start[]
pub(crate) const CIRCLE_START: [usize; 17] = [
    0, 1, 3, 6, 10, 15, 21, 28, 36, 45, 55, 66, 78, 91, 105, 120, 136,
];

/// The index of radius `z`'s first entry.
/// C macro: vision.h:circle_ptr()
fn circle_start(z: i32) -> usize {
    CIRCLE_START[z as usize]
}

/// One could-see table with its row bounds: C `could_see[i]`,
/// `cs_rmin<i>`, `cs_rmax<i>`.
#[derive(Clone, Debug)]
struct CouldSeeTable {
    rows: [[CouldSeeBits; COLNO]; ROWNO],
    /// C: rmin
    row_min: [i16; ROWNO],
    /// C: rmax
    row_max: [i16; ROWNO],
}

impl Default for CouldSeeTable {
    fn default() -> Self {
        Self {
            rows: [[0; COLNO]; ROWNO],
            row_min: [0; ROWNO],
            row_max: [0; ROWNO],
        }
    }
}

/// The vision state C keeps in `vision.c`'s statics and `gv`: two
/// could-see tables (the current one is C's `gv.viz_array`), the
/// clear/blocked map and the line-of-sight pointers.
#[derive(Clone, Debug)]
pub struct Vision {
    tables: [CouldSeeTable; 2],
    /// Which table is `gv.viz_array`.
    current: usize,
    /// Nonzero where nothing blocks sight.
    /// C: viz_clear[][]
    clear: [[u8; COLNO]; ROWNO],
    /// C: left_ptrs
    left_limits: [[i16; COLNO]; ROWNO],
    /// C: right_ptrs
    right_limits: [[i16; COLNO]; ROWNO],
    /// C: gv.vision_full_recalc
    pub(crate) full_recalc: bool,
    /// C: iflags.vision_inited
    pub(crate) initialized: bool,
    /// Kept from one `recalculate_vision()` to the next.
    /// C: colbump
    column_bump: [i16; COLNO + 1],
}

impl Default for Vision {
    fn default() -> Self {
        Self {
            tables: [CouldSeeTable::default(), CouldSeeTable::default()],
            current: 0,
            clear: [[0; COLNO]; ROWNO],
            left_limits: [[0; COLNO]; ROWNO],
            right_limits: [[0; COLNO]; ROWNO],
            full_recalc: false,
            initialized: false,
            column_bump: [0; COLNO + 1],
        }
    }
}

impl Vision {
    /// C: gv.viz_array[y][x]
    pub fn could_see_bits_at(&self, x: i16, y: i16) -> CouldSeeBits {
        self.tables[self.current].rows[y as usize][x as usize]
    }

    /// Sets C `gv.viz_array[y][x]`.
    pub(crate) fn set_could_see_bits_at(&mut self, x: i16, y: i16, seen: CouldSeeBits) {
        self.tables[self.current].rows[y as usize][x as usize] = seen;
    }

    /// C macro: vision.h:couldsee()
    pub(crate) fn could_see(&self, x: i16, y: i16) -> bool {
        self.could_see_bits_at(x, y) & COULD_SEE != 0
    }

    /// C macro: vision.h:cansee()
    pub fn can_see_location(&self, x: i16, y: i16) -> bool {
        self.could_see_bits_at(x, y) & IN_SIGHT != 0
    }

    /// C macro: vision.h:templit()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn temporarily_lit_at(&self, x: i16, y: i16) -> bool {
        self.could_see_bits_at(x, y) & TEMP_LIT != 0
    }

    /// C: gv.viz_rmin[row], gv.viz_rmax[row]
    pub fn row_bounds(&self, row: usize) -> (i16, i16) {
        let t = &self.tables[self.current];
        (t.row_min[row], t.row_max[row])
    }

    fn is_clear(&self, row: i32, column: i32) -> bool {
        self.clear[row as usize][column as usize] != 0
    }

    /// Whether something blocks sight at (`x`, `y`), for sanity checks.
    /// C: vision.c:get_viz_clear()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn clear_map(&self, x: i16, y: i16) -> bool {
        crate::dungeon::level::is_on_map(x, y) && self.clear[y as usize][x as usize] == 0
    }

    /// The one-time setup: both tables empty, the first one current.
    /// C: vision.c:vision_init()
    /// C: vision.c:view_init()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn vision_init(&mut self) {
        self.current = 0;
        self.full_recalc = false;
        for t in &mut self.tables {
            t.rows = [[0; COLNO]; ROWNO];
        }
    }

    /// Returns the other table, cleared with each row's bounds inverted.
    /// C: vision.c:get_unused_cs()
    fn unused_could_see_table(&mut self) -> usize {
        let next = 1 - self.current;
        let t = &mut self.tables[next];
        t.rows = [[0; COLNO]; ROWNO];
        t.row_min = [COLNO as i16 - 1; ROWNO];
        t.row_max = [1; ROWNO];
        next
    }

    /// Makes (`row`, `col`) clear, keeping the pointers' rules.
    // The index loops keep C's bounds, which come from the pointer tables.
    #[allow(clippy::needless_range_loop)]
    /// C: vision.c:dig_point()
    fn dig_point(&mut self, row: usize, column: usize) {
        if self.clear[row][column] != 0 {
            return;
        }
        self.clear[row][column] = 1;
        let last = COLNO - 1;
        let clear = self.clear[row];
        let (left, right) = (&mut self.left_limits[row], &mut self.right_limits[row]);
        if column == 0 {
            if clear[1] != 0 {
                right[0] = right[1];
            } else {
                right[0] = 1;
                for i in 1..=right[1] as usize {
                    left[i] = 1;
                }
            }
        } else if column == last {
            if clear[last - 1] != 0 {
                left[last] = left[last - 1];
            } else {
                left[last] = last as i16 - 1;
                for i in left[last - 1] as usize..last {
                    right[i] = last as i16 - 1;
                }
            }
        } else if clear[column - 1] != 0 && clear[column + 1] != 0 {
            for i in left[column - 1] as usize..=column {
                if clear[i] != 0 {
                    right[i] = right[column + 1];
                }
            }
            for i in column..=right[column + 1] as usize {
                if clear[i] != 0 {
                    left[i] = left[column - 1];
                }
            }
        } else if clear[column - 1] != 0 {
            for i in column + 1..=right[column + 1] as usize {
                left[i] = column as i16 + 1;
            }
            for i in left[column - 1] as usize..=column {
                if clear[i] != 0 {
                    right[i] = column as i16 + 1;
                }
            }
            left[column] = left[column - 1];
        } else if clear[column + 1] != 0 {
            for i in left[column - 1] as usize..column {
                right[i] = column as i16 - 1;
            }
            for i in column..=right[column + 1] as usize {
                if clear[i] != 0 {
                    left[i] = column as i16 - 1;
                }
            }
            right[column] = right[column + 1];
        } else {
            for i in left[column - 1] as usize..column {
                right[i] = column as i16 - 1;
            }
            for i in column + 1..=right[column + 1] as usize {
                left[i] = column as i16 + 1;
            }
            left[column] = column as i16 - 1;
            right[column] = column as i16 + 1;
        }
    }

    /// Makes (`row`, `col`) block sight, keeping the pointers' rules.
    #[allow(clippy::needless_range_loop)]
    /// C: vision.c:fill_point()
    fn fill_point(&mut self, row: usize, column: usize) {
        if self.clear[row][column] == 0 {
            return;
        }
        self.clear[row][column] = 0;
        let last = COLNO - 1;
        let clear = self.clear[row];
        let (left, right) = (&mut self.left_limits[row], &mut self.right_limits[row]);
        if column == 0 {
            if clear[1] != 0 {
                right[0] = 0;
            } else {
                right[0] = right[1];
                for i in 1..=right[1] as usize {
                    left[i] = 0;
                }
            }
        } else if column == last {
            if clear[last - 1] != 0 {
                left[last] = last as i16;
            } else {
                left[last] = left[last - 1];
                for i in left[last - 1] as usize..last {
                    right[i] = last as i16;
                }
            }
        } else if clear[column - 1] != 0 && clear[column + 1] != 0 {
            for i in left[column - 1] as usize + 1..=column {
                right[i] = column as i16;
            }
            if left[column - 1] == 0 {
                right[0] = column as i16;
            }
            for i in column..right[column + 1] as usize {
                left[i] = column as i16;
            }
            if right[column + 1] as usize == last {
                left[last] = column as i16;
            }
        } else if clear[column - 1] != 0 {
            for i in column..=right[column + 1] as usize {
                left[i] = column as i16;
            }
            let mut i = left[column - 1] as usize + 1;
            while i < column {
                right[i] = column as i16;
                i += 1;
            }
            if left[column - 1] == 0 {
                // C writes right_ptrs[row][i] with i left at col here.
                right[i] = column as i16;
            }
            right[column] = right[column + 1];
        } else if clear[column + 1] != 0 {
            for i in left[column - 1] as usize..=column {
                right[i] = column as i16;
            }
            let mut i = column + 1;
            while i < right[column + 1] as usize {
                left[i] = column as i16;
                i += 1;
            }
            if right[column + 1] as usize == last {
                // C writes left_ptrs[row][i] with i left at the right edge.
                left[i] = column as i16;
            }
            left[column] = left[column - 1];
        } else {
            for i in left[column - 1] as usize..=column {
                right[i] = right[column + 1];
            }
            for i in column..=right[column + 1] as usize {
                left[i] = left[column - 1];
            }
        }
    }

    /// Whether nothing blocks sight on the straight line from
    /// (`column1`, `row1`) to (`column2`, `row2`), ends excluded.
    /// C: vision.c:clear_path()
    pub fn clear_path(&self, column1: i32, row1: i32, column2: i32, row2: i32) -> bool {
        if column1 < column2 {
            if row1 > row2 {
                self.quadrant1_path(row1, column1, row2, column2)
            } else {
                self.quadrant4_path(row1, column1, row2, column2)
            }
        } else if row1 > row2 {
            self.quadrant2_path(row1, column1, row2, column2)
        } else if row1 == row2 && column1 == column2 {
            true
        } else {
            self.quadrant3_path(row1, column1, row2, column2)
        }
    }

    /// Bresenham's line toward the upper right (quadrant I).
    /// C: vision.c:_q1_path()
    fn quadrant1_path(&self, first_row: i32, start_column: i32, y2: i32, x2: i32) -> bool {
        let (mut x, mut y) = (start_column, first_row);
        let (dx, dy) = (x2 - x, y - y2);
        let (double_dx, double_dy) = (dx << 1, dy << 1);
        if dy > dx {
            let mut err = double_dx - dy;
            for _ in (1..dy).rev() {
                if err >= 0 {
                    x += 1;
                    err -= double_dy;
                }
                y -= 1;
                err += double_dx;
                if !self.is_clear(y, x) {
                    return false;
                }
            }
        } else {
            let mut err = double_dy - dx;
            for _ in (1..dx).rev() {
                if err >= 0 {
                    y -= 1;
                    err -= double_dx;
                }
                x += 1;
                err += double_dy;
                if !self.is_clear(y, x) {
                    return false;
                }
            }
        }
        true
    }

    /// Quadrant IV: toward the lower right.
    /// C: vision.c:_q4_path()
    fn quadrant4_path(&self, first_row: i32, start_column: i32, y2: i32, x2: i32) -> bool {
        let (mut x, mut y) = (start_column, first_row);
        let (dx, dy) = (x2 - x, y2 - y);
        let (double_dx, double_dy) = (dx << 1, dy << 1);
        if dy > dx {
            let mut err = double_dx - dy;
            for _ in (1..dy).rev() {
                if err >= 0 {
                    x += 1;
                    err -= double_dy;
                }
                y += 1;
                err += double_dx;
                if !self.is_clear(y, x) {
                    return false;
                }
            }
        } else {
            let mut err = double_dy - dx;
            for _ in (1..dx).rev() {
                if err >= 0 {
                    y += 1;
                    err -= double_dx;
                }
                x += 1;
                err += double_dy;
                if !self.is_clear(y, x) {
                    return false;
                }
            }
        }
        true
    }

    /// Quadrant II: toward the upper left.
    /// C: vision.c:_q2_path()
    fn quadrant2_path(&self, first_row: i32, start_column: i32, y2: i32, x2: i32) -> bool {
        let (mut x, mut y) = (start_column, first_row);
        let (dx, dy) = (x - x2, y - y2);
        let (double_dx, double_dy) = (dx << 1, dy << 1);
        if dy > dx {
            let mut err = double_dx - dy;
            for _ in (1..dy).rev() {
                if err >= 0 {
                    x -= 1;
                    err -= double_dy;
                }
                y -= 1;
                err += double_dx;
                if !self.is_clear(y, x) {
                    return false;
                }
            }
        } else {
            let mut err = double_dy - dx;
            for _ in (1..dx).rev() {
                if err >= 0 {
                    y -= 1;
                    err -= double_dx;
                }
                x -= 1;
                err += double_dy;
                if !self.is_clear(y, x) {
                    return false;
                }
            }
        }
        true
    }

    /// Quadrant III: toward the lower left.
    /// C: vision.c:_q3_path()
    fn quadrant3_path(&self, first_row: i32, start_column: i32, y2: i32, x2: i32) -> bool {
        let (mut x, mut y) = (start_column, first_row);
        let (dx, dy) = (x - x2, y2 - y);
        let (double_dx, double_dy) = (dx << 1, dy << 1);
        if dy > dx {
            let mut err = double_dx - dy;
            for _ in (1..dy).rev() {
                if err >= 0 {
                    x -= 1;
                    err -= double_dy;
                }
                y += 1;
                err += double_dx;
                if !self.is_clear(y, x) {
                    return false;
                }
            }
        } else {
            let mut err = double_dy - dx;
            for _ in (1..dx).rev() {
                if err >= 0 {
                    y += 1;
                    err -= double_dx;
                }
                x -= 1;
                err += double_dy;
                if !self.is_clear(y, x) {
                    return false;
                }
            }
        }
        true
    }
}

/// Algorithm C's globals (`start_row`, `first_column`, `step`, `cs_rows`,
/// `cs_left`, `cs_right`) for one `view_from()`. Where C calls a function
/// on each visible position instead (`vis_func`, for `do_clear_area()`),
/// `visits` records the positions, in the order C would call it.
struct ViewState<'a, 'v> {
    vision: &'v Vision,
    start_row: i32,
    first_column: i32,
    step: i32,
    target: &'a mut CouldSeeTable,
    visits: Option<&'a mut Vec<(i16, i16)>>,
}

impl ViewState<'_, '_> {
    fn is_clear(&self, row: i32, column: i32) -> bool {
        self.vision.is_clear(row, column)
    }

    /// Marks columns `from..=to` of `row` seen.
    fn mark(&mut self, row: i32, from: i32, to: i32) {
        if let Some(v) = self.visits.as_deref_mut() {
            v.extend((from..=to).map(|i| (i as i16, row as i16)));
            return;
        }
        let t = &mut *self.target;
        for i in from..=to {
            t.rows[row as usize][i as usize] = COULD_SEE;
        }
        let r = row as usize;
        if t.row_min[r] > from as i16 {
            t.row_min[r] = from as i16;
        }
        if t.row_max[r] < to as i16 {
            t.row_max[r] = to as i16;
        }
    }

    /// Sets only the row's right end (the boundary cases of
    /// `right_side()`).
    /// C macro: vision.c:set_max()
    fn mark_one_max(&mut self, row: i32, column: i32) {
        if let Some(v) = self.visits.as_deref_mut() {
            v.push((column as i16, row as i16));
            return;
        }
        let t = &mut *self.target;
        t.rows[row as usize][column as usize] = COULD_SEE;
        if t.row_max[row as usize] < column as i16 {
            t.row_max[row as usize] = column as i16;
        }
    }

    /// Sets only the row's left end (the boundary cases of `left_side()`).
    /// C macro: vision.c:set_min()
    fn mark_one_min(&mut self, row: i32, column: i32) {
        if let Some(v) = self.visits.as_deref_mut() {
            v.push((column as i16, row as i16));
            return;
        }
        let t = &mut *self.target;
        t.rows[row as usize][column as usize] = COULD_SEE;
        if t.row_min[row as usize] > column as i16 {
            t.row_min[row as usize] = column as i16;
        }
    }

    fn path_right(&self, row: i32, column: i32) -> bool {
        if self.step < 0 {
            self.vision
                .quadrant1_path(self.start_row, self.first_column, row, column)
        } else {
            self.vision
                .quadrant4_path(self.start_row, self.first_column, row, column)
        }
    }

    fn path_left(&self, row: i32, column: i32) -> bool {
        if self.step < 0 {
            self.vision
                .quadrant2_path(self.start_row, self.first_column, row, column)
        } else {
            self.vision
                .quadrant3_path(self.start_row, self.first_column, row, column)
        }
    }

    /// Marks what is visible in one quadrant of the right side.
    /// `limits` indexes `CIRCLE_DATA` for this row, if range-limited.
    /// C: vision.c:right_side()
    fn right_side(&mut self, row: i32, mut left: i32, mut right_mark: i32, limits: Option<usize>) {
        let next_row = row + self.step;
        let good_row = (0..ROWNO as i32).contains(&next_row);
        let deeper = good_row && limits.is_none_or(|l| CIRCLE_DATA[l] >= CIRCLE_DATA[l + 1]);
        let right_limit;
        let mut limits = limits;
        if let Some(l) = limits {
            right_limit = (self.first_column + i32::from(CIRCLE_DATA[l])).min(COLNO as i32 - 1);
            if right_mark > right_limit {
                right_mark = right_limit;
            }
            limits = Some(l + 1);
        } else {
            right_limit = COLNO as i32 - 1;
        }
        while left <= right_mark {
            let mut right_edge = i32::from(self.vision.right_limits[row as usize][left as usize]);
            if right_edge > right_limit {
                right_edge = right_limit;
            }
            if !self.is_clear(row, left) {
                if right_edge > right_mark {
                    right_edge = if self.is_clear(row - self.step, right_mark) {
                        right_mark + 1
                    } else {
                        right_mark
                    };
                }
                self.mark(row, left, right_edge);
                left = right_edge + 1;
                continue;
            }
            if left != self.first_column {
                while left <= right_edge {
                    if self.path_right(row, left) {
                        break;
                    }
                    left += 1;
                }
                if left > right_limit {
                    return;
                }
                if left == right_limit {
                    self.mark_one_max(row, right_limit);
                    return;
                }
                if left >= right_edge {
                    left = right_edge;
                    continue;
                }
            }
            let mut right;
            if right_mark < right_edge {
                right = right_mark;
                while right <= right_edge {
                    if !self.path_right(row, right) {
                        break;
                    }
                    right += 1;
                }
                right -= 1;
            } else {
                right = right_edge;
            }
            if left <= right {
                if left == right
                    && left == self.first_column
                    && self.first_column < COLNO as i32 - 1
                    && !self.is_clear(row, self.first_column + 1)
                {
                    right = self.first_column + 1;
                }
                if right > right_limit {
                    right = right_limit;
                }
                self.mark(row, left, right);
                if deeper {
                    self.right_side(next_row, left, right, limits);
                }
                left = right + 1;
            }
        }
    }

    /// The mirror image of `right_side()`.
    /// C: vision.c:left_side()
    fn left_side(&mut self, row: i32, mut left_mark: i32, mut right: i32, limits: Option<usize>) {
        let next_row = row + self.step;
        let good_row = (0..ROWNO as i32).contains(&next_row);
        let deeper = good_row && limits.is_none_or(|l| CIRCLE_DATA[l] >= CIRCLE_DATA[l + 1]);
        let left_limit;
        let mut limits = limits;
        if let Some(l) = limits {
            left_limit = (self.first_column - i32::from(CIRCLE_DATA[l])).max(0);
            if left_mark < left_limit {
                left_mark = left_limit;
            }
            limits = Some(l + 1);
        } else {
            left_limit = 0;
        }
        while right >= left_mark {
            let mut left_edge = i32::from(self.vision.left_limits[row as usize][right as usize]);
            if left_edge < left_limit {
                left_edge = left_limit;
            }
            if !self.is_clear(row, right) {
                if left_edge < left_mark {
                    left_edge = if self.is_clear(row - self.step, left_mark) {
                        left_mark - 1
                    } else {
                        left_mark
                    };
                }
                self.mark(row, left_edge, right);
                right = left_edge - 1;
                continue;
            }
            if right != self.first_column {
                while right >= left_edge {
                    if self.path_left(row, right) {
                        break;
                    }
                    right -= 1;
                }
                if right < left_limit {
                    return;
                }
                if right == left_limit {
                    self.mark_one_min(row, left_limit);
                    return;
                }
                if right <= left_edge {
                    right = left_edge;
                    continue;
                }
            }
            let mut left;
            if left_mark > left_edge {
                left = left_mark;
                while left >= left_edge {
                    if !self.path_left(row, left) {
                        break;
                    }
                    left -= 1;
                }
                left += 1;
            } else {
                left = left_edge;
            }
            if left <= right {
                if left == right
                    && right == self.first_column
                    && self.first_column > 0
                    && !self.is_clear(row, self.first_column - 1)
                {
                    left = self.first_column - 1;
                }
                if left < left_limit {
                    left = left_limit;
                }
                self.mark(row, left, right);
                if deeper {
                    self.left_side(next_row, left, right, limits);
                }
                right = left - 1;
            }
        }
    }
}

impl Vision {
    /// Everything visible from (`first_row`, `start_column`), within `range` (0 for no
    /// limit), into `target`.
    /// C: vision.c:view_from()
    fn view_from(
        &self,
        first_row: i16,
        start_column: i16,
        range: i32,
        target: &mut CouldSeeTable,
        visits: Option<&mut Vec<(i16, i16)>>,
    ) {
        let (start_row32, start_column32) = (i32::from(first_row), i32::from(start_column));
        let (mut left, mut right);
        if self.is_clear(start_row32, start_column32) {
            left = i32::from(self.left_limits[first_row as usize][start_column as usize]);
            right = i32::from(self.right_limits[first_row as usize][start_column as usize]);
        } else {
            left = if start_column == 0 {
                0
            } else if self.is_clear(start_row32, start_column32 - 1) {
                i32::from(self.left_limits[first_row as usize][start_column as usize - 1])
            } else {
                start_column32 - 1
            };
            right = if start_column32 == COLNO as i32 - 1 {
                COLNO as i32 - 1
            } else if self.is_clear(start_row32, start_column32 + 1) {
                i32::from(self.right_limits[first_row as usize][start_column as usize + 1])
            } else {
                start_column32 + 1
            };
        }
        let limits = if range != 0 {
            if !(1..=VISION_MAX_RADIUS).contains(&range) {
                game_panic(format_args!("view_from called with range {range}"));
            }
            left = left.max(start_column32 - range);
            right = right.min(start_column32 + range);
            Some(circle_start(range) + 1)
        } else {
            None
        };
        let mut state = ViewState {
            vision: self,
            start_row: start_row32,
            first_column: start_column32,
            step: 0,
            target,
            visits,
        };
        if let Some(v) = state.visits.as_deref_mut() {
            v.extend((left..=right).map(|i| (i as i16, first_row)));
        } else {
            let t = &mut *state.target;
            for i in left..=right {
                t.rows[first_row as usize][i as usize] = COULD_SEE;
            }
            t.row_min[first_row as usize] = left as i16;
            t.row_max[first_row as usize] = right as i16;
        }
        let next_row = start_row32 + 1;
        if next_row < ROWNO as i32 {
            state.step = 1;
            if start_column32 < COLNO as i32 - 1 {
                state.right_side(next_row, start_column32, right, limits);
            }
            if start_column != 0 {
                state.left_side(next_row, left, start_column32, limits);
            }
        }
        let next_row = start_row32 - 1;
        if next_row >= 0 {
            state.step = -1;
            if start_column32 < COLNO as i32 - 1 {
                state.right_side(next_row, start_column32, right, limits);
            }
            if start_column != 0 {
                state.left_side(next_row, left, start_column32, limits);
            }
        }
    }
}

impl Game {
    /// Whether anything at (`x`, `y`) blocks sight: 1 for terrain, a
    /// closed door, a boulder or a mimic posing as one, 2 for a visible
    /// gas cloud, else 0.
    /// C: vision.c:does_block()
    pub(crate) fn does_block(&self, x: i16, y: i16) -> i32 {
        let cell = *self
            .level
            .cell(nethack_data::support::coord::Coord { x, y })
            .expect("callers pass a position on the map, as C indexes levl[x][y] unchecked");
        use crate::dungeon::level::{D_CLOSED, D_LOCKED, D_TRAPPED};
        let terrain = cell.terrain;
        if terrain.is_obstructed()
            || terrain == Terrain::Tree
            || (terrain == Terrain::Door
                && cell.door_flags & (D_CLOSED | D_LOCKED | D_TRAPPED) != 0)
        {
            return 1;
        }
        if terrain == Terrain::Cloud
            || terrain == Terrain::Water
            || terrain == Terrain::LavaWall
            || (self.underwater() && self.is_moat(x, y))
        {
            return 1;
        }
        if self.level.boulder_at(&self.objects, x, y).is_some() {
            return 1;
        }
        if let Some(monster) = self.level.monster_at_position(x, y) {
            let m = self.monsters.get(monster);
            use crate::monster::creation::{APPEARANCE_FURNITURE, APPEARANCE_OBJECT};
            let blocker = (m.appearance_kind() == APPEARANCE_OBJECT
                && m.appearance == BOULDER.0 as u32)
                || (m.appearance_kind() == APPEARANCE_FURNITURE
                    && (m.appearance == S_hcdoor
                        || m.appearance == S_vcdoor
                        || m.appearance < S_ndoor
                        || m.appearance == S_tree));
            if (!m.invisible || self.hero.see_invisible()) && blocker {
                return 1;
            }
        }
        if self
            .level
            .regions
            .iter()
            .any(|r| r.visible && r.time_to_live != -2 && r.contains(x, y))
        {
            return 2;
        }
        0
    }

    /// Rebuilds the clear/blocked map and the pointers for a new level,
    /// and asks for a full recalculation.
    /// C: vision.c:vision_reset()
    #[allow(clippy::needless_range_loop)] // C's dig loop over columns
    pub fn vision_reset(&mut self) {
        let mut blocks = [[false; COLNO]; ROWNO];
        for (y, row) in blocks.iter_mut().enumerate() {
            for (x, b) in row.iter_mut().enumerate().skip(1) {
                let position = nethack_data::support::coord::Coord {
                    x: x as i16,
                    y: y as i16,
                };
                let terrain = self
                    .level
                    .cell(position)
                    .expect("the loops stay on the map")
                    .terrain;
                *b = terrain.is_obstructed() || self.does_block(x as i16, y as i16) != 0;
            }
        }
        let v = &mut self.display.vision;
        v.current = 0;
        for t in &mut v.tables {
            t.rows = [[0; COLNO]; ROWNO];
        }
        v.clear = [[0; COLNO]; ROWNO];
        for y in 0..ROWNO {
            let mut dig_left = 0;
            let mut block = true;
            for x in 1..COLNO {
                if block != blocks[y][x] {
                    if block {
                        for i in dig_left..x {
                            v.left_limits[y][i] = dig_left as i16;
                            v.right_limits[y][i] = x as i16 - 1;
                        }
                    } else {
                        let mut i = dig_left;
                        dig_left = dig_left.saturating_sub(1);
                        while i < x {
                            v.left_limits[y][i] = dig_left as i16;
                            v.right_limits[y][i] = x as i16;
                            v.clear[y][i] = 1;
                            i += 1;
                        }
                    }
                    dig_left = x;
                    block = !block;
                }
            }
            let mut i = dig_left;
            if !block && dig_left != 0 {
                dig_left -= 1;
            }
            while i < COLNO {
                v.left_limits[y][i] = dig_left as i16;
                v.right_limits[y][i] = COLNO as i16 - 1;
                v.clear[y][i] = u8::from(!block);
                i += 1;
            }
        }
        v.initialized = true;
        v.full_recalc = true;
    }

    /// C: vision.c:recalc_block_point()
    pub fn recalculate_block_point(&mut self, x: i16, y: i16) {
        if self.does_block(x, y) != 0 {
            self.display.block_point(x, y);
        } else {
            self.display.unblock_point(x, y);
        }
    }

    /// Recomputes what the hero could see and sees, and redraws what
    /// changed. `control` 2 turns vision off (a full redraw follows).
    ///
    /// The seen angles use C's `new_angle()` without `EXTEND_SPINE`,
    /// which is the angle itself.
    /// C: vision.c:vision_recalc()
    /// C: vision.c:new_angle()
    pub fn recalculate_vision(&mut self, control: i32) {
        self.display.vision.full_recalc = false;
        if self.level_generation.making_level || !self.display.vision.initialized {
            return;
        }
        let next = self.display.vision.unused_could_see_table();
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        // The hero sees nothing, and nothing can see them, if swallowed or
        // refreshing.
        if self.hero.swallowed || control == 2 {
            // Nothing seen; get_unused_cs() cleared the new table.
        } else if self.hero.blind() {
            // The could-see table still matters to monsters seeing the
            // hero; only the spots the hero saw before need redrawing.
            let mut table = std::mem::take(&mut self.display.vision.tables[next]);
            self.display
                .vision
                .view_from(hero_y, hero_x, 0, &mut table, None);
            self.display.vision.tables[next] = table;
            let old = self.display.vision.current;
            self.display.vision.current = next;
            for row in 0..ROWNO {
                let start = self.display.vision.tables[old].row_min[row]
                    .min(self.display.vision.tables[next].row_min[row]);
                let stop = self.display.vision.tables[old].row_max[row]
                    .max(self.display.vision.tables[next].row_max[row]);
                for column in start..=stop {
                    if self.display.vision.tables[old].rows[row][column as usize] & IN_SIGHT != 0 {
                        self.update_location(column, row as i16);
                    }
                }
            }
            self.update_location(hero_x, hero_y);
            return;
        } else if self.topology.is_named(self.hero.level, "rogue") {
            self.rogue_vision(next);
        } else {
            let mut has_night_vision = true;
            if self.underwater() && !self.topology.is_named(self.hero.level, "water") {
                // Only the water around the hero; x-ray still works.
                has_night_vision = false;
                let low_column = (hero_x - 1).max(1);
                for row in hero_y - 1..=hero_y + 1 {
                    for column in low_column..=hero_x + 1 {
                        if !crate::dungeon::level::is_on_map(column, row)
                            || !self.is_pool(column, row)
                        {
                            continue;
                        }
                        let t = &mut self.display.vision.tables[next];
                        let r = row as usize;
                        t.row_min[r] = t.row_min[r].min(column);
                        t.row_max[r] = t.row_max[r].max(column);
                        t.rows[r][column as usize] = IN_SIGHT | COULD_SEE;
                    }
                }
            } else if self.hero.trap_turns != 0
                && self.hero.trap_type == crate::dungeon::trap::HOLD_PIT
            {
                // In a pit: only the spots next to the hero.
                let t = &mut self.display.vision.tables[next];
                for row in i32::from(hero_y) - 1..=i32::from(hero_y) + 1 {
                    if row < 0 {
                        continue;
                    }
                    if row >= ROWNO as i32 {
                        break;
                    }
                    let r = row as usize;
                    t.row_min[r] = (hero_x - 1).max(1);
                    t.row_max[r] = (hero_x + 1).min(COLNO as i16 - 1);
                    for column in t.row_min[r]..=t.row_max[r] {
                        t.rows[r][column as usize] = IN_SIGHT | COULD_SEE;
                    }
                }
            } else {
                // view_from() reads the clear map and pointers and writes
                // only the new table, which is taken out while it runs.
                let mut table = std::mem::take(&mut self.display.vision.tables[next]);
                self.display
                    .vision
                    .view_from(hero_y, hero_x, 0, &mut table, None);
                self.display.vision.tables[next] = table;
            }

            let xray = self.hero.xray_range;
            if xray >= 0 {
                if xray > 0 {
                    let base = circle_start(xray);
                    for row in i32::from(hero_y) - xray..=i32::from(hero_y) + xray {
                        if row < 0 {
                            continue;
                        }
                        if row >= ROWNO as i32 {
                            break;
                        }
                        let dy = (i32::from(hero_y) - row).abs();
                        let reach = i32::from(CIRCLE_DATA[base + dy as usize]);
                        let start = (i32::from(hero_x) - reach).max(1);
                        let stop = (i32::from(hero_x) + reach).min(COLNO as i32 - 1);
                        let r = row as usize;
                        for column in start..=stop {
                            let old_row_value =
                                self.display.vision.tables[next].rows[r][column as usize];
                            self.display.vision.tables[next].rows[r][column as usize] |= IN_SIGHT;
                            let position = nethack_data::support::coord::Coord {
                                x: column as i16,
                                y: row as i16,
                            };
                            let old_seen_angles = self.level.seen_angles_at(position);
                            self.level
                                .set_level_seen_angles(column as i16, row as i16, SVALL);
                            if old_row_value & IN_SIGHT == 0 || old_seen_angles != SVALL {
                                self.update_location(column as i16, row as i16);
                            }
                        }
                        let t = &mut self.display.vision.tables[next];
                        t.row_min[r] = t.row_min[r].min(start as i16);
                        t.row_max[r] = t.row_max[r].max(stop as i16);
                    }
                } else {
                    self.display.vision.tables[next].rows[hero_y as usize][hero_x as usize] |=
                        IN_SIGHT;
                    self.level.set_level_seen_angles(hero_x, hero_y, SVALL);
                    let t = &mut self.display.vision.tables[next];
                    t.row_min[hero_y as usize] = t.row_min[hero_y as usize].min(hero_x);
                    t.row_max[hero_y as usize] = t.row_max[hero_y as usize].max(hero_x);
                }
            }

            let night_vision = self.hero.night_vision_range;
            if has_night_vision && xray < night_vision {
                let t = &mut self.display.vision.tables[next];
                if night_vision == 0 {
                    t.rows[hero_y as usize][hero_x as usize] |= IN_SIGHT;
                    self.level.set_level_seen_angles(hero_x, hero_y, SVALL);
                    let t = &mut self.display.vision.tables[next];
                    t.row_min[hero_y as usize] = t.row_min[hero_y as usize].min(hero_x);
                    t.row_max[hero_y as usize] = t.row_max[hero_y as usize].max(hero_x);
                } else if night_vision > 0 {
                    let base = circle_start(night_vision);
                    for row in i32::from(hero_y) - night_vision..=i32::from(hero_y) + night_vision {
                        if row < 0 {
                            continue;
                        }
                        if row >= ROWNO as i32 {
                            break;
                        }
                        let dy = (i32::from(hero_y) - row).abs();
                        let reach = i32::from(CIRCLE_DATA[base + dy as usize]);
                        let start = (i32::from(hero_x) - reach).max(1);
                        let stop = (i32::from(hero_x) + reach).min(COLNO as i32 - 1);
                        let r = row as usize;
                        for column in start..=stop {
                            if t.rows[r][column as usize] != 0 {
                                t.rows[r][column as usize] |= IN_SIGHT;
                            }
                        }
                        t.row_min[r] = t.row_min[r].min(start as i16);
                        t.row_max[r] = t.row_max[r].max(stop as i16);
                    }
                }
            }
        }
        self.do_light_sources(next);

        let old = self.display.vision.current;
        self.display.vision.current = next;
        self.display.vision.column_bump[hero_x as usize] = 1;
        self.display.vision.column_bump[hero_x as usize + 1] = 1;
        for row in 0..ROWNO {
            let dy = (i32::from(hero_y) - row as i32).signum();
            let start = self.display.vision.tables[old].row_min[row]
                .min(self.display.vision.tables[next].row_min[row]);
            let stop = self.display.vision.tables[old].row_max[row]
                .max(self.display.vision.tables[next].row_max[row]);
            let mut column_angle = if start < hero_x {
                0
            } else if start > hero_x {
                2
            } else {
                1
            };
            let row_angle = (dy + 1) as usize;
            let mut column = start;
            while column <= stop {
                let c = column as usize;
                let next_v = self.display.vision.tables[next].rows[row][c];
                let old_v = self.display.vision.tables[old].rows[row][c];
                let angles = SEENV_MATRIX[row_angle][column_angle];
                let position = nethack_data::support::coord::Coord {
                    x: column,
                    y: row as i16,
                };
                if next_v & IN_SIGHT != 0 {
                    let old_seen_angles = self.level.seen_angles_at(position);
                    self.level.or_seen_angles(column, row as i16, angles);
                    if old_v & IN_SIGHT == 0
                        || old_seen_angles != self.level.seen_angles_at(position)
                    {
                        self.update_location(column, row as i16);
                    }
                } else if next_v & COULD_SEE != 0
                    && (self
                        .level
                        .cell(position)
                        .expect("the vision loops stay on the map")
                        .lit
                        || next_v & TEMP_LIT != 0)
                {
                    let terrain = self
                        .level
                        .cell(position)
                        .expect("the vision loops stay on the map")
                        .terrain;
                    let mut seen = true;
                    if (terrain == Terrain::Door
                        || terrain == Terrain::SecretDoor
                        || terrain.is_wall())
                        && self.display.vision.clear[row][c] == 0
                    {
                        let dx = (i32::from(hero_x) - i32::from(column)).signum();
                        let far_x = (i32::from(column) + dx) as usize;
                        let far_y = (row as i32 + dy) as usize;
                        let flit = self
                            .level
                            .cell(nethack_data::support::coord::Coord {
                                x: far_x as i16,
                                y: far_y as i16,
                            })
                            .expect("a step from a seen position toward the hero stays on the map")
                            .lit;
                        seen = flit
                            || self.display.vision.tables[next].rows[far_y][far_x] & TEMP_LIT != 0;
                    }
                    if seen {
                        self.display.vision.tables[next].rows[row][c] |= IN_SIGHT;
                        let old_seen_angles = self.level.seen_angles_at(position);
                        self.level.or_seen_angles(column, row as i16, angles);
                        if old_v & IN_SIGHT == 0
                            || old_seen_angles != self.level.seen_angles_at(position)
                        {
                            self.update_location(column, row as i16);
                        }
                    } else if (old_v & IN_SIGHT != 0
                        || (next_v & COULD_SEE) ^ (old_v & COULD_SEE) != 0)
                        && column != 0
                    {
                        self.update_location(column, row as i16);
                    }
                } else if next_v & COULD_SEE != 0 && self.level.was_lit_at(position) {
                    self.level.set_was_lit(position, false);
                    self.update_location(column, row as i16);
                } else if (old_v & IN_SIGHT != 0 || (next_v & COULD_SEE) ^ (old_v & COULD_SEE) != 0)
                    && column != 0
                {
                    self.update_location(column, row as i16);
                }
                column += 1;
                column_angle = (column_angle as i16
                    + self.display.vision.column_bump[column as usize])
                    as usize;
            }
        }
        self.display.vision.column_bump[hero_x as usize] = 0;
        self.display.vision.column_bump[hero_x as usize + 1] = 0;
        self.update_location(hero_x, hero_y);
        self.notice_all_monsters(true);
    }

    /// Rogue-level vision, like the old rogue game: the whole room the
    /// hero is in (seen if it is lit), and always the spots next to the
    /// hero; into table `next`.
    /// C: vision.c:rogue_vision()
    fn rogue_vision(&mut self, next: usize) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let here = *self
            .level
            .cell(nethack_data::support::coord::Coord {
                x: hero_x,
                y: hero_y,
            })
            .expect("the hero is on the map: the save codec checks the hero's position");
        let room_index = i32::from(here.room_no) - i32::from(crate::dungeon::level::ROOM_OFFSET);
        // A place can name a room the level does not have (a subroom past
        // those a file holds, or from a damaged file), where C reads a stale
        // entry of its rooms array: then no room is seen.
        let room = usize::try_from(room_index)
            .ok()
            .and_then(|index| self.level.room_by_c_index(index));
        if let Some(room) = room.cloned() {
            for cell_y in room.low_y - 1..=room.high_y + 1 {
                let (start, stop) = (room.low_x - 1, room.high_x + 1);
                let t = &mut self.display.vision.tables[next];
                t.row_min[cell_y as usize] = start;
                t.row_max[cell_y as usize] = stop;
                for cell_x in start..=stop {
                    if room.lit {
                        self.display.vision.tables[next].rows[cell_y as usize][cell_x as usize] =
                            COULD_SEE | IN_SIGHT;
                        self.level.set_level_seen_angles(cell_x, cell_y, SVALL);
                    } else {
                        self.display.vision.tables[next].rows[cell_y as usize][cell_x as usize] =
                            COULD_SEE;
                    }
                }
            }
        }
        let in_door = here.terrain == Terrain::Door;
        let low_y = (hero_y - 1).max(0);
        let high_y = (hero_y + 1).min(ROWNO as i16 - 1);
        let low_x = (hero_x - 1).max(1);
        let high_x = (hero_x + 1).min(COLNO as i16 - 1);
        for cell_y in low_y..=high_y {
            let t = &mut self.display.vision.tables[next];
            let r = cell_y as usize;
            t.row_min[r] = t.row_min[r].min(low_x);
            t.row_max[r] = t.row_max[r].max(high_x);
            for cell_x in low_x..=high_x {
                self.display.vision.tables[next].rows[r][cell_x as usize] = COULD_SEE | IN_SIGHT;
                // Walls first seen from a doorway need redrawing now.
                if in_door && (cell_x == hero_x || cell_y == hero_y) {
                    self.update_location(cell_x, cell_y);
                }
            }
        }
    }

    /// Calls `function` on every spot within `range` of (`start_column`, `first_row`) that
    /// can be seen from there; around the hero, on what the hero could
    /// see. `detecting` says `function` is a detection function, which on the
    /// Planes of Water and Air reaches past what blocks vision.
    /// C: vision.c:do_clear_area()
    /// C: detect.c:detecting()
    pub fn do_clear_area(
        &mut self,
        start_column: i16,
        first_row: i16,
        range: i32,
        detecting: bool,
        mut function: impl FnMut(&mut Game, i16, i16),
    ) {
        if start_column != self.hero.position.x || first_row != self.hero.position.y {
            let mut visits = Vec::new();
            let mut scratch = CouldSeeTable::default();
            self.display.vision.view_from(
                first_row,
                start_column,
                range,
                &mut scratch,
                Some(&mut visits),
            );
            for (x, y) in visits {
                function(self, x, y);
            }
            return;
        }
        let override_vision = detecting
            && (self.topology.is_named(self.hero.level, "water")
                || self.topology.is_named(self.hero.level, "air"));
        if !(1..=VISION_MAX_RADIUS).contains(&range) {
            game_panic(format_args!("do_clear_area:  illegal range {range}"));
        }
        if self.display.vision.full_recalc {
            self.recalculate_vision(0);
        }
        let base = circle_start(range);
        let max_y = (i32::from(first_row) + range).min(ROWNO as i32 - 1);
        for y in (i32::from(first_row) - range).max(0)..=max_y {
            let offset =
                i32::from(CIRCLE_DATA[base + (y - i32::from(first_row)).unsigned_abs() as usize]);
            let min_x = (i32::from(start_column) - offset).max(1);
            let max_x = (i32::from(start_column) + offset).min(COLNO as i32 - 1);
            for x in min_x..=max_x {
                if self.display.vision.could_see(x as i16, y as i16) || override_vision {
                    function(self, x as i16, y as i16);
                }
            }
        }
    }

    /// How the hero perceives monster `monster`: C's `MONSEEN_*` bits.
    /// C: vision.c:howmonseen()
    pub(crate) fn how_monster_seen(&self, monster: crate::game::MonsterId) -> u32 {
        let hero_sees_monster = self.can_see_monster(monster);
        let xray = self.hero.xray_range;
        let xray_distance = if xray < 0 { -1 } else { xray * xray };
        let m = self.monsters.get(monster);
        let mut how_seen = 0;
        let normally = if m.worm_number != 0 {
            self.worm_known(monster)
        } else {
            self.display
                .vision
                .can_see_location(m.position.x, m.position.y)
                && self.display.vision.could_see(m.position.x, m.position.y)
        };
        if normally && self.monsters.monster_visible(&self.hero, monster) && !m.invisible {
            how_seen |= MONSEEN_NORMAL;
        }
        if hero_sees_monster && m.invisible {
            how_seen |= MONSEEN_SEEINVIS;
        }
        if (!m.invisible || self.hero.see_invisible()) && self.see_with_infrared(monster) {
            how_seen |= MONSEEN_INFRAVIS;
        }
        if self.telepathy_senses_monster(monster) {
            how_seen |= MONSEEN_TELEPAT;
        }
        if hero_sees_monster
            && xray_distance > 0
            && self.hero.distance_to(m.position.x, m.position.y) <= xray_distance
        {
            how_seen |= MONSEEN_XRAYVIS;
        }
        if self.hero.detect_monsters() {
            how_seen |= MONSEEN_DETECT;
        }
        if self.match_warn_of_monster(monster) {
            how_seen |= MONSEEN_WARNMON;
        }
        how_seen
    }

    /// Lights the positions each light source reaches, in table `table`.
    /// C: light.c:do_light_sources()
    /// C: zap.c:get_mon_location()
    fn do_light_sources(&mut self, table: usize) {
        const LSF_SHOW: i16 = 0x1;
        let mut at_hero_range = 0;
        let hero = self.hero.position;
        for i in 0..self.level_extras.lights.len() {
            let mut light_source = self.level_extras.lights[i];
            light_source.flags &= !LSF_SHOW;
            match light_source.id {
                crate::display::light::LightId::Object(object) => {
                    if let Some((x, y)) = self.object_location(object) {
                        light_source.position = Coord { x, y };
                        light_source.flags |= LSF_SHOW;
                    } else {
                        light_source.position = Coord { x: 0, y: 0 };
                    }
                }
                crate::display::light::LightId::Flash => light_source.flags |= LSF_SHOW,
                crate::display::light::LightId::Hero => {
                    light_source.position = Coord {
                        x: hero.x,
                        y: hero.y,
                    };
                    light_source.flags |= LSF_SHOW;
                }
                crate::display::light::LightId::Monster(monster) => {
                    let m = self.monsters.get(monster);
                    if m.position.x > 0 && !m.buried {
                        light_source.position = m.position;
                        light_source.flags |= LSF_SHOW;
                    } else {
                        light_source.position = Coord { x: 0, y: 0 };
                    }
                }
            }
            let at_hero = light_source.position.x == hero.x && light_source.position.y == hero.y;
            if at_hero {
                if at_hero_range >= light_source.range {
                    light_source.flags &= !LSF_SHOW;
                } else {
                    at_hero_range = light_source.range;
                }
            }
            self.level_extras.lights[i] = light_source;
            if light_source.flags & LSF_SHOW == 0 {
                continue;
            }
            let base = circle_start(i32::from(light_source.range));
            let max_y = (light_source.position.y + light_source.range).min(ROWNO as i16 - 1);
            let mut y = (light_source.position.y - light_source.range).max(0);
            while y <= max_y {
                let offset =
                    CIRCLE_DATA[base + (y - light_source.position.y).unsigned_abs() as usize];
                let min_x = (light_source.position.x - offset).max(1);
                let max_x = (light_source.position.x + offset).min(COLNO as i16 - 1);
                for x in min_x..=max_x {
                    let row = &self.display.vision.tables[table].rows[y as usize];
                    let lit = if at_hero {
                        row[x as usize] & COULD_SEE != 0
                    } else {
                        (light_source.position.x == x && light_source.position.y == y)
                            || self.display.vision.clear_path(
                                i32::from(light_source.position.x),
                                i32::from(light_source.position.y),
                                i32::from(x),
                                i32::from(y),
                            )
                    };
                    if lit {
                        self.display.vision.tables[table].rows[y as usize][x as usize] |= TEMP_LIT;
                    }
                }
                y += 1;
            }
        }
    }

    /// Where object `object` is on the map, if it is (C passes no flags here).
    /// C: zap.c:get_obj_location()
    pub(crate) fn object_location(&self, object: crate::game::ObjectId) -> Option<(i16, i16)> {
        use crate::object::{OBJ_FLOOR, OBJ_INVENT, OBJ_MINVENT};
        let o = self.objects.get(object);
        match o.location {
            OBJ_INVENT => Some((self.hero.position.x, self.hero.position.y)),
            OBJ_FLOOR => Some((o.position.x, o.position.y)),
            OBJ_MINVENT => {
                let m = self.monsters.get(
                    o.carrier
                        .expect("an object in a monster's inventory records its carrier"),
                );
                (m.position.x != 0).then_some((m.position.x, m.position.y))
            }
            _ => None,
        }
    }
}

impl Level {
    fn set_level_seen_angles(&mut self, x: i16, y: i16, angles: u8) {
        self.set_seen_angles(nethack_data::support::coord::Coord { x, y }, angles);
    }

    fn or_seen_angles(&mut self, x: i16, y: i16, angles: u8) {
        let position = nethack_data::support::coord::Coord { x, y };
        let old = self.seen_angles_at(position);
        self.set_seen_angles(position, old | angles);
    }
}

impl Display {
    /// Makes (`x`, `y`) block sight.
    /// C: vision.c:block_point()
    pub(crate) fn block_point(&mut self, x: i16, y: i16) {
        self.vision.fill_point(y as usize, x as usize);
        if self.vision.could_see_bits_at(x, y) != 0 {
            self.vision.full_recalc = true;
        }
    }

    /// Makes (`x`, `y`) transparent.
    /// C: vision.c:unblock_point()
    pub(crate) fn unblock_point(&mut self, x: i16, y: i16) {
        self.vision.dig_point(y as usize, x as usize);
        if self.vision.could_see_bits_at(x, y) != 0 {
            self.vision.full_recalc = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's clear_path() in vision.c: the four quadrant walks of Bresenham's
    /// line test only the squares between the ends, so a line can pass
    /// one way and be blocked the other, and neighbours always see each
    /// other.
    #[test]
    fn clear_path_tests_the_squares_between_the_ends() {
        let mut vision = Vision {
            clear: [[1; COLNO]; ROWNO],
            ..Vision::default()
        };
        // Blocked squares, as (column, row).
        for (column, row) in [(12, 6), (10, 9), (11, 2)] {
            vision.clear[row][column] = 0;
        }
        let cases = [
            // From (10,5) to (14,6) the walk visits (11,5), (12,6), (13,6).
            ((10, 5), (14, 6), false),
            // Back it visits (13,6), (12,5), (11,5).
            ((14, 6), (10, 5), true),
            // (11,5) and (12,6) on the way to (13,6).
            ((10, 5), (13, 6), false),
            // The end itself does not block.
            ((10, 5), (10, 9), true),
            // (11,6) only.
            ((10, 5), (12, 6), true),
            // (11,7), (11,6), (12,5) going up and right.
            ((10, 8), (12, 4), true),
            // (11,7), (11,8) going down and left; the blocked start is
            // not tested either.
            ((12, 6), (10, 9), true),
            // Neighbours, and a square and itself.
            ((11, 1), (12, 2), true),
            ((12, 6), (12, 6), true),
            // Straight up through (11,2).
            ((11, 4), (11, 0), false),
        ];
        for ((column1, row1), (column2, row2), clear) in cases {
            assert_eq!(
                vision.clear_path(column1, row1, column2, row2),
                clear,
                "({column1},{row1}) to ({column2},{row2})"
            );
        }
    }
}

//! What the hero can see (`vision.c`): the clear/blocked map of the level,
//! the line-of-sight algorithm ("Algorithm C"), and the could-see and
//! in-sight tables that `recalculate_vision()` rebuilds.
//!
//! Positions are (row, column) inside the algorithm, as in C.
//! C: vision.c
//! C: display.c

use crate::game::Game;
use crate::level::{COLNO, ROWNO, Terrain};
use crate::tables::ids::*;

/// The could-see bits of one position.
/// C: seenV
pub type CouldSeeBits = u8;

/// C: COULD_SEE, IN_SIGHT, TEMP_LIT
pub const COULD_SEE: CouldSeeBits = 0x1;
pub const IN_SIGHT: CouldSeeBits = 0x2;
pub const TEMP_LIT: CouldSeeBits = 0x4;

/// The angles a wall was seen from.
/// C: SV0, SVALL
pub const SV0: u8 = 0x01;
pub const SV1: u8 = 0x02;
pub const SV2: u8 = 0x04;
pub const SV3: u8 = 0x08;
pub const SV4: u8 = 0x10;
pub const SV5: u8 = 0x20;
pub const SV6: u8 = 0x40;
pub const SV7: u8 = 0x80;
pub const SVALL: u8 = 0xFF;

/// The hero is trapped in a pit.
/// C: TT_PIT
const TT_PIT: u32 = 2;

/// How the hero perceives a monster.
/// C: MONSEEN_*
pub const MONSEEN_NORMAL: u32 = 0x0001;
pub const MONSEEN_SEEINVIS: u32 = 0x0002;
pub const MONSEEN_INFRAVIS: u32 = 0x0004;
pub const MONSEEN_TELEPAT: u32 = 0x0008;
pub const MONSEEN_XRAYVIS: u32 = 0x0010;
pub const MONSEEN_DETECT: u32 = 0x0020;
pub const MONSEEN_WARNMON: u32 = 0x0040;

/// The angle bit for a position seen from the hero, by the sign of (row,
/// column) offset plus one.
/// C: seenv_matrix[][]
pub(crate) const SEENV_MATRIX: [[u8; 3]; 3] = [[SV2, SV1, SV0], [SV3, SVALL, SV7], [SV4, SV5, SV6]];

/// C: MAX_RADIUS
const VISION_MAX_RADIUS: i32 = 15;

/// For each radius, the column offsets reached on each row of a quadrant,
/// starting at `CIRCLE_START[radius]`.
/// C: circle_data[]
pub const CIRCLE_DATA: [i16; 137] = [
    0, 1, 1, 2, 2, 1, 3, 3, 2, 1, 4, 4, 4, 3, 2, 5, 5, 5, 4, 3, 2, 6, 6, 6, 5, 5, 4, 2, 7, 7, 7, 6,
    6, 5, 4, 2, 8, 8, 8, 7, 7, 6, 6, 4, 2, 9, 9, 9, 9, 8, 8, 7, 6, 5, 3, 10, 10, 10, 10, 9, 9, 8,
    7, 6, 5, 3, 11, 11, 11, 11, 10, 10, 9, 9, 8, 7, 5, 3, 12, 12, 12, 12, 11, 11, 10, 10, 9, 8, 7,
    5, 3, 13, 13, 13, 13, 12, 12, 12, 11, 10, 10, 9, 7, 6, 3, 14, 14, 14, 14, 13, 13, 13, 12, 12,
    11, 10, 9, 8, 6, 3, 15, 15, 15, 15, 14, 14, 14, 13, 13, 12, 11, 10, 9, 8, 6, 3, 16,
];

/// C: circle_start[]
pub const CIRCLE_START: [usize; 17] = [
    0, 1, 3, 6, 10, 15, 21, 28, 36, 45, 55, 66, 78, 91, 105, 120, 136,
];

/// The index of radius `z`'s first entry.
/// C macro: vision.h:circle_ptr()
pub fn circle_start(z: i32) -> usize {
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
    pub full_recalc: bool,
    /// C: iflags.vision_inited
    pub initialized: bool,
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
    pub fn vision_array(&self, x: i16, y: i16) -> CouldSeeBits {
        self.tables[self.current].rows[y as usize][x as usize]
    }

    /// Sets C `gv.viz_array[y][x]`.
    pub fn set_vision_array(&mut self, x: i16, y: i16, seen: CouldSeeBits) {
        self.tables[self.current].rows[y as usize][x as usize] = seen;
    }

    /// C macro: vision.h:couldsee()
    pub fn could_see(&self, x: i16, y: i16) -> bool {
        self.vision_array(x, y) & COULD_SEE != 0
    }

    /// C macro: vision.h:cansee()
    pub fn can_see_location(&self, x: i16, y: i16) -> bool {
        self.vision_array(x, y) & IN_SIGHT != 0
    }

    /// C macro: vision.h:templit()
    pub fn temporarily_lit_at(&self, x: i16, y: i16) -> bool {
        self.vision_array(x, y) & TEMP_LIT != 0
    }

    /// C: gv.viz_rmin[row], gv.viz_rmax[row]
    pub fn row_bounds(&self, row: usize) -> (i16, i16) {
        let t = &self.tables[self.current];
        (t.row_min[row], t.row_max[row])
    }

    fn is_clear(&self, row: i32, col: i32) -> bool {
        self.clear[row as usize][col as usize] != 0
    }

    /// Whether something blocks sight at (`x`, `y`), for sanity checks.
    /// C: vision.c:get_viz_clear()
    pub fn clear_map(&self, x: i16, y: i16) -> bool {
        crate::teleport::is_on_map(x, y) && self.clear[y as usize][x as usize] == 0
    }

    /// The one-time setup: both tables empty, the first one current.
    /// C: vision.c:vision_init()
    /// C: vision.c:view_init()
    pub fn vision_init(&mut self) {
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
    fn dig_point(&mut self, row: usize, col: usize) {
        if self.clear[row][col] != 0 {
            return;
        }
        self.clear[row][col] = 1;
        let last = COLNO - 1;
        let clear = self.clear[row];
        let (left, right) = (&mut self.left_limits[row], &mut self.right_limits[row]);
        if col == 0 {
            if clear[1] != 0 {
                right[0] = right[1];
            } else {
                right[0] = 1;
                for i in 1..=right[1] as usize {
                    left[i] = 1;
                }
            }
        } else if col == last {
            if clear[last - 1] != 0 {
                left[last] = left[last - 1];
            } else {
                left[last] = last as i16 - 1;
                for i in left[last - 1] as usize..last {
                    right[i] = last as i16 - 1;
                }
            }
        } else if clear[col - 1] != 0 && clear[col + 1] != 0 {
            for i in left[col - 1] as usize..=col {
                if clear[i] != 0 {
                    right[i] = right[col + 1];
                }
            }
            for i in col..=right[col + 1] as usize {
                if clear[i] != 0 {
                    left[i] = left[col - 1];
                }
            }
        } else if clear[col - 1] != 0 {
            for i in col + 1..=right[col + 1] as usize {
                left[i] = col as i16 + 1;
            }
            for i in left[col - 1] as usize..=col {
                if clear[i] != 0 {
                    right[i] = col as i16 + 1;
                }
            }
            left[col] = left[col - 1];
        } else if clear[col + 1] != 0 {
            for i in left[col - 1] as usize..col {
                right[i] = col as i16 - 1;
            }
            for i in col..=right[col + 1] as usize {
                if clear[i] != 0 {
                    left[i] = col as i16 - 1;
                }
            }
            right[col] = right[col + 1];
        } else {
            for i in left[col - 1] as usize..col {
                right[i] = col as i16 - 1;
            }
            for i in col + 1..=right[col + 1] as usize {
                left[i] = col as i16 + 1;
            }
            left[col] = col as i16 - 1;
            right[col] = col as i16 + 1;
        }
    }

    /// Makes (`row`, `col`) block sight, keeping the pointers' rules.
    #[allow(clippy::needless_range_loop)]
    /// C: vision.c:fill_point()
    fn fill_point(&mut self, row: usize, col: usize) {
        if self.clear[row][col] == 0 {
            return;
        }
        self.clear[row][col] = 0;
        let last = COLNO - 1;
        let clear = self.clear[row];
        let (left, right) = (&mut self.left_limits[row], &mut self.right_limits[row]);
        if col == 0 {
            if clear[1] != 0 {
                right[0] = 0;
            } else {
                right[0] = right[1];
                for i in 1..=right[1] as usize {
                    left[i] = 0;
                }
            }
        } else if col == last {
            if clear[last - 1] != 0 {
                left[last] = last as i16;
            } else {
                left[last] = left[last - 1];
                for i in left[last - 1] as usize..last {
                    right[i] = last as i16;
                }
            }
        } else if clear[col - 1] != 0 && clear[col + 1] != 0 {
            for i in left[col - 1] as usize + 1..=col {
                right[i] = col as i16;
            }
            if left[col - 1] == 0 {
                right[0] = col as i16;
            }
            for i in col..right[col + 1] as usize {
                left[i] = col as i16;
            }
            if right[col + 1] as usize == last {
                left[last] = col as i16;
            }
        } else if clear[col - 1] != 0 {
            for i in col..=right[col + 1] as usize {
                left[i] = col as i16;
            }
            let mut i = left[col - 1] as usize + 1;
            while i < col {
                right[i] = col as i16;
                i += 1;
            }
            if left[col - 1] == 0 {
                // C writes right_ptrs[row][i] with i left at col here.
                right[i] = col as i16;
            }
            right[col] = right[col + 1];
        } else if clear[col + 1] != 0 {
            for i in left[col - 1] as usize..=col {
                right[i] = col as i16;
            }
            let mut i = col + 1;
            while i < right[col + 1] as usize {
                left[i] = col as i16;
                i += 1;
            }
            if right[col + 1] as usize == last {
                // C writes left_ptrs[row][i] with i left at the right edge.
                left[i] = col as i16;
            }
            left[col] = left[col - 1];
        } else {
            for i in left[col - 1] as usize..=col {
                right[i] = right[col + 1];
            }
            for i in col..=right[col + 1] as usize {
                left[i] = left[col - 1];
            }
        }
    }

    /// Whether nothing blocks sight on the straight line from
    /// (`col1`, `row1`) to (`col2`, `row2`), ends excluded.
    /// C: vision.c:clear_path()
    pub fn clear_path(&self, col1: i32, row1: i32, col2: i32, row2: i32) -> bool {
        if col1 < col2 {
            if row1 > row2 {
                self.quadrant1_path(row1, col1, row2, col2)
            } else {
                self.quadrant4_path(row1, col1, row2, col2)
            }
        } else if row1 > row2 {
            self.quadrant2_path(row1, col1, row2, col2)
        } else if row1 == row2 && col1 == col2 {
            true
        } else {
            self.quadrant3_path(row1, col1, row2, col2)
        }
    }

    /// Bresenham's line toward the upper right (quadrant I).
    /// C: vision.c:_q1_path()
    fn quadrant1_path(&self, srow: i32, scol: i32, y2: i32, x2: i32) -> bool {
        let (mut x, mut y) = (scol, srow);
        let (dx, dy) = (x2 - x, y - y2);
        let (dxs, dys) = (dx << 1, dy << 1);
        if dy > dx {
            let mut err = dxs - dy;
            for _ in (1..dy).rev() {
                if err >= 0 {
                    x += 1;
                    err -= dys;
                }
                y -= 1;
                err += dxs;
                if !self.is_clear(y, x) {
                    return false;
                }
            }
        } else {
            let mut err = dys - dx;
            for _ in (1..dx).rev() {
                if err >= 0 {
                    y -= 1;
                    err -= dxs;
                }
                x += 1;
                err += dys;
                if !self.is_clear(y, x) {
                    return false;
                }
            }
        }
        true
    }

    /// Quadrant IV: toward the lower right.
    /// C: vision.c:_q4_path()
    fn quadrant4_path(&self, srow: i32, scol: i32, y2: i32, x2: i32) -> bool {
        let (mut x, mut y) = (scol, srow);
        let (dx, dy) = (x2 - x, y2 - y);
        let (dxs, dys) = (dx << 1, dy << 1);
        if dy > dx {
            let mut err = dxs - dy;
            for _ in (1..dy).rev() {
                if err >= 0 {
                    x += 1;
                    err -= dys;
                }
                y += 1;
                err += dxs;
                if !self.is_clear(y, x) {
                    return false;
                }
            }
        } else {
            let mut err = dys - dx;
            for _ in (1..dx).rev() {
                if err >= 0 {
                    y += 1;
                    err -= dxs;
                }
                x += 1;
                err += dys;
                if !self.is_clear(y, x) {
                    return false;
                }
            }
        }
        true
    }

    /// Quadrant II: toward the upper left.
    /// C: vision.c:_q2_path()
    fn quadrant2_path(&self, srow: i32, scol: i32, y2: i32, x2: i32) -> bool {
        let (mut x, mut y) = (scol, srow);
        let (dx, dy) = (x - x2, y - y2);
        let (dxs, dys) = (dx << 1, dy << 1);
        if dy > dx {
            let mut err = dxs - dy;
            for _ in (1..dy).rev() {
                if err >= 0 {
                    x -= 1;
                    err -= dys;
                }
                y -= 1;
                err += dxs;
                if !self.is_clear(y, x) {
                    return false;
                }
            }
        } else {
            let mut err = dys - dx;
            for _ in (1..dx).rev() {
                if err >= 0 {
                    y -= 1;
                    err -= dxs;
                }
                x -= 1;
                err += dys;
                if !self.is_clear(y, x) {
                    return false;
                }
            }
        }
        true
    }

    /// Quadrant III: toward the lower left.
    /// C: vision.c:_q3_path()
    fn quadrant3_path(&self, srow: i32, scol: i32, y2: i32, x2: i32) -> bool {
        let (mut x, mut y) = (scol, srow);
        let (dx, dy) = (x - x2, y2 - y);
        let (dxs, dys) = (dx << 1, dy << 1);
        if dy > dx {
            let mut err = dxs - dy;
            for _ in (1..dy).rev() {
                if err >= 0 {
                    x -= 1;
                    err -= dys;
                }
                y += 1;
                err += dxs;
                if !self.is_clear(y, x) {
                    return false;
                }
            }
        } else {
            let mut err = dys - dx;
            for _ in (1..dx).rev() {
                if err >= 0 {
                    y += 1;
                    err -= dxs;
                }
                x -= 1;
                err += dys;
                if !self.is_clear(y, x) {
                    return false;
                }
            }
        }
        true
    }
}

/// Algorithm C's globals (`start_row`, `start_col`, `step`, `cs_rows`,
/// `cs_left`, `cs_right`) for one `view_from()`. Where C calls a function
/// on each visible position instead (`vis_func`, for `do_clear_area()`),
/// `visits` records the positions, in the order C would call it.
struct ViewState<'a, 'v> {
    vision: &'v Vision,
    start_row: i32,
    start_col: i32,
    step: i32,
    target: &'a mut CouldSeeTable,
    visits: Option<&'a mut Vec<(i16, i16)>>,
}

impl ViewState<'_, '_> {
    fn is_clear(&self, row: i32, col: i32) -> bool {
        self.vision.is_clear(row, col)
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
    fn mark_one_max(&mut self, row: i32, col: i32) {
        if let Some(v) = self.visits.as_deref_mut() {
            v.push((col as i16, row as i16));
            return;
        }
        let t = &mut *self.target;
        t.rows[row as usize][col as usize] = COULD_SEE;
        if t.row_max[row as usize] < col as i16 {
            t.row_max[row as usize] = col as i16;
        }
    }

    /// Sets only the row's left end (the boundary cases of `left_side()`).
    /// C macro: vision.c:set_min()
    fn mark_one_min(&mut self, row: i32, col: i32) {
        if let Some(v) = self.visits.as_deref_mut() {
            v.push((col as i16, row as i16));
            return;
        }
        let t = &mut *self.target;
        t.rows[row as usize][col as usize] = COULD_SEE;
        if t.row_min[row as usize] > col as i16 {
            t.row_min[row as usize] = col as i16;
        }
    }

    fn path_right(&self, row: i32, col: i32) -> bool {
        if self.step < 0 {
            self.vision
                .quadrant1_path(self.start_row, self.start_col, row, col)
        } else {
            self.vision
                .quadrant4_path(self.start_row, self.start_col, row, col)
        }
    }

    fn path_left(&self, row: i32, col: i32) -> bool {
        if self.step < 0 {
            self.vision
                .quadrant2_path(self.start_row, self.start_col, row, col)
        } else {
            self.vision
                .quadrant3_path(self.start_row, self.start_col, row, col)
        }
    }

    /// Marks what is visible in one quadrant of the right side.
    /// `limits` indexes `CIRCLE_DATA` for this row, if range-limited.
    /// C: vision.c:right_side()
    fn right_side(&mut self, row: i32, mut left: i32, mut right_mark: i32, limits: Option<usize>) {
        let nrow = row + self.step;
        let good_row = (0..ROWNO as i32).contains(&nrow);
        let deeper = good_row && limits.is_none_or(|l| CIRCLE_DATA[l] >= CIRCLE_DATA[l + 1]);
        let lim_max;
        let mut limits = limits;
        if let Some(l) = limits {
            lim_max = (self.start_col + i32::from(CIRCLE_DATA[l])).min(COLNO as i32 - 1);
            if right_mark > lim_max {
                right_mark = lim_max;
            }
            limits = Some(l + 1);
        } else {
            lim_max = COLNO as i32 - 1;
        }
        while left <= right_mark {
            let mut right_edge = i32::from(self.vision.right_limits[row as usize][left as usize]);
            if right_edge > lim_max {
                right_edge = lim_max;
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
            if left != self.start_col {
                while left <= right_edge {
                    if self.path_right(row, left) {
                        break;
                    }
                    left += 1;
                }
                if left > lim_max {
                    return;
                }
                if left == lim_max {
                    self.mark_one_max(row, lim_max);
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
                    && left == self.start_col
                    && self.start_col < COLNO as i32 - 1
                    && !self.is_clear(row, self.start_col + 1)
                {
                    right = self.start_col + 1;
                }
                if right > lim_max {
                    right = lim_max;
                }
                self.mark(row, left, right);
                if deeper {
                    self.right_side(nrow, left, right, limits);
                }
                left = right + 1;
            }
        }
    }

    /// The mirror image of `right_side()`.
    /// C: vision.c:left_side()
    fn left_side(&mut self, row: i32, mut left_mark: i32, mut right: i32, limits: Option<usize>) {
        let nrow = row + self.step;
        let good_row = (0..ROWNO as i32).contains(&nrow);
        let deeper = good_row && limits.is_none_or(|l| CIRCLE_DATA[l] >= CIRCLE_DATA[l + 1]);
        let lim_min;
        let mut limits = limits;
        if let Some(l) = limits {
            lim_min = (self.start_col - i32::from(CIRCLE_DATA[l])).max(0);
            if left_mark < lim_min {
                left_mark = lim_min;
            }
            limits = Some(l + 1);
        } else {
            lim_min = 0;
        }
        while right >= left_mark {
            let mut left_edge = i32::from(self.vision.left_limits[row as usize][right as usize]);
            if left_edge < lim_min {
                left_edge = lim_min;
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
            if right != self.start_col {
                while right >= left_edge {
                    if self.path_left(row, right) {
                        break;
                    }
                    right -= 1;
                }
                if right < lim_min {
                    return;
                }
                if right == lim_min {
                    self.mark_one_min(row, lim_min);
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
                    && right == self.start_col
                    && self.start_col > 0
                    && !self.is_clear(row, self.start_col - 1)
                {
                    left = self.start_col - 1;
                }
                if left < lim_min {
                    left = lim_min;
                }
                self.mark(row, left, right);
                if deeper {
                    self.left_side(nrow, left, right, limits);
                }
                right = left - 1;
            }
        }
    }
}

impl Vision {
    /// Everything visible from (`srow`, `scol`), within `range` (0 for no
    /// limit), into `target`.
    /// C: vision.c:view_from()
    fn view_from(
        &self,
        srow: i16,
        scol: i16,
        range: i32,
        target: &mut CouldSeeTable,
        visits: Option<&mut Vec<(i16, i16)>>,
    ) {
        let (srow_i, scol_i) = (i32::from(srow), i32::from(scol));
        let (mut left, mut right);
        if self.is_clear(srow_i, scol_i) {
            left = i32::from(self.left_limits[srow as usize][scol as usize]);
            right = i32::from(self.right_limits[srow as usize][scol as usize]);
        } else {
            left = if scol == 0 {
                0
            } else if self.is_clear(srow_i, scol_i - 1) {
                i32::from(self.left_limits[srow as usize][scol as usize - 1])
            } else {
                scol_i - 1
            };
            right = if scol_i == COLNO as i32 - 1 {
                COLNO as i32 - 1
            } else if self.is_clear(srow_i, scol_i + 1) {
                i32::from(self.right_limits[srow as usize][scol as usize + 1])
            } else {
                scol_i + 1
            };
        }
        let limits = if range != 0 {
            assert!(
                (1..=VISION_MAX_RADIUS).contains(&range),
                "view_from called with range {range}"
            );
            left = left.max(scol_i - range);
            right = right.min(scol_i + range);
            Some(circle_start(range) + 1)
        } else {
            None
        };
        let mut state = ViewState {
            vision: self,
            start_row: srow_i,
            start_col: scol_i,
            step: 0,
            target,
            visits,
        };
        if let Some(v) = state.visits.as_deref_mut() {
            v.extend((left..=right).map(|i| (i as i16, srow)));
        } else {
            let t = &mut *state.target;
            for i in left..=right {
                t.rows[srow as usize][i as usize] = COULD_SEE;
            }
            t.row_min[srow as usize] = left as i16;
            t.row_max[srow as usize] = right as i16;
        }
        let nrow = srow_i + 1;
        if nrow < ROWNO as i32 {
            state.step = 1;
            if scol_i < COLNO as i32 - 1 {
                state.right_side(nrow, scol_i, right, limits);
            }
            if scol != 0 {
                state.left_side(nrow, left, scol_i, limits);
            }
        }
        let nrow = srow_i - 1;
        if nrow >= 0 {
            state.step = -1;
            if scol_i < COLNO as i32 - 1 {
                state.right_side(nrow, scol_i, right, limits);
            }
            if scol != 0 {
                state.left_side(nrow, left, scol_i, limits);
            }
        }
    }
}

impl Game {
    /// C macro: youprop.h:Blind
    pub fn blind(&self) -> bool {
        let p = self.hero.properties[BLINDED];
        (p.intrinsic != 0 || p.extrinsic != 0) && p.blocked == 0
    }

    /// C macro: youprop.h:Levitation
    pub fn levitation(&self) -> bool {
        let p = self.hero.properties[LEVITATION];
        (p.intrinsic != 0 || p.extrinsic != 0) && p.blocked == 0
    }

    /// By itself or on a flying steed.
    /// C macro: youprop.h:Flying
    pub fn flying(&self) -> bool {
        let p = self.hero.properties[FLYING];
        let steed_flies = self
            .hero
            .steed
            .is_some_and(|s| self.monster_types[self.monsters.get(s).species as usize].is_flyer());
        (p.intrinsic != 0 || p.extrinsic != 0 || steed_flies) && p.blocked == 0
    }

    /// C macro: youprop.h:Deaf
    pub fn deaf(&self) -> bool {
        let p = self.hero.properties[DEAF];
        p.intrinsic != 0 || p.extrinsic != 0 || self.hero.roleplay.deaf
    }

    /// C macro: youprop.h:Underwater
    pub fn underwater(&self) -> bool {
        self.hero.underwater
    }

    /// Asleep or fainted.
    /// C: eat.c:is_fainted()
    /// C macro: youprop.h:Unaware
    pub fn unaware(&self) -> bool {
        const FAINTED: u32 = 5;
        self.unconscious() || (self.multi_turn < 0 && self.hero.hunger_state == FAINTED)
    }

    /// Whether the hero is helpless and not aware of it.
    /// C: trap.c:unconscious()
    pub fn unconscious(&self) -> bool {
        self.multi_turn < 0
            && (self.hero.fell_asleep_at != 0
                || self
                    .loop_state
                    .can_move_message
                    .as_deref()
                    .is_some_and(|m| {
                        ["You awake", "You regain con", "You are consci"]
                            .iter()
                            .any(|p| m.starts_with(p))
                    }))
    }

    /// C macro: youprop.h:See_invisible
    pub fn see_invisible(&self) -> bool {
        let p = self.hero.properties[SEE_INVIS];
        p.intrinsic != 0 || p.extrinsic != 0
    }

    /// Whether anything at (`x`, `y`) blocks sight: 1 for terrain, a
    /// closed door, a boulder or a mimic posing as one, 2 for a visible
    /// gas cloud, else 0.
    /// C: vision.c:does_block()
    pub fn does_block(&self, x: i16, y: i16) -> i32 {
        let cell = *self
            .level
            .cell(crate::level::Coord { x, y })
            .expect("a map position");
        const D_CLOSED: u8 = 0x04;
        const D_LOCKED: u8 = 0x08;
        const D_TRAPPED: u8 = 0x10;
        let terrain = cell.terrain;
        if terrain.is_obstructed()
            || terrain == Terrain::Tree
            || (terrain == Terrain::Door
                && cell.door_flags & (D_CLOSED | D_LOCKED | D_TRAPPED) != 0)
        {
            return 1;
        }
        // C also blocks moat for an underwater hero, who cannot be yet.
        if terrain == Terrain::Cloud || terrain == Terrain::Water || terrain == Terrain::LavaWall {
            return 1;
        }
        let mut object = self.level.objects_at[x as usize * ROWNO + y as usize];
        while let Some(o) = object {
            if self.objects.get(o).kind == BOULDER {
                return 1;
            }
            object = self.objects.get(o).next_here;
        }
        if let Some(monster) = self.monster_at_position(x, y) {
            let m = self.monsters.get(monster);
            const APPEARANCE_FURNITURE: u8 = 1;
            const APPEARANCE_OBJECT: u8 = 2;
            let blocker = (m.appearance_kind() == APPEARANCE_OBJECT
                && m.appearance == BOULDER as u32)
                || (m.appearance_kind() == APPEARANCE_FURNITURE
                    && (m.appearance == S_hcdoor
                        || m.appearance == S_vcdoor
                        || m.appearance < S_ndoor
                        || m.appearance == S_tree));
            if (!m.invisible || self.see_invisible()) && blocker {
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
                let pos = crate::level::Coord {
                    x: x as i16,
                    y: y as i16,
                };
                let terrain = self.level.cell(pos).expect("a map position").terrain;
                *b = terrain.is_obstructed() || self.does_block(x as i16, y as i16) != 0;
            }
        }
        let v = &mut self.vision;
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

    /// Makes (`x`, `y`) block sight.
    /// C: vision.c:block_point()
    pub fn block_point(&mut self, x: i16, y: i16) {
        self.vision.fill_point(y as usize, x as usize);
        if self.vision.vision_array(x, y) != 0 {
            self.vision.full_recalc = true;
        }
    }

    /// Makes (`x`, `y`) transparent.
    /// C: vision.c:unblock_point()
    pub fn unblock_point(&mut self, x: i16, y: i16) {
        self.vision.dig_point(y as usize, x as usize);
        if self.vision.vision_array(x, y) != 0 {
            self.vision.full_recalc = true;
        }
    }

    /// C: vision.c:recalc_block_point()
    pub fn recalculate_block_point(&mut self, x: i16, y: i16) {
        if self.does_block(x, y) != 0 {
            self.block_point(x, y);
        } else {
            self.unblock_point(x, y);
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
        self.vision.full_recalc = false;
        if self.making_level || !self.vision.initialized {
            return;
        }
        let next = self.vision.unused_could_see_table();
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        // The hero sees nothing, and nothing can see them, if swallowed or
        // refreshing.
        if self.hero.swallowed || control == 2 {
            // Nothing seen; get_unused_cs() cleared the new table.
        } else if self.blind() {
            // The could-see table still matters to monsters seeing the
            // hero; only the spots the hero saw before need redrawing.
            let mut table = std::mem::take(&mut self.vision.tables[next]);
            self.vision.view_from(hero_y, hero_x, 0, &mut table, None);
            self.vision.tables[next] = table;
            let old = self.vision.current;
            self.vision.current = next;
            for row in 0..ROWNO {
                let start =
                    self.vision.tables[old].row_min[row].min(self.vision.tables[next].row_min[row]);
                let stop =
                    self.vision.tables[old].row_max[row].max(self.vision.tables[next].row_max[row]);
                for col in start..=stop {
                    if self.vision.tables[old].rows[row][col as usize] & IN_SIGHT != 0 {
                        self.update_location(col, row as i16);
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
                let lo_col = (hero_x - 1).max(1);
                for row in hero_y - 1..=hero_y + 1 {
                    for col in lo_col..=hero_x + 1 {
                        if !crate::teleport::is_on_map(col, row) || !self.is_pool(col, row) {
                            continue;
                        }
                        let t = &mut self.vision.tables[next];
                        let r = row as usize;
                        t.row_min[r] = t.row_min[r].min(col);
                        t.row_max[r] = t.row_max[r].max(col);
                        t.rows[r][col as usize] = IN_SIGHT | COULD_SEE;
                    }
                }
            } else if self.hero.trap_turns != 0 && self.hero.trap_type == TT_PIT {
                // In a pit: only the spots next to the hero.
                let t = &mut self.vision.tables[next];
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
                    for col in t.row_min[r]..=t.row_max[r] {
                        t.rows[r][col as usize] = IN_SIGHT | COULD_SEE;
                    }
                }
            } else {
                // view_from() reads the clear map and pointers and writes
                // only the new table, which is taken out while it runs.
                let mut table = std::mem::take(&mut self.vision.tables[next]);
                self.vision.view_from(hero_y, hero_x, 0, &mut table, None);
                self.vision.tables[next] = table;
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
                        for col in start..=stop {
                            let old_row_val = self.vision.tables[next].rows[r][col as usize];
                            self.vision.tables[next].rows[r][col as usize] |= IN_SIGHT;
                            let pos = crate::level::Coord {
                                x: col as i16,
                                y: row as i16,
                            };
                            let oldseenv = self.level.seen_angles_at(pos);
                            self.set_level_seen_angles(col as i16, row as i16, SVALL);
                            if old_row_val & IN_SIGHT == 0 || oldseenv != SVALL {
                                self.update_location(col as i16, row as i16);
                            }
                        }
                        let t = &mut self.vision.tables[next];
                        t.row_min[r] = t.row_min[r].min(start as i16);
                        t.row_max[r] = t.row_max[r].max(stop as i16);
                    }
                } else {
                    self.vision.tables[next].rows[hero_y as usize][hero_x as usize] |= IN_SIGHT;
                    self.set_level_seen_angles(hero_x, hero_y, SVALL);
                    let t = &mut self.vision.tables[next];
                    t.row_min[hero_y as usize] = t.row_min[hero_y as usize].min(hero_x);
                    t.row_max[hero_y as usize] = t.row_max[hero_y as usize].max(hero_x);
                }
            }

            let nv = self.hero.night_vision_range;
            if has_night_vision && xray < nv {
                let t = &mut self.vision.tables[next];
                if nv == 0 {
                    t.rows[hero_y as usize][hero_x as usize] |= IN_SIGHT;
                    self.set_level_seen_angles(hero_x, hero_y, SVALL);
                    let t = &mut self.vision.tables[next];
                    t.row_min[hero_y as usize] = t.row_min[hero_y as usize].min(hero_x);
                    t.row_max[hero_y as usize] = t.row_max[hero_y as usize].max(hero_x);
                } else if nv > 0 {
                    let base = circle_start(nv);
                    for row in i32::from(hero_y) - nv..=i32::from(hero_y) + nv {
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
                        for col in start..=stop {
                            if t.rows[r][col as usize] != 0 {
                                t.rows[r][col as usize] |= IN_SIGHT;
                            }
                        }
                        t.row_min[r] = t.row_min[r].min(start as i16);
                        t.row_max[r] = t.row_max[r].max(stop as i16);
                    }
                }
            }
        }
        self.do_light_sources(next);

        let old = self.vision.current;
        self.vision.current = next;
        self.vision.column_bump[hero_x as usize] = 1;
        self.vision.column_bump[hero_x as usize + 1] = 1;
        for row in 0..ROWNO {
            let dy = (i32::from(hero_y) - row as i32).signum();
            let start =
                self.vision.tables[old].row_min[row].min(self.vision.tables[next].row_min[row]);
            let stop =
                self.vision.tables[old].row_max[row].max(self.vision.tables[next].row_max[row]);
            let mut svc = if start < hero_x {
                0
            } else if start > hero_x {
                2
            } else {
                1
            };
            let svr = (dy + 1) as usize;
            let mut col = start;
            while col <= stop {
                let c = col as usize;
                let next_v = self.vision.tables[next].rows[row][c];
                let old_v = self.vision.tables[old].rows[row][c];
                let sv = SEENV_MATRIX[svr][svc];
                let pos = crate::level::Coord {
                    x: col,
                    y: row as i16,
                };
                if next_v & IN_SIGHT != 0 {
                    let oldseenv = self.level.seen_angles_at(pos);
                    self.or_seen_angles(col, row as i16, sv);
                    if old_v & IN_SIGHT == 0 || oldseenv != self.level.seen_angles_at(pos) {
                        self.update_location(col, row as i16);
                    }
                } else if next_v & COULD_SEE != 0
                    && (self.level.cell(pos).expect("on the map").lit || next_v & TEMP_LIT != 0)
                {
                    let terrain = self.level.cell(pos).expect("on the map").terrain;
                    let mut seen = true;
                    if (terrain == Terrain::Door
                        || terrain == Terrain::SecretDoor
                        || terrain.is_wall())
                        && self.vision.clear[row][c] == 0
                    {
                        let dx = (i32::from(hero_x) - i32::from(col)).signum();
                        let fx = (i32::from(col) + dx) as usize;
                        let fy = (row as i32 + dy) as usize;
                        let flit = self
                            .level
                            .cell(crate::level::Coord {
                                x: fx as i16,
                                y: fy as i16,
                            })
                            .expect("on the map")
                            .lit;
                        seen = flit || self.vision.tables[next].rows[fy][fx] & TEMP_LIT != 0;
                    }
                    if seen {
                        self.vision.tables[next].rows[row][c] |= IN_SIGHT;
                        let oldseenv = self.level.seen_angles_at(pos);
                        self.or_seen_angles(col, row as i16, sv);
                        if old_v & IN_SIGHT == 0 || oldseenv != self.level.seen_angles_at(pos) {
                            self.update_location(col, row as i16);
                        }
                    } else if (old_v & IN_SIGHT != 0
                        || (next_v & COULD_SEE) ^ (old_v & COULD_SEE) != 0)
                        && col != 0
                    {
                        self.update_location(col, row as i16);
                    }
                } else if next_v & COULD_SEE != 0 && self.level.was_lit_at(pos) {
                    self.level.set_was_lit(pos, false);
                    self.update_location(col, row as i16);
                } else if (old_v & IN_SIGHT != 0 || (next_v & COULD_SEE) ^ (old_v & COULD_SEE) != 0)
                    && col != 0
                {
                    self.update_location(col, row as i16);
                }
                col += 1;
                svc = (svc as i16 + self.vision.column_bump[col as usize]) as usize;
            }
        }
        self.vision.column_bump[hero_x as usize] = 0;
        self.vision.column_bump[hero_x as usize + 1] = 0;
        self.update_location(hero_x, hero_y);
        // C can announce the monsters here, which does nothing unless the
        // accessibility option `mon_notices` is on.
    }

    /// Rogue-level vision, like the old rogue game: the whole room the
    /// hero is in (seen if it is lit), and always the spots next to the
    /// hero; into table `next`.
    /// C: vision.c:rogue_vision()
    fn rogue_vision(&mut self, next: usize) {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let here = *self
            .level
            .cell(crate::level::Coord {
                x: hero_x,
                y: hero_y,
            })
            .expect("the hero is on the map");
        let rnum = i32::from(here.room_no) - i32::from(crate::level::ROOM_OFFSET);
        if rnum >= 0 {
            let room = self.level.rooms[rnum as usize].clone();
            for zy in room.low_y - 1..=room.high_y + 1 {
                let (start, stop) = (room.low_x - 1, room.high_x + 1);
                let t = &mut self.vision.tables[next];
                t.row_min[zy as usize] = start;
                t.row_max[zy as usize] = stop;
                for zx in start..=stop {
                    if room.lit {
                        self.vision.tables[next].rows[zy as usize][zx as usize] =
                            COULD_SEE | IN_SIGHT;
                        self.set_level_seen_angles(zx, zy, SVALL);
                    } else {
                        self.vision.tables[next].rows[zy as usize][zx as usize] = COULD_SEE;
                    }
                }
            }
        }
        let in_door = here.terrain == Terrain::Door;
        let ylo = (hero_y - 1).max(0);
        let yhi = (hero_y + 1).min(ROWNO as i16 - 1);
        let xlo = (hero_x - 1).max(1);
        let xhi = (hero_x + 1).min(COLNO as i16 - 1);
        for zy in ylo..=yhi {
            let t = &mut self.vision.tables[next];
            let r = zy as usize;
            t.row_min[r] = t.row_min[r].min(xlo);
            t.row_max[r] = t.row_max[r].max(xhi);
            for zx in xlo..=xhi {
                self.vision.tables[next].rows[r][zx as usize] = COULD_SEE | IN_SIGHT;
                // Walls first seen from a doorway need redrawing now.
                if in_door && (zx == hero_x || zy == hero_y) {
                    self.update_location(zx, zy);
                }
            }
        }
    }

    /// Calls `func` on every spot within `range` of (`scol`, `srow`) that
    /// can be seen from there; around the hero, on what the hero could
    /// see. `detecting` says `func` is a detection function, which on the
    /// Planes of Water and Air reaches past what blocks vision.
    /// C: vision.c:do_clear_area()
    pub fn do_clear_area(
        &mut self,
        scol: i16,
        srow: i16,
        range: i32,
        detecting: bool,
        mut func: impl FnMut(&mut Game, i16, i16),
    ) {
        if scol != self.hero.position.x || srow != self.hero.position.y {
            let mut visits = Vec::new();
            let mut scratch = CouldSeeTable::default();
            self.vision
                .view_from(srow, scol, range, &mut scratch, Some(&mut visits));
            for (x, y) in visits {
                func(self, x, y);
            }
            return;
        }
        let override_vision = detecting
            && (self.topology.is_named(self.hero.level, "water")
                || self.topology.is_named(self.hero.level, "air"));
        assert!(
            (1..=VISION_MAX_RADIUS).contains(&range),
            "do_clear_area:  illegal range {range}"
        );
        if self.vision.full_recalc {
            self.recalculate_vision(0);
        }
        let base = circle_start(range);
        let max_y = (i32::from(srow) + range).min(ROWNO as i32 - 1);
        for y in (i32::from(srow) - range).max(0)..=max_y {
            let offset =
                i32::from(CIRCLE_DATA[base + (y - i32::from(srow)).unsigned_abs() as usize]);
            let min_x = (i32::from(scol) - offset).max(1);
            let max_x = (i32::from(scol) + offset).min(COLNO as i32 - 1);
            for x in min_x..=max_x {
                if self.vision.could_see(x as i16, y as i16) || override_vision {
                    func(self, x as i16, y as i16);
                }
            }
        }
    }

    /// How the hero perceives monster `monster`: C's `MONSEEN_*` bits.
    /// C: vision.c:howmonseen()
    pub fn how_monster_seen(&self, monster: crate::game::MonsterId) -> u32 {
        let useemon = self.can_see_monster(monster);
        let xray = self.hero.xray_range;
        let xraydist = if xray < 0 { -1 } else { xray * xray };
        let m = self.monsters.get(monster);
        let mut how_seen = 0;
        let normally = if m.worm_number != 0 {
            self.worm_known(monster)
        } else {
            self.vision.can_see_location(m.x, m.y) && self.vision.could_see(m.x, m.y)
        };
        if normally && self.monster_visible(monster) && !m.invisible {
            how_seen |= MONSEEN_NORMAL;
        }
        if useemon && m.invisible {
            how_seen |= MONSEEN_SEEINVIS;
        }
        if (!m.invisible || self.see_invisible()) && self.see_with_infrared(monster) {
            how_seen |= MONSEEN_INFRAVIS;
        }
        if self.telepathy_senses_monster(monster) {
            how_seen |= MONSEEN_TELEPAT;
        }
        if useemon && xraydist > 0 && self.distance_to_hero(m.x, m.y) <= xraydist {
            how_seen |= MONSEEN_XRAYVIS;
        }
        if self.detect_monsters() {
            how_seen |= MONSEEN_DETECT;
        }
        if self.match_warn_of_monster(monster) {
            how_seen |= MONSEEN_WARNMON;
        }
        how_seen
    }

    fn set_level_seen_angles(&mut self, x: i16, y: i16, sv: u8) {
        self.level.set_seen_angles(crate::level::Coord { x, y }, sv);
    }

    fn or_seen_angles(&mut self, x: i16, y: i16, sv: u8) {
        let pos = crate::level::Coord { x, y };
        let old = self.level.seen_angles_at(pos);
        self.level.set_seen_angles(pos, old | sv);
    }

    /// Lights the positions each light source reaches, in table `table`.
    /// C: light.c:do_light_sources()
    fn do_light_sources(&mut self, table: usize) {
        const LSF_SHOW: i16 = 0x1;
        let mut at_hero_range = 0;
        let hero = self.hero.position;
        for i in 0..self.lights.len() {
            let mut ls = self.lights[i];
            ls.flags &= !LSF_SHOW;
            match ls.id {
                crate::light::LightId::Object(object) => {
                    if let Some((x, y)) = self.object_location(object) {
                        (ls.x, ls.y) = (x, y);
                        ls.flags |= LSF_SHOW;
                    } else {
                        (ls.x, ls.y) = (0, 0);
                    }
                }
                crate::light::LightId::Flash => ls.flags |= LSF_SHOW,
                crate::light::LightId::Hero => {
                    (ls.x, ls.y) = (hero.x, hero.y);
                    ls.flags |= LSF_SHOW;
                }
                crate::light::LightId::Monster(monster) => {
                    let m = self.monsters.get(monster);
                    if m.x > 0 && !m.buried {
                        (ls.x, ls.y) = (m.x, m.y);
                        ls.flags |= LSF_SHOW;
                    } else {
                        (ls.x, ls.y) = (0, 0);
                    }
                }
            }
            let at_hero = ls.x == hero.x && ls.y == hero.y;
            if at_hero {
                if at_hero_range >= ls.range {
                    ls.flags &= !LSF_SHOW;
                } else {
                    at_hero_range = ls.range;
                }
            }
            self.lights[i] = ls;
            if ls.flags & LSF_SHOW == 0 {
                continue;
            }
            let base = circle_start(i32::from(ls.range));
            let max_y = (ls.y + ls.range).min(ROWNO as i16 - 1);
            let mut y = (ls.y - ls.range).max(0);
            while y <= max_y {
                let offset = CIRCLE_DATA[base + (y - ls.y).unsigned_abs() as usize];
                let min_x = (ls.x - offset).max(1);
                let max_x = (ls.x + offset).min(COLNO as i16 - 1);
                for x in min_x..=max_x {
                    let row = &self.vision.tables[table].rows[y as usize];
                    let lit = if at_hero {
                        row[x as usize] & COULD_SEE != 0
                    } else {
                        (ls.x == x && ls.y == y)
                            || self.vision.clear_path(
                                i32::from(ls.x),
                                i32::from(ls.y),
                                i32::from(x),
                                i32::from(y),
                            )
                    };
                    if lit {
                        self.vision.tables[table].rows[y as usize][x as usize] |= TEMP_LIT;
                    }
                }
                y += 1;
            }
        }
    }

    /// Where object `object` is on the map, if it is (C passes no flags here).
    /// C: zap.c:get_obj_location()
    pub fn object_location(&self, object: crate::game::ObjectId) -> Option<(i16, i16)> {
        use crate::object::{OBJ_FLOOR, OBJ_INVENT, OBJ_MINVENT};
        let o = self.objects.get(object);
        match o.location {
            OBJ_INVENT => Some((self.hero.position.x, self.hero.position.y)),
            OBJ_FLOOR => Some((o.x, o.y)),
            OBJ_MINVENT => {
                let m = self.monsters.get(o.carrier.expect("carried"));
                (m.x != 0).then_some((m.x, m.y))
            }
            _ => None,
        }
    }
}

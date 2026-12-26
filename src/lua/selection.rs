// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from selvar.c, nhlsel.c, sp_lev.c and
// rect.c. The Git history records each change and its date.
//
// Copyright (c) 2024 by Pasi Kallinen
// Copyright (c) 2018 by Pasi Kallinen
// Copyright (c) 1989 by Jean-Christophe Collet
// Copyright (c) 1990 by Jean-Christophe Collet
// NetHack may be freely redistributed.  See license for details.

//! Selections (`nhlsel.c`, `selvar.c`): sets of map locations that level
//! scripts build and act on.

use std::ffi::{CStr, c_int};

use super::ffi;
use super::{LUA_TFUNCTION, raise_error};

const LUA_TNUMBER: c_int = 3;
use crate::dungeon::level::{COLNO, Level, ROWNO};
use crate::game::Game;
use crate::level_generation::LevelGeneration;
use crate::level_generation::rooms::Rect;

const SELECTION_META: &CStr = c"selection";

/// C `struct selectionvar`. Like C's, its bounds are kept loosely:
/// clearing a point marks them dirty, a point set while they are dirty does
/// not grow them, and only `bounds_of()` recalculates them. The `and`, `or`,
/// `xor` and `-` operators read them as they are.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Selection {
    map: Vec<bool>,
    bounds: Rect,
    bounds_dirty: bool,
}

impl Default for Selection {
    /// C: selvar.c:selection_new()
    fn default() -> Self {
        Self {
            map: vec![false; COLNO * ROWNO],
            bounds: Rect {
                low_x: COLNO as i16,
                low_y: ROWNO as i16,
                high_x: 0,
                high_y: 0,
            },
            bounds_dirty: false,
        }
    }
}

impl Selection {
    /// C: selvar.c:selection_getpoint()
    pub(crate) fn get(&self, x: i16, y: i16) -> bool {
        (0 <= x && x < COLNO as i16 && 0 <= y && y < ROWNO as i16)
            && self.map[x as usize + y as usize * COLNO]
    }

    /// C: selvar.c:selection_setpoint()
    pub(super) fn set(&mut self, x: i16, y: i16, value: bool) {
        if !(0 <= x && x < COLNO as i16 && 0 <= y && y < ROWNO as i16) {
            return;
        }
        if value && !self.bounds_dirty {
            self.bounds.low_x = self.bounds.low_x.min(x);
            self.bounds.low_y = self.bounds.low_y.min(y);
            self.bounds.high_x = self.bounds.high_x.max(x);
            self.bounds.high_y = self.bounds.high_y.max(y);
        } else {
            // C tests the old point for 0, which never happens.
            self.bounds_dirty = true;
        }
        self.map[x as usize + y as usize * COLNO] = value;
    }

    /// Sets or clears every point.
    /// C: selvar.c:selection_clear()
    pub(super) fn clear(&mut self, value: bool) {
        self.map.fill(value);
        self.bounds = if value {
            Rect {
                low_x: 0,
                low_y: 0,
                high_x: COLNO as i16 - 1,
                high_y: ROWNO as i16 - 1,
            }
        } else {
            Rect {
                low_x: COLNO as i16,
                low_y: ROWNO as i16,
                high_x: 0,
                high_y: 0,
            }
        };
        self.bounds_dirty = false;
    }

    /// C: selvar.c:selection_recalc_bounds()
    fn recalculate_bounds(&mut self) {
        if !self.bounds_dirty {
            return;
        }
        self.bounds = Rect {
            low_x: COLNO as i16,
            low_y: ROWNO as i16,
            high_x: 0,
            high_y: 0,
        };
        let (w, h) = (COLNO as i16, ROWNO as i16);
        if let Some(left) = (0..w).find(|&x| (0..h).any(|y| self.get(x, y))) {
            let right = (left..w)
                .rev()
                .find(|&x| (0..h).any(|y| self.get(x, y)))
                .expect("column left has a point, so the search from the right finds one");
            let top = (0..h)
                .find(|&y| (left..=right).any(|x| self.get(x, y)))
                .expect("the columns from left to right hold a point, so a row has one");
            let bottom = (top..h)
                .rev()
                .find(|&y| (left..=right).any(|x| self.get(x, y)))
                .expect("the columns from left to right hold a point, so a row has one");
            self.bounds = Rect {
                low_x: left,
                low_y: top,
                high_x: right,
                high_y: bottom,
            };
        }
        self.bounds_dirty = false;
    }

    /// The bounds of the set points, or the whole map when none is set.
    /// C: selvar.c:selection_getbounds()
    pub(crate) fn bounds_of(&mut self) -> Rect {
        self.recalculate_bounds();
        if self.bounds.low_x >= COLNO as i16 {
            Rect {
                low_x: 0,
                low_y: 0,
                high_x: COLNO as i16 - 1,
                high_y: ROWNO as i16 - 1,
            }
        } else {
            self.bounds
        }
    }

    /// The points C `selection_iterate()` visits, in its order.
    /// C: selvar.c:selection_iterate()
    pub(super) fn iterate(&mut self) -> Vec<(i16, i16)> {
        let rect = self.bounds_of();
        let mut points = Vec::new();
        for x in rect.low_x..=rect.high_x {
            for y in rect.low_y..=rect.high_y {
                if crate::dungeon::level::is_on_map(x, y) && self.get(x, y) {
                    points.push((x, y));
                }
            }
        }
        points
    }

    /// Bresenham's line from (`x1`, `y1`) to (`x2`, `y2`).
    /// C: selvar.c:selection_do_line()
    fn do_line(&mut self, mut x1: i16, mut y1: i16, x2: i16, y2: i16) {
        let (step_x, dx) = if x1 < x2 { (1, x2 - x1) } else { (-1, x1 - x2) };
        let (step_y, dy) = if y1 < y2 { (1, y2 - y1) } else { (-1, y1 - y2) };
        let (dx, dy) = (i32::from(dx), i32::from(dy));
        self.set(x1, y1, true);
        if dx == 0 && dy == 0 {
            // A single point.
        } else if dx > dy {
            let (ai, bi) = ((dy - dx) * 2, dy * 2);
            let mut d0 = bi - dx;
            loop {
                if d0 >= 0 {
                    y1 += step_y;
                    d0 += ai;
                } else {
                    d0 += bi;
                }
                x1 += step_x;
                self.set(x1, y1, true);
                if x1 == x2 {
                    break;
                }
            }
        } else {
            let (ai, bi) = ((dx - dy) * 2, dx * 2);
            let mut d0 = bi - dy;
            loop {
                if d0 >= 0 {
                    x1 += step_x;
                    d0 += ai;
                } else {
                    d0 += bi;
                }
                y1 += step_y;
                self.set(x1, y1, true);
                if y1 == y2 {
                    break;
                }
            }
        }
    }

    /// A rough line, by recursive random midpoints.
    /// C: selvar.c:selection_do_randline()
    // C's own parameters, and the RNG.
    #[allow(clippy::too_many_arguments)]
    fn random_line(
        &mut self,
        rng: &mut nethack_data::rng::GameRng,
        x1: i16,
        y1: i16,
        x2: i16,
        y2: i16,
        mut rough: i32,
        mut rec: i32,
    ) {
        if rec < 1 || (x2 == x1 && y2 == y1) {
            return;
        }
        // C keeps rough in a schar.
        let span = i32::from((x2 - x1).abs().max((y2 - y1).abs()));
        if rough > span {
            rough = span;
        }
        let (mid_x, mid_y) = if rough < 2 {
            ((x1 + x2) / 2, (y1 + y2) / 2)
        } else {
            // Ends far off the map loop forever: UB-102, bug-compatible with C.
            loop {
                let dx = rng.below(rough) - rough / 2;
                let dy = rng.below(rough) - rough / 2;
                let mid_x = (x1 + x2) / 2 + dx as i16;
                let mid_y = (y1 + y2) / 2 + dy as i16;
                if !(mid_x > COLNO as i16 - 1 || mid_x < 0 || mid_y < 0 || mid_y > ROWNO as i16 - 1)
                {
                    break (mid_x, mid_y);
                }
            }
        };
        if !self.get(mid_x, mid_y) {
            self.set(mid_x, mid_y, true);
        }
        rough = (rough * 2) / 3;
        rec -= 1;
        self.random_line(rng, x1, y1, mid_x, mid_y, rough, rec);
        self.random_line(rng, mid_x, mid_y, x2, y2, rough, rec);
        self.set(x2, y2, true);
    }

    /// An ellipse around (`center_x`, `center_y`) with radii `a` and `b`, filled or
    /// not, by McIlroy's algorithm.
    /// C: selvar.c:selection_do_ellipse()
    fn do_ellipse(&mut self, center_x: i32, center_y: i32, a: i32, b: i32, filled: bool) {
        let (mut x, mut y) = (0i64, i64::from(b));
        let (a, b) = (i64::from(a), i64::from(b));
        let (a2, b2) = (a * a, b * b);
        let crit1 = -(a2 / 4 + a % 2 + b2);
        let crit2 = -(b2 / 4 + b % 2 + a2);
        let crit3 = -(b2 / 4 + b % 2);
        let mut t = -a2 * y;
        let (mut error_x, mut error_y) = (2 * b2 * x, -2 * a2 * y);
        let (error_x_change, error_y_change) = (2 * b2, 2 * a2);
        let mut width = 1;
        let (center_x, center_y) = (i64::from(center_x), i64::from(center_y));
        let set = |selection: &mut Self, x: i64, y: i64| selection.set(x as i16, y as i16, true);
        // C's parameter means "not filled", and it negates it.
        if !filled {
            while y >= 0 && x <= a {
                set(self, center_x + x, center_y + y);
                if x != 0 || y != 0 {
                    set(self, center_x - x, center_y - y);
                }
                if x != 0 && y != 0 {
                    set(self, center_x + x, center_y - y);
                    set(self, center_x - x, center_y + y);
                }
                if t + b2 * x <= crit1 || t + a2 * y <= crit3 {
                    x += 1;
                    error_x += error_x_change;
                    t += error_x;
                } else if t - a2 * y > crit2 {
                    y -= 1;
                    error_y += error_y_change;
                    t += error_y;
                } else {
                    x += 1;
                    error_x += error_x_change;
                    t += error_x;
                    y -= 1;
                    error_y += error_y_change;
                    t += error_y;
                }
            }
        } else {
            while y >= 0 && x <= a {
                if t + b2 * x <= crit1 || t + a2 * y <= crit3 {
                    x += 1;
                    error_x += error_x_change;
                    t += error_x;
                    width += 2;
                } else {
                    for i in 0..width {
                        set(self, center_x - x + i, center_y - y);
                    }
                    if y != 0 {
                        for i in 0..width {
                            set(self, center_x - x + i, center_y + y);
                        }
                    }
                    if t - a2 * y > crit2 {
                        y -= 1;
                        error_y += error_y_change;
                        t += error_y;
                    } else {
                        x += 1;
                        error_x += error_x_change;
                        t += error_x;
                        y -= 1;
                        error_y += error_y_change;
                        t += error_y;
                        width += 2;
                    }
                }
            }
        }
    }

    /// The selection's points whose neighbors in `direction` are in it too.
    /// C: selvar.c:selection_do_grow()
    pub(super) fn do_grow(&mut self, direction: i32) {
        const W_NORTH: i32 = 1;
        const W_SOUTH: i32 = 2;
        const W_EAST: i32 = 4;
        const W_WEST: i32 = 8;
        let mut tmp = Selection::default();
        let rect = self.bounds_of();
        let has = |dirs: i32| direction & dirs == dirs;
        for x in (rect.low_x - 1).max(0)..=(rect.high_x + 1).min(COLNO as i16 - 1) {
            for y in (rect.low_y - 1).max(0)..=(rect.high_y + 1).min(ROWNO as i16 - 1) {
                // Diagonals grow only when both neighbouring directions do.
                if (has(W_WEST) && self.get(x + 1, y))
                    || (has(W_WEST | W_NORTH) && self.get(x + 1, y + 1))
                    || (has(W_NORTH) && self.get(x, y + 1))
                    || (has(W_NORTH | W_EAST) && self.get(x - 1, y + 1))
                    || (has(W_EAST) && self.get(x - 1, y))
                    || (has(W_EAST | W_SOUTH) && self.get(x - 1, y - 1))
                    || (has(W_SOUTH) && self.get(x, y - 1))
                    || (has(W_SOUTH | W_WEST) && self.get(x + 1, y - 1))
                {
                    tmp.set(x, y, true);
                }
            }
        }
        let rect = tmp.bounds_of();
        for x in rect.low_x..=rect.high_x {
            for y in rect.low_y..=rect.high_y {
                if tmp.get(x, y) {
                    self.set(x, y, true);
                }
            }
        }
    }

    /// Adds the area around (`x`, `y`) that `check` accepts, flooding in
    /// the cardinal directions and, with `diagonals`, the diagonal ones.
    /// C: selvar.c:selection_floodfill()
    /// C: selvar.c:sel_flood_havepoint()
    pub(crate) fn flood_fill(
        &mut self,
        game: &Game,
        x: i16,
        y: i16,
        diagonals: bool,
        check: impl Fn(&Game, i16, i16) -> bool,
    ) {
        let mut tmp = Selection::default();
        let mut stack = vec![(x, y)];
        while let Some((x, y)) = stack.pop() {
            if crate::dungeon::level::is_on_map(x, y) {
                self.set(x, y, true);
                tmp.set(x, y, true);
            }
            let mut dirs = vec![(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)];
            if diagonals {
                dirs.extend([
                    (x + 1, y + 1),
                    (x - 1, y - 1),
                    (x - 1, y + 1),
                    (x + 1, y - 1),
                ]);
            }
            for (side_x, side_y) in dirs {
                if crate::dungeon::level::is_on_map(side_x, side_y)
                    && check(game, side_x, side_y)
                    && !tmp.get(side_x, side_y)
                    && !stack.contains(&(side_x, side_y))
                {
                    stack.push((side_x, side_y));
                }
            }
        }
    }

    /// The selection's shape and size, in words.
    /// C: selvar.c:selection_size_description()
    /// C: selvar.c:selection_is_irregular()
    pub(crate) fn size_description(&mut self) -> String {
        let rect = self.bounds_of();
        let irregular = (rect.low_x..=rect.high_x).any(|x| {
            (rect.low_y..=rect.high_y)
                .any(|y| crate::dungeon::level::is_on_map(x, y) && !self.get(x, y))
        });
        let (dx, dy) = (rect.high_x - rect.low_x + 1, rect.high_y - rect.low_y + 1);
        let shape = if irregular {
            "irregularly shaped"
        } else if dx == dy {
            "square"
        } else {
            "rectangular"
        };
        format!("{shape} {dx} by {dy}")
    }

    /// A random point of the selection, removed with `remove`.
    /// C: selvar.c:selection_rndcoord()
    pub(crate) fn random_coord(
        &mut self,
        rng: &mut nethack_data::rng::GameRng,
        remove: bool,
    ) -> Option<(i16, i16)> {
        let bounds = self.bounds_of();
        let points: Vec<(i16, i16)> = (bounds.low_x..=bounds.high_x)
            .flat_map(|x| (bounds.low_y..=bounds.high_y).map(move |y| (x, y)))
            .filter(|&(x, y)| self.get(x, y))
            .collect();
        if points.is_empty() {
            return None;
        }
        let (x, y) = points[rng.below(points.len() as i32) as usize];
        if remove {
            self.set(x, y, false);
        }
        Some((x, y))
    }

    /// C: selvar.c:selection_not()
    fn not(&mut self) {
        for x in 0..COLNO as i16 {
            for y in 0..ROWNO as i16 {
                let v = !self.get(x, y);
                self.set(x, y, v);
            }
        }
        self.bounds_of();
    }
}

#[repr(C)]
struct LuaSelection {
    slot: usize,
}

unsafe fn game<'a>(state: *mut ffi::lua_State) -> &'a mut Game {
    // SAFETY: every function here is registered with its state's game cell
    // as its first upvalue.
    unsafe { &mut *super::upvalue_game(state) }
}

pub(super) unsafe fn check(state: *mut ffi::lua_State, index: c_int) -> usize {
    unsafe {
        ffi::luaL_checkudata(state, index, SELECTION_META.as_ptr())
            .cast::<LuaSelection>()
            .read()
            .slot
    }
}

/// C: nhlsel.c:l_selection_push_copy()
pub(super) unsafe fn push(state: *mut ffi::lua_State, game: &mut Game, selection: Selection) {
    let slot = match game
        .level_generation
        .lua_selection_slots
        .iter()
        .position(Option::is_none)
    {
        Some(slot) => {
            game.level_generation.lua_selection_slots[slot] = Some(selection);
            slot
        }
        None => {
            game.level_generation
                .lua_selection_slots
                .push(Some(selection));
            game.level_generation.lua_selection_slots.len() - 1
        }
    };
    unsafe {
        ffi::lua_newuserdatauv(state, size_of::<LuaSelection>(), 0)
            .cast::<LuaSelection>()
            .write(LuaSelection { slot });
        ffi::luaL_setmetatable(state, SELECTION_META.as_ptr());
    }
}

impl LevelGeneration {
    /// The selection in `slot`.
    fn selection_at(&mut self, slot: usize) -> &mut Selection {
        self.lua_selection_slots[slot]
            .as_mut()
            .expect("a selection's userdata keeps its slot filled until it is collected")
    }

    /// C `gc.coder ? gc.coder->croom : NULL`.
    fn selection_current_room(&self) -> Option<crate::dungeon::level::RoomHandle> {
        self.level_script.as_ref().and(self.current_room)
    }
}

/// A script coordinate made absolute, as C does with `ANY_LOC`.
fn abs_coord(game: &mut Game, x: i16, y: i16) -> (i16, i16) {
    let room = game.level_generation.selection_current_room();
    super::des::location_coord(
        game,
        super::des::ANY_LOC,
        room,
        super::des::ScriptCoord::pack(x, y),
    )
}

impl LevelGeneration {
    /// C: sp_lev.c:cvt_to_relcoord()
    fn to_relative_coord(&self, level: &Level, x: i16, y: i16) -> (i16, i16) {
        match self.selection_current_room() {
            Some(room) => {
                let room = level.room(room);
                (x - room.low_x, y - room.low_y)
            }
            None => (x - self.map_origin_x, y - self.map_origin_y),
        }
    }
}

/// C: nhlsel.c:l_selection_room()
/// C: selvar.c:selection_from_mkroom()
unsafe extern "C" fn selection_room(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            let game = game(state);
            let mut current_room = None;
            if argument_count == 1 {
                let i = ffi::luaL_checkinteger(state, -1);
                if (0..game.level.rooms.len() as i64).contains(&i) {
                    current_room = Some(crate::dungeon::level::RoomHandle::Room(i as usize));
                }
            }
            let current_room = current_room.or(game.level_generation.current_room);
            let mut selection = Selection::default();
            if let Some(room_index) = current_room {
                let room = game.level.room(room_index);
                let room_no = game.level.room_no(room_index);
                for y in room.low_y..=room.high_y {
                    for x in room.low_x..=room.high_x {
                        let cell = game
                            .level
                            .cell(nethack_data::support::coord::Coord { x, y })
                            .expect("a room lies within the level's cells");
                        if crate::dungeon::level::is_on_map(x, y)
                            && !cell.edge
                            && cell.room_no == room_no
                        {
                            selection.set(x, y, true);
                        }
                    }
                }
            }
            push(state, game, selection);
        }
        1
    })
}

/// C: nhlsel.c:l_selection_new()
unsafe extern "C" fn selection_new(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe { push(state, game(state), Selection::default()) };
        1
    })
}

/// C: nhlsel.c:l_selection_clone()
/// C: selvar.c:selection_clone()
unsafe extern "C" fn selection_clone(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let slot = check(state, 1);
            let game = game(state);
            let copy = game.level_generation.selection_at(slot).clone();
            push(state, game, copy);
        }
        1
    })
}

/// C: nhlsel.c:l_selection_getpoint()
unsafe extern "C" fn selection_get_point(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let slot = check(state, 1);
            // C lua_remove(L, 1)
            ffi::lua_rotate(state, 1, -1);
            ffi::lua_settop(state, -2);
            let (x, y) = match ffi::lua_gettop(state) {
                2 => (
                    ffi::lua_tointegerx(state, 1, std::ptr::null_mut()) as i16,
                    ffi::lua_tointegerx(state, 2, std::ptr::null_mut()) as i16,
                ),
                1 if ffi::lua_type(state, 1) == super::LUA_TTABLE => {
                    super::des::table_coord_at(state, 1).unwrap_or((-1, -1))
                }
                _ => return raise_error(state, "l_selection_getpoint: Incorrect params"),
            };
            let game = game(state);
            let room = game.level_generation.selection_current_room();
            let (x, y) = super::des::location_coord(
                game,
                super::des::ANY_LOC,
                room,
                super::des::ScriptCoord::from_script(x, y),
            );
            let value = game.level_generation.selection_at(slot).get(x, y);
            ffi::lua_settop(state, 0);
            ffi::lua_pushinteger(state, i64::from(value));
        }
        1
    })
}

/// C: nhlsel.c:l_selection_setpoint()
unsafe extern "C" fn selection_set_point(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            let game = game(state);
            let (slot, x, y, value);
            if argument_count == 0 {
                push(state, game, Selection::default());
                (slot, x, y, value) = (check(state, 1), -1, -1, 1);
            } else if argument_count == 1 {
                (slot, x, y, value) = (check(state, 1), -1, -1, 1);
            } else if argument_count == 2 {
                let (start_x, start_y) = (
                    ffi::luaL_checkinteger(state, 1) as i16,
                    ffi::luaL_checkinteger(state, 2) as i16,
                );
                ffi::lua_settop(state, -3);
                push(state, game, Selection::default());
                (slot, x, y, value) = (check(state, 1), start_x, start_y, 1);
            } else {
                slot = check(state, 1);
                x = ffi::luaL_checkinteger(state, 2) as i16;
                y = ffi::luaL_checkinteger(state, 3) as i16;
                value = if ffi::lua_type(state, 4) <= 0 {
                    1
                } else {
                    ffi::luaL_checkinteger(state, 4)
                };
            }
            let room = game.level_generation.selection_current_room();
            let (x, y) = super::des::location_coord(
                game,
                super::des::ANY_LOC,
                room,
                super::des::ScriptCoord::from_script(x, y),
            );
            game.level_generation
                .selection_at(slot)
                .set(x, y, value != 0);
            ffi::lua_settop(state, 1);
        }
        1
    })
}

/// A selection to draw on with two coordinates: a copy of the given one,
/// or a new one (C `params_sel_2coords()` followed by a clone).
/// C: nhlsel.c:params_sel_2coords()
unsafe fn selection_two_coords(
    state: *mut ffi::lua_State,
    what: &str,
) -> Option<(Selection, [i16; 4])> {
    unsafe {
        let argument_count = ffi::lua_gettop(state);
        let int = |i| ffi::luaL_checkinteger(state, i) as i16;
        let game = game(state);
        let (base, c) = match argument_count {
            4 => (Selection::default(), [int(1), int(2), int(3), int(4)]),
            5 => {
                let slot = check(state, 1);
                // The copy is made after the checks that can raise, so that
                // no owned value is in this frame when Lua longjmps out.
                let c = [int(2), int(3), int(4), int(5)];
                (game.level_generation.selection_at(slot).clone(), c)
            }
            _ => {
                raise_error(state, format!("selection.{what}: illegal arguments"));
                return None;
            }
        };
        let (x1, y1) = abs_coord(game, c[0], c[1]);
        let (x2, y2) = abs_coord(game, c[2], c[3]);
        Some((base, [x1, y1, x2, y2]))
    }
}

/// C: nhlsel.c:l_selection_line()
unsafe extern "C" fn selection_line(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let Some((mut s, [x1, y1, x2, y2])) = selection_two_coords(state, "line") else {
                return 0;
            };
            s.do_line(x1, y1, x2, y2);
            push(state, game(state), s);
        }
        1
    })
}

/// C: nhlsel.c:l_selection_rect()
unsafe extern "C" fn selection_rect(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let Some((mut s, [x1, y1, x2, y2])) = selection_two_coords(state, "rect") else {
                return 0;
            };
            s.do_line(x1, y1, x2, y1);
            s.do_line(x1, y1, x1, y2);
            s.do_line(x2, y1, x2, y2);
            s.do_line(x1, y2, x2, y2);
            push(state, game(state), s);
        }
        1
    })
}

/// C: nhlsel.c:l_selection_fillrect()
unsafe extern "C" fn selection_fill_rect(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let Some((mut s, [x1, y1, x2, y2])) = selection_two_coords(state, "fillrect") else {
                return 0;
            };
            if x1 == x2 {
                for y in y1..=y2 {
                    s.set(x1, y, true);
                }
            } else {
                for y in y1..=y2 {
                    s.do_line(x1, y, x2, y);
                }
            }
            push(state, game(state), s);
        }
        1
    })
}

/// C: nhlsel.c:l_selection_randline()
unsafe extern "C" fn selection_random_line(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            let int = |i| ffi::luaL_checkinteger(state, i) as i16;
            let game = game(state);
            let (mut s, c, roughness) = if argument_count == 6 {
                let slot = check(state, 1);
                // Copied after the checks that can raise (docs/unsafe-audit.md).
                let (c, roughness) = ([int(2), int(3), int(4), int(5)], int(6));
                (
                    game.level_generation.selection_at(slot).clone(),
                    c,
                    roughness,
                )
            } else if argument_count == 5 && ffi::lua_type(state, 1) == LUA_TNUMBER {
                (
                    Selection::default(),
                    [int(1), int(2), int(3), int(4)],
                    int(5),
                )
            } else {
                // C goes on with a zero line on the selection given.
                let slot = check(state, 1);
                (game.level_generation.selection_at(slot).clone(), [0; 4], 7)
            };
            let (x1, y1) = abs_coord(game, c[0], c[1]);
            let (x2, y2) = abs_coord(game, c[2], c[3]);
            s.random_line(
                &mut game.rng,
                x1,
                y1,
                x2,
                y2,
                i32::from(roughness as i8),
                12,
            );
            push(state, game, s);
        }
        1
    })
}

/// C: nhlsel.c:l_selection_match()
unsafe extern "C" fn selection_match(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            if ffi::lua_gettop(state) != 1 {
                return raise_error(state, "wrong parameters");
            }
            let text = CStr::from_ptr(ffi::luaL_checklstring(state, 1, std::ptr::null_mut()))
                .to_bytes()
                .to_vec();
            let Some(map_fragment) = super::des::rooms_and_maps::MapFragment::from_str(&text)
            else {
                return raise_error(state, "Map data error");
            };
            if let Some(err) = map_fragment.error() {
                return raise_error(state, err);
            }
            let game = game(state);
            let mut s = Selection::default();
            for y in 0..=ROWNO as i16 {
                for x in 1..COLNO as i16 {
                    let m = game.level.map_fragment_match(&map_fragment, x, y);
                    s.set(x, y, m);
                }
            }
            // Unless (0, 1) matched, the bounds would be empty.
            s.recalculate_bounds();
            ffi::lua_settop(state, 0);
            push(state, game, s);
        }
        1
    })
}

/// C: nhlsel.c:l_selection_flood()
/// C: sp_lev.c:set_floodfillchk_match_under()
/// C: sp_lev.c:floodfillchk_match_under()
/// C: selvar.c:selection_floodfill()
unsafe extern "C" fn selection_flood(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            if !(argument_count == 2 || argument_count == 3) {
                return raise_error(state, "wrong parameters");
            }
            let x = ffi::luaL_checkinteger(state, 1) as i16;
            let y = ffi::luaL_checkinteger(state, 2) as i16;
            let diagonals = argument_count == 3 && ffi::lua_toboolean(state, 3) != 0;
            ffi::lua_settop(state, 0);
            let game = game(state);
            let mut s = Selection::default();
            let (x, y) = abs_coord(game, x, y);
            if crate::dungeon::level::is_on_map(x, y) {
                let under = game
                    .level
                    .cell(nethack_data::support::coord::Coord { x, y })
                    .expect("is_on_map() was checked just before")
                    .terrain;
                let check = |game: &Game, x: i16, y: i16| {
                    game.level
                        .cell(nethack_data::support::coord::Coord { x, y })
                        .expect("flood_fill() checks only spots on the map")
                        .terrain
                        == under
                };
                s.flood_fill(game, x, y, diagonals, check);
            }
            push(state, game, s);
        }
        1
    })
}

/// C: nhlsel.c:l_selection_circle()
/// C: nhlsel.c:l_selection_ellipse()
unsafe fn ellipse(state: *mut ffi::lua_State, circle: bool) -> c_int {
    unsafe {
        let argument_count = ffi::lua_gettop(state);
        let int = |i| ffi::luaL_checkinteger(state, i) as i32;
        let opt = |i| {
            if ffi::lua_type(state, i) <= 0 {
                0
            } else {
                int(i)
            }
        };
        let game = game(state);
        let n = if circle { 3 } else { 4 };
        // (selection slot, x, y, r1, r2, filled)
        let (slot, x, y, r1, r2, filled);
        let radii = |first: c_int| {
            let r1 = int(first);
            (r1, if circle { r1 } else { int(first + 1) })
        };
        if argument_count == n {
            (x, y) = (int(1), int(2));
            (r1, r2) = radii(3);
            filled = 0;
            ffi::lua_settop(state, 0);
            push(state, game, Selection::default());
            slot = check(state, 1);
        } else if argument_count == n + 1 && ffi::lua_type(state, 1) == LUA_TNUMBER {
            (x, y) = (int(1), int(2));
            (r1, r2) = radii(3);
            filled = if circle { int(4) } else { opt(5) };
            ffi::lua_settop(state, 0);
            push(state, game, Selection::default());
            slot = check(state, 1);
        } else if argument_count == n + 1 || argument_count == n + 2 {
            slot = check(state, 1);
            (x, y) = (int(2), int(3));
            (r1, r2) = radii(4);
            filled = opt(n + 2);
        } else {
            return raise_error(state, "wrong parameters");
        }
        let (x, y) = abs_coord(game, x as i16, y as i16);
        game.level_generation.selection_at(slot).do_ellipse(
            i32::from(x),
            i32::from(y),
            r1,
            r2,
            filled != 0,
        );
        ffi::lua_settop(state, 1);
    }
    1
}

unsafe extern "C" fn selection_circle(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || unsafe { ellipse(state, true) })
}

unsafe extern "C" fn selection_ellipse(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || unsafe { ellipse(state, false) })
}

/// C: nhlsel.c:l_selection_gradient()
/// C: selvar.c:selection_do_gradient()
/// C: selvar.c:line_dist_coord()
/// C: sp_lev.c:cvt_to_abscoord()
unsafe extern "C" fn selection_gradient(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        const GRADTYPES: [*const std::ffi::c_char; 3] =
            [c"radial".as_ptr(), c"square".as_ptr(), std::ptr::null()];
        unsafe {
            if !(ffi::lua_gettop(state) == 1 && ffi::lua_type(state, 1) == super::LUA_TTABLE) {
                return raise_error(state, "selection.gradient requires table argument");
            }
            super::des::rooms_and_maps::check_param_table(state);
            let square = super::des::table_option(state, c"type", c"radial", &GRADTYPES) == 1;
            let required = |name: &CStr| {
                ffi::lua_getfield(state, 1, name.as_ptr());
                let v = ffi::luaL_checkinteger(state, -1);
                ffi::lua_settop(state, -2);
                v as i16
            };
            let (x, y) = (required(c"x"), required(c"y"));
            let x2 = super::des::table_int(state, c"x2", -1);
            let y2 = super::des::table_int(state, c"y2", -1);
            let game = game(state);
            let abs = |game: &Game, x: i16, y: i16| match game
                .level_generation
                .selection_current_room()
            {
                Some(room) => {
                    let room = game.level.room(room);
                    (x + room.low_x, y + room.low_y)
                }
                None => (
                    x + game.level_generation.map_origin_x,
                    y + game.level_generation.map_origin_y,
                ),
            };
            let (x, y) = abs(game, x, y);
            let (mut x2, mut y2) = abs(game, x2, y2);
            let mut max_distance = i64::from(required(c"maxdist"));
            let mut min_distance = i64::from(super::des::table_int(state, c"mindist", 0));
            ffi::lua_settop(state, 0);
            let game = self::game(state);
            if x2 == -1 && y2 == -1 {
                (x2, y2) = (x, y);
            }
            let mut s = Selection::default();
            if min_distance > max_distance {
                std::mem::swap(&mut min_distance, &mut max_distance);
            }
            let distance_span = (max_distance * max_distance - min_distance * min_distance).max(1);
            let (x, y, x2, y2) = (i64::from(x), i64::from(y), i64::from(x2), i64::from(y2));
            let line_distance = |x3: i64, y3: i64| -> i64 {
                let (offset_x, offset_y) = (x2 - x, y2 - y);
                let s = offset_x * offset_x + offset_y * offset_y;
                if x == x2 && y == y2 {
                    return (x - x3) * (x - x3) + (y - y3) * (y - y3);
                }
                let mut lu = ((x3 - x) * offset_x + (y3 - y) * offset_y) as f32 / s as f32;
                lu = lu.clamp(0.0, 1.0);
                let left = (x as f32 + lu * offset_x as f32) as i64;
                let top = (y as f32 + lu * offset_y as f32) as i64;
                (left - x3) * (left - x3) + (top - y3) * (top - y3)
            };
            for dx in 0..COLNO as i64 {
                for dy in 0..ROWNO as i64 {
                    let d0 = if square {
                        let d1 = line_distance(x, dy);
                        let d2 = line_distance(dx, y);
                        let d3 = line_distance(x2, dy);
                        let d4 = line_distance(dx, y2);
                        let d5 = line_distance(dx, dy);
                        d5.min(d1.max(d2).min(d3.max(d4)))
                    } else {
                        line_distance(dx, dy)
                    };
                    if d0 <= min_distance * min_distance
                        || (d0 <= max_distance * max_distance
                            && d0 - min_distance * min_distance
                                < i64::from(game.rng.below(distance_span as i32)))
                    {
                        s.set(dx as i16, dy as i16, true);
                    }
                }
            }
            push(state, game, s);
        }
        1
    })
}

/// C: nhlsel.c:l_selection_getbounds()
unsafe extern "C" fn selection_bounds(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let slot = check(state, 1);
            let rect = game(state).level_generation.selection_at(slot).bounds_of();
            ffi::lua_settop(state, 0);
            ffi::lua_createtable(state, 0, 4);
            super::des::rooms_and_maps::set_int(state, c"lx", i64::from(rect.low_x));
            super::des::rooms_and_maps::set_int(state, c"ly", i64::from(rect.low_y));
            super::des::rooms_and_maps::set_int(state, c"hx", i64::from(rect.high_x));
            super::des::rooms_and_maps::set_int(state, c"hy", i64::from(rect.high_y));
        }
        1
    })
}

/// C: nhlsel.c:l_selection_size_description()
unsafe extern "C" fn selection_size_description(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            if ffi::lua_gettop(state) != 1 {
                return raise_error(state, "wrong parameters");
            }
            let slot = check(state, 1);
            let text = game(state)
                .level_generation
                .selection_at(slot)
                .size_description();
            let text = std::ffi::CString::new(text)
                .expect("size_description() writes words and numbers only");
            ffi::lua_pushstring(state, text.as_ptr());
        }
        1
    })
}

/// The `and`, `or`, `xor` and `-` operators, over the union of the two
/// selections' bounds as they stand.
/// C: nhlsel.c:l_selection_and()
/// C: nhlsel.c:l_selection_or()
/// C: nhlsel.c:l_selection_xor()
/// C: nhlsel.c:l_selection_sub()
/// C: rect.c:rect_bounds()
unsafe fn binary_op(state: *mut ffi::lua_State, op: fn(bool, bool) -> bool, kind: u8) -> c_int {
    unsafe {
        let (a, b) = (check(state, 1), check(state, 2));
        let game = game(state);
        let (first, second) = (
            game.level_generation.selection_at(a).clone(),
            game.level_generation.selection_at(b).clone(),
        );
        let rect = Rect {
            low_x: first.bounds.low_x.min(second.bounds.low_x),
            low_y: first.bounds.low_y.min(second.bounds.low_y),
            high_x: first.bounds.high_x.max(second.bounds.high_x),
            high_y: first.bounds.high_y.max(second.bounds.high_y),
        };
        let mut r = Selection::default();
        for x in rect.low_x..=rect.high_x {
            for y in rect.low_y..=rect.high_y {
                r.set(x, y, op(first.get(x, y), second.get(x, y)));
            }
        }
        match kind {
            // or
            1 => r.bounds = rect,
            // xor and sub
            2 => r.recalculate_bounds(),
            _ => {}
        }
        ffi::lua_settop(state, 0);
        push(state, game, r);
    }
    1
}

unsafe extern "C" fn selection_and(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || unsafe { binary_op(state, |a, b| a & b, 0) })
}

unsafe extern "C" fn selection_or(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || unsafe { binary_op(state, |a, b| a | b, 1) })
}

unsafe extern "C" fn selection_xor(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || unsafe { binary_op(state, |a, b| a ^ b, 2) })
}

unsafe extern "C" fn selection_sub(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || unsafe { binary_op(state, |a, b| (a ^ b) & a, 2) })
}

/// C: nhlsel.c:l_selection_filter_percent()
/// C: selvar.c:selection_filter_percent()
unsafe extern "C" fn selection_percentage(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let slot = check(state, 1);
            let percent = ffi::luaL_checkinteger(state, 2) as i32;
            let game = game(state);
            let bounds = game.level_generation.selection_at(slot).bounds_of();
            let source = game.level_generation.selection_at(slot).clone();
            let mut result = Selection::default();
            for x in bounds.low_x..=bounds.high_x {
                for y in bounds.low_y..=bounds.high_y {
                    if source.get(x, y) && game.rng.below(100) < percent {
                        result.set(x, y, true);
                    }
                }
            }
            push(state, game, result);
        }
        1
    })
}

/// C: nhlsel.c:l_selection_filter_mapchar()
/// C: selvar.c:selection_filter_mapchar()
unsafe extern "C" fn selection_filter_map_char(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let slot = check(state, 1);
            let map_char = CStr::from_ptr(ffi::luaL_checklstring(state, 2, std::ptr::null_mut()));
            let terrain = super::des::rooms_and_maps::check_map_char(map_char.to_str().ok());
            let lit = if ffi::lua_type(state, 3) <= 0 {
                -2
            } else {
                ffi::luaL_checkinteger(state, 3) as i32
            };
            if terrain == super::des::rooms_and_maps::INVALID_TYPE {
                return raise_error(state, "Erroneous map char");
            }
            let game = game(state);
            let bounds = game.level_generation.selection_at(slot).bounds_of();
            let source = game.level_generation.selection_at(slot).clone();
            let mut result = Selection::default();
            for x in bounds.low_x..=bounds.high_x {
                for y in bounds.low_y..=bounds.high_y {
                    let cell = *game
                        .level
                        .cell(nethack_data::support::coord::Coord { x, y })
                        .expect("a selection's bounds lie within the level's cells");
                    if !source.get(x, y)
                        || !super::des::rooms_and_maps::match_map_types(terrain, cell.terrain)
                    {
                        continue;
                    }
                    match lit {
                        -1 => result.set(x, y, game.rng.below(2) != 0),
                        0 | 1 => {
                            if cell.lit == (lit != 0) {
                                result.set(x, y, true);
                            }
                        }
                        _ => result.set(x, y, true),
                    }
                }
            }
            push(state, game, result);
        }
        1
    })
}

/// A copy of the selection with every point flipped, or with no argument
/// every point set.
/// C: nhlsel.c:l_selection_not()
/// C: selvar.c:selection_not()
unsafe extern "C" fn selection_negate(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            let game = game(state);
            let result = if argument_count == 0 {
                let mut s = Selection::default();
                s.clear(true);
                s
            } else {
                let slot = check(state, 1);
                let mut s = game.level_generation.selection_at(slot).clone();
                s.not();
                s
            };
            push(state, game, result);
        }
        1
    })
}

/// A copy of the selection grown by one square in the given directions.
/// C: nhlsel.c:l_selection_grow()
/// C: sp_lev.c:random_wdir()
unsafe extern "C" fn selection_grow(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        const W_NORTH: i32 = 1;
        const W_SOUTH: i32 = 2;
        const W_EAST: i32 = 4;
        const W_WEST: i32 = 8;
        const W_ANY: i32 = W_NORTH | W_SOUTH | W_EAST | W_WEST;
        const W_RANDOM: i32 = -1;
        const GROWDIRS: [*const std::ffi::c_char; 7] = [
            c"all".as_ptr(),
            c"random".as_ptr(),
            c"north".as_ptr(),
            c"west".as_ptr(),
            c"east".as_ptr(),
            c"south".as_ptr(),
            std::ptr::null(),
        ];
        const GROWDIRS2I: [i32; 6] = [W_ANY, W_RANDOM, W_NORTH, W_WEST, W_EAST, W_SOUTH];
        unsafe {
            let slot = check(state, 1);
            let mut direction = GROWDIRS2I
                [ffi::luaL_checkoption(state, 2, c"all".as_ptr(), GROWDIRS.as_ptr()) as usize];
            let game = game(state);
            let mut result = game.level_generation.selection_at(slot).clone();
            if direction == W_RANDOM {
                direction = [W_NORTH, W_SOUTH, W_EAST, W_WEST][game.rng.below(4) as usize];
            }
            result.do_grow(direction);
            push(state, game, result);
        }
        1
    })
}

/// C: nhlsel.c:l_selection_numpoints()
unsafe extern "C" fn selection_point_count(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let slot = check(state, 1);
            let s = game(state).level_generation.selection_at(slot);
            let rect = s.bounds_of();
            let count = (rect.low_x..=rect.high_x)
                .flat_map(|x| (rect.low_y..=rect.high_y).map(move |y| (x, y)))
                .filter(|&(x, y)| s.get(x, y))
                .count();
            ffi::lua_settop(state, 0);
            ffi::lua_pushinteger(state, count as i64);
        }
        1
    })
}

/// C: nhlsel.c:l_selection_rndcoord()
/// C: selvar.c:selection_rndcoord()
unsafe extern "C" fn selection_random_coord(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let slot = check(state, 1);
            let remove = ffi::lua_gettop(state) >= 2 && ffi::luaL_checkinteger(state, 2) != 0;
            let game = game(state);
            let mut picked = game.level_generation.selection_at(slot).clone();
            let selected = picked.random_coord(&mut game.rng, remove);
            *game.level_generation.selection_at(slot) = picked;
            let (x, y) = match selected {
                Some((x, y)) => game.level_generation.to_relative_coord(&game.level, x, y),
                None => (-1, -1),
            };
            ffi::lua_settop(state, 0);
            ffi::lua_createtable(state, 0, 2);
            super::des::rooms_and_maps::set_int(state, c"x", i64::from(x));
            super::des::rooms_and_maps::set_int(state, c"y", i64::from(y));
        }
        1
    })
}

/// C: nhlsel.c:l_selection_iterate()
unsafe extern "C" fn selection_iterate(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            if !(ffi::lua_gettop(state) == 2 && ffi::lua_type(state, 2) == LUA_TFUNCTION) {
                return raise_error(state, "wrong parameters");
            }
            let slot = check(state, 1);
            let bounds = game(state).level_generation.selection_at(slot).bounds_of();
            let selection = game(state).level_generation.selection_at(slot).clone();
            for y in bounds.low_y..=bounds.high_y {
                for x in bounds.low_x.max(1)..=bounds.high_x {
                    if !selection.get(x, y) {
                        continue;
                    }
                    let relative = {
                        let game = game(state);
                        game.level_generation.to_relative_coord(&game.level, x, y)
                    };
                    ffi::lua_pushvalue(state, 2);
                    ffi::lua_pushinteger(state, i64::from(relative.0));
                    ffi::lua_pushinteger(state, i64::from(relative.1));
                    let status = super::protected_call(state, 2, 0);
                    if status != super::LUA_OK {
                        return ffi::lua_error(state);
                    }
                }
                const LUA_GCCOLLECT: c_int = 2;
                ffi::lua_gc(state, LUA_GCCOLLECT);
            }
        }
        0
    })
}

/// C: nhlsel.c:l_selection_gc()
unsafe extern "C" fn selection_gc(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let slot = check(state, 1);
            game(state).level_generation.lua_selection_slots[slot] = None;
        }
        0
    })
}

type F = unsafe extern "C" fn(*mut ffi::lua_State) -> c_int;

fn registrations(list: &[(&'static CStr, F)]) -> Vec<ffi::luaL_Reg> {
    let mut functions: Vec<ffi::luaL_Reg> = list
        .iter()
        .map(|(name, function)| ffi::luaL_Reg {
            name: name.as_ptr(),
            func: Some(*function),
        })
        .collect();
    functions.push(ffi::luaL_Reg {
        name: std::ptr::null(),
        func: None,
    });
    functions
}

/// C: nhlsel.c:l_selection_register()
pub(super) unsafe fn register(state: *mut ffi::lua_State, game: *mut super::GameCell) {
    let methods = registrations(&[
        (c"new", selection_new),
        (c"clone", selection_clone),
        (c"get", selection_get_point),
        (c"set", selection_set_point),
        (c"numpoints", selection_point_count),
        (c"negate", selection_negate),
        (c"percentage", selection_percentage),
        (c"rndcoord", selection_random_coord),
        (c"line", selection_line),
        (c"randline", selection_random_line),
        (c"rect", selection_rect),
        (c"fillrect", selection_fill_rect),
        (c"area", selection_fill_rect),
        (c"grow", selection_grow),
        (c"filter_mapchar", selection_filter_map_char),
        (c"match", selection_match),
        (c"floodfill", selection_flood),
        (c"circle", selection_circle),
        (c"ellipse", selection_ellipse),
        (c"gradient", selection_gradient),
        (c"iterate", selection_iterate),
        (c"bounds", selection_bounds),
        (c"room", selection_room),
        (c"describe_size", selection_size_description),
    ]);
    let meta = registrations(&[
        (c"__gc", selection_gc),
        (c"__unm", selection_negate),
        (c"__band", selection_and),
        (c"__bor", selection_or),
        (c"__bxor", selection_xor),
        (c"__bnot", selection_negate),
        (c"__add", selection_or),
        (c"__sub", selection_sub),
    ]);
    unsafe {
        ffi::lua_createtable(state, 0, methods.len() as c_int);
        ffi::lua_pushlightuserdata(state, game.cast());
        ffi::luaL_setfuncs(state, methods.as_ptr(), 1);
        ffi::luaL_newmetatable(state, SELECTION_META.as_ptr());
        ffi::lua_pushlightuserdata(state, game.cast());
        ffi::luaL_setfuncs(state, meta.as_ptr(), 1);
        ffi::lua_pushvalue(state, -2);
        ffi::lua_setfield(state, -2, c"__index".as_ptr());
        ffi::lua_createtable(state, 0, meta.len() as c_int);
        ffi::lua_pushlightuserdata(state, game.cast());
        ffi::luaL_setfuncs(state, meta.as_ptr(), 1);
        ffi::lua_setfield(state, -2, c"__metatable".as_ptr());
        ffi::lua_settop(state, -2);
        ffi::lua_setglobal(state, c"selection".as_ptr());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(selection: &Selection) -> Vec<(i16, i16)> {
        (0..COLNO as i16)
            .flat_map(|x| (0..ROWNO as i16).map(move |y| (x, y)))
            .filter(|&(x, y)| selection.get(x, y))
            .collect()
    }

    fn bounds(selection: &mut Selection) -> (i16, i16, i16, i16) {
        let rect = selection.bounds_of();
        (rect.low_x, rect.low_y, rect.high_x, rect.high_y)
    }

    fn with(points: &[(i16, i16)]) -> Selection {
        let mut selection = Selection::default();
        for &(x, y) in points {
            selection.set(x, y, true);
        }
        selection
    }

    /// C's selection_new(), selection_setpoint() and selection_getbounds()
    /// in selvar.c: an empty selection is bounded by the whole map; setting
    /// points grows the bounds, and points off the map are not set.
    #[test]
    fn set_points_grow_the_bounds() {
        let mut selection = Selection::default();
        assert_eq!(bounds(&mut selection), (0, 0, 79, 20));
        selection.set(3, 4, true);
        selection.set(10, 2, true);
        selection.set(-1, 0, true);
        selection.set(80, 0, true);
        selection.set(0, 21, true);
        assert_eq!(bounds(&mut selection), (3, 2, 10, 4));
        assert_eq!(points(&selection), [(3, 4), (10, 2)]);
        assert!(!selection.get(80, 0) && !selection.get(-1, 0));
    }

    /// C's selection_setpoint() and selection_recalc_bounds() in selvar.c:
    /// clearing a point marks the bounds dirty; a point set while they are
    /// does not grow them, and they are found again from the points.
    #[test]
    fn cleared_points_make_the_bounds_be_found_again() {
        let mut selection = with(&[(3, 4), (10, 2)]);
        selection.set(10, 2, false);
        assert_eq!(bounds(&mut selection), (3, 4, 3, 4));
        selection.set(5, 5, true);
        selection.set(5, 5, false);
        selection.set(30, 10, true);
        assert_eq!(bounds(&mut selection), (3, 4, 30, 10));
        selection.set(3, 4, false);
        selection.set(30, 10, false);
        assert_eq!(bounds(&mut selection), (0, 0, 79, 20));
    }

    /// C's selection_clear() in selvar.c: every point set or none.
    #[test]
    fn a_selection_is_cleared_to_all_or_nothing() {
        let mut selection = with(&[(3, 4)]);
        selection.clear(true);
        assert_eq!(points(&selection).len(), 80 * 21);
        assert_eq!(bounds(&mut selection), (0, 0, 79, 20));
        selection.clear(false);
        assert!(points(&selection).is_empty());
        assert_eq!(bounds(&mut selection), (0, 0, 79, 20));
    }

    /// C's selection_do_line() in selvar.c: Bresenham's line, stepping along
    /// the longer axis.
    #[test]
    fn lines_step_along_the_longer_axis() {
        for ((x1, y1, x2, y2), expected) in [
            ((4, 4, 4, 4), vec![(4, 4)]),
            ((1, 1, 5, 3), vec![(1, 1), (2, 2), (3, 2), (4, 3), (5, 3)]),
            ((3, 5, 2, 1), vec![(2, 1), (2, 2), (2, 3), (3, 4), (3, 5)]),
            ((0, 0, 3, 3), vec![(0, 0), (1, 1), (2, 2), (3, 3)]),
            ((7, 2, 4, 2), vec![(4, 2), (5, 2), (6, 2), (7, 2)]),
        ] {
            let mut selection = Selection::default();
            selection.do_line(x1, y1, x2, y2);
            assert_eq!(points(&selection), expected, "({x1},{y1})-({x2},{y2})");
        }
    }

    /// C's selection_do_ellipse() in selvar.c, McIlroy's algorithm; the
    /// outline when C's last parameter is 1, which the port calls not
    /// filled.
    #[test]
    fn ellipses_are_outlined() {
        let mut selection = Selection::default();
        selection.do_ellipse(5, 5, 1, 1, false);
        assert_eq!(points(&selection), [(4, 5), (5, 4), (5, 6), (6, 5)]);
        let mut selection = Selection::default();
        selection.do_ellipse(10, 5, 2, 1, false);
        assert_eq!(
            points(&selection),
            [
                (8, 5),
                (9, 4),
                (9, 6),
                (10, 4),
                (10, 6),
                (11, 4),
                (11, 6),
                (12, 5)
            ]
        );
    }

    /// C's selection_do_ellipse() in selvar.c, filled: whole rows.
    #[test]
    fn filled_ellipses_have_their_middle() {
        let mut selection = Selection::default();
        selection.do_ellipse(5, 5, 1, 1, true);
        assert_eq!(points(&selection), [(4, 5), (5, 4), (5, 5), (5, 6), (6, 5)]);
    }

    /// C's selection_do_grow() in selvar.c: each point spreads in the
    /// directions given (W_NORTH 1, W_SOUTH 2, W_EAST 4, W_WEST 8), and
    /// diagonally between two given directions next to each other.
    #[test]
    fn selections_grow_in_the_directions_given() {
        for (direction, added) in [
            (1, vec![(10, 9)]),
            (4, vec![(11, 10)]),
            (8 | 1, vec![(9, 9), (9, 10), (10, 9)]),
            (1 | 2, vec![(10, 9), (10, 11)]),
        ] {
            let mut selection = with(&[(10, 10)]);
            selection.do_grow(direction);
            let mut expected = added;
            expected.push((10, 10));
            expected.sort_unstable();
            assert_eq!(points(&selection), expected, "{direction}");
        }
        let mut selection = with(&[(10, 10)]);
        selection.do_grow(15);
        let square: Vec<_> = (9..=11)
            .flat_map(|x| (9..=11).map(move |y| (x, y)))
            .collect();
        assert_eq!(points(&selection), square);
    }

    /// C's selection_size_description() and selection_is_irregular() in
    /// selvar.c: a gap inside the bounds makes it irregular, but only one
    /// at a location isok() accepts, which column 0 is not.
    #[test]
    fn sizes_are_described_by_shape() {
        let square: Vec<_> = (5..=7).flat_map(|x| (5..=7).map(move |y| (x, y))).collect();
        let wide: Vec<_> = (5..=8).flat_map(|x| (2..=3).map(move |y| (x, y))).collect();
        for (set, text) in [
            (square, "square 3 by 3"),
            (wide, "rectangular 4 by 2"),
            (vec![(4, 4)], "square 1 by 1"),
            (vec![(4, 4), (6, 4)], "irregularly shaped 3 by 1"),
            (vec![(0, 3), (0, 5)], "rectangular 1 by 3"),
            (vec![], "irregularly shaped 80 by 21"),
        ] {
            assert_eq!(with(&set).size_description(), text, "{set:?}");
        }
        let mut all = Selection::default();
        all.clear(true);
        assert_eq!(all.size_description(), "rectangular 80 by 21");
    }

    /// C's selection_not() in selvar.c: every point flips.
    #[test]
    fn a_selection_is_inverted() {
        let mut selection = Selection::default();
        selection.clear(true);
        selection.set(3, 4, false);
        selection.not();
        assert_eq!(points(&selection), [(3, 4)]);
        assert_eq!(bounds(&mut selection), (3, 4, 3, 4));
    }
}

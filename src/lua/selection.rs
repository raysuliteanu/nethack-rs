//! The selection operations used by ordinary themed rooms.

use std::ffi::{CStr, c_int};

use super::ffi;
use super::{LUA_TFUNCTION, LUA_UPVALUE_1, nhl_error};
use crate::game::Game;
use crate::level::{COLNO, ROWNO};
use crate::roomgen::Rect;

const SELECTION_META: &CStr = c"selection";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Selection {
    map: Vec<bool>,
}

impl Default for Selection {
    /// C: selvar.c:selection_new()
    fn default() -> Self {
        Self {
            map: vec![false; COLNO * ROWNO],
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
        if 0 <= x && x < COLNO as i16 && 0 <= y && y < ROWNO as i16 {
            self.map[x as usize + y as usize * COLNO] = value;
        }
    }

    /// Sets or clears every point.
    /// C: selvar.c:selection_clear()
    pub(super) fn clear(&mut self, value: bool) {
        self.map.fill(value);
    }

    /// The bounds of the set points, or the whole map when none is set.
    /// C: selvar.c:selection_getbounds()
    pub(crate) fn getbounds(&self) -> Rect {
        self.bounds().unwrap_or(Rect {
            lx: 0,
            ly: 0,
            hx: COLNO as i16 - 1,
            hy: ROWNO as i16 - 1,
        })
    }

    /// The points C `selection_iterate()` visits, in its order.
    /// C: selvar.c:selection_iterate()
    pub(super) fn iterate(&self) -> Vec<(i16, i16)> {
        let rect = self.getbounds();
        let mut points = Vec::new();
        for x in rect.lx..=rect.hx {
            for y in rect.ly..=rect.hy {
                if crate::teleport::isok(x, y) && self.get(x, y) {
                    points.push((x, y));
                }
            }
        }
        points
    }

    pub(super) fn bounds(&self) -> Option<Rect> {
        let mut points = self.map.iter().enumerate().filter_map(|(index, &set)| {
            set.then_some(((index % COLNO) as i16, (index / COLNO) as i16))
        });
        let (x, y) = points.next()?;
        let mut bounds = Rect {
            lx: x,
            ly: y,
            hx: x,
            hy: y,
        };
        for (x, y) in points {
            bounds.lx = bounds.lx.min(x);
            bounds.ly = bounds.ly.min(y);
            bounds.hx = bounds.hx.max(x);
            bounds.hy = bounds.hy.max(y);
        }
        Some(bounds)
    }
}

#[repr(C)]
struct LuaSelection {
    slot: usize,
}

unsafe fn game<'a>(state: *mut ffi::lua_State) -> &'a mut Game {
    unsafe { &mut *ffi::lua_touserdata(state, LUA_UPVALUE_1).cast::<Game>() }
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
    let slot = match game.lua_selection_slots.iter().position(Option::is_none) {
        Some(slot) => {
            game.lua_selection_slots[slot] = Some(selection);
            slot
        }
        None => {
            game.lua_selection_slots.push(Some(selection));
            game.lua_selection_slots.len() - 1
        }
    };
    unsafe {
        ffi::lua_newuserdatauv(state, size_of::<LuaSelection>(), 0)
            .cast::<LuaSelection>()
            .write(LuaSelection { slot });
        ffi::luaL_setmetatable(state, SELECTION_META.as_ptr());
    }
}

/// C: nhlsel.c:l_selection_room()
/// C: selvar.c:selection_from_mkroom()
unsafe extern "C" fn selection_room(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        let argc = ffi::lua_gettop(state);
        let game = game(state);
        let mut croom = None;
        if argc == 1 {
            let i = ffi::luaL_checkinteger(state, -1);
            if (0..game.level.rooms.len() as i64).contains(&i) {
                croom = Some(crate::level::RoomRef::Room(i as usize));
            }
        }
        let croom = croom.or(game.current_room);
        let mut selection = Selection::default();
        if let Some(room_index) = croom {
            let room = game.level.room(room_index);
            let room_no = game.level.room_no(room_index);
            for y in room.ly..=room.hy {
                for x in room.lx..=room.hx {
                    let cell = game
                        .level
                        .cell(crate::level::Coord { x, y })
                        .expect("room cell");
                    if crate::teleport::isok(x, y) && !cell.edge && cell.room_no == room_no {
                        selection.set(x, y, true);
                    }
                }
            }
        }
        push(state, game, selection);
    }
    1
}

/// C: nhlsel.c:l_selection_filter_percent()
/// C: selvar.c:selection_filter_percent()
unsafe extern "C" fn selection_percentage(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        let slot = check(state, 1);
        let percent = ffi::luaL_checkinteger(state, 2) as i32;
        let game = game(state);
        let source = game.lua_selection_slots[slot]
            .as_ref()
            .expect("live selection")
            .clone();
        let mut result = Selection::default();
        if let Some(bounds) = source.bounds() {
            for x in bounds.lx..=bounds.hx {
                for y in bounds.ly..=bounds.hy {
                    if source.get(x, y) && game.rng.rn2(100) < percent {
                        result.set(x, y, true);
                    }
                }
            }
        }
        push(state, game, result);
    }
    1
}

/// C: nhlsel.c:l_selection_filter_mapchar()
/// C: selvar.c:selection_filter_mapchar()
unsafe extern "C" fn selection_filter_mapchar(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        let slot = check(state, 1);
        let mapchr = CStr::from_ptr(ffi::luaL_checklstring(state, 2, std::ptr::null_mut()));
        let typ = super::des::check_mapchr(mapchr.to_str().ok());
        let lit = if ffi::lua_type(state, 3) <= 0 {
            -2
        } else {
            ffi::luaL_checkinteger(state, 3) as i32
        };
        if typ == super::des::INVALID_TYPE {
            return nhl_error(state, "Erroneous map char");
        }
        let game = game(state);
        let source = game.lua_selection_slots[slot]
            .as_ref()
            .expect("live selection")
            .clone();
        let mut result = Selection::default();
        if let Some(bounds) = source.bounds() {
            for x in bounds.lx..=bounds.hx {
                for y in bounds.ly..=bounds.hy {
                    let cell = *game
                        .level
                        .cell(crate::level::Coord { x, y })
                        .expect("map cell");
                    if !source.get(x, y) || !super::des::match_maptyps(typ, cell.terrain) {
                        continue;
                    }
                    match lit {
                        -1 => result.set(x, y, game.rng.rn2(2) != 0),
                        0 | 1 => {
                            if cell.lit == (lit != 0) {
                                result.set(x, y, true);
                            }
                        }
                        _ => result.set(x, y, true),
                    }
                }
            }
        }
        push(state, game, result);
    }
    1
}

/// A copy of the selection with every point flipped, or with no argument
/// every point set.
/// C: nhlsel.c:l_selection_not()
/// C: selvar.c:selection_not()
unsafe extern "C" fn selection_negate(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        let argc = ffi::lua_gettop(state);
        let game = game(state);
        let mut result = Selection::default();
        if argc == 0 {
            result.clear(true);
        } else {
            let slot = check(state, 1);
            let source = game.lua_selection_slots[slot]
                .as_ref()
                .expect("live selection");
            for (set, &old) in result.map.iter_mut().zip(&source.map) {
                *set = !old;
            }
        }
        push(state, game, result);
    }
    1
}

/// A copy of the selection grown by one square in the given directions.
/// C: nhlsel.c:l_selection_grow()
/// C: selvar.c:selection_do_grow()
unsafe extern "C" fn selection_grow(state: *mut ffi::lua_State) -> c_int {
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
        let mut dir = GROWDIRS2I
            [ffi::luaL_checkoption(state, 2, c"all".as_ptr(), GROWDIRS.as_ptr()) as usize];
        let game = game(state);
        let mut ov = game.lua_selection_slots[slot]
            .as_ref()
            .expect("live selection")
            .clone();
        if dir == W_RANDOM {
            // C: sp_lev.c:random_wdir()
            dir = [W_NORTH, W_SOUTH, W_EAST, W_WEST][game.rng.rn2(4) as usize];
        }
        let mut tmp = Selection::default();
        let rect = ov.getbounds();
        let has = |dirs: i32| dir & dirs == dirs;
        for x in (rect.lx - 1).max(0)..=(rect.hx + 1).min(COLNO as i16 - 1) {
            for y in (rect.ly - 1).max(0)..=(rect.hy + 1).min(ROWNO as i16 - 1) {
                // Diagonals grow only when both neighbouring directions do.
                if (has(W_WEST) && ov.get(x + 1, y))
                    || (has(W_WEST | W_NORTH) && ov.get(x + 1, y + 1))
                    || (has(W_NORTH) && ov.get(x, y + 1))
                    || (has(W_NORTH | W_EAST) && ov.get(x - 1, y + 1))
                    || (has(W_EAST) && ov.get(x - 1, y))
                    || (has(W_EAST | W_SOUTH) && ov.get(x - 1, y - 1))
                    || (has(W_SOUTH) && ov.get(x, y - 1))
                    || (has(W_SOUTH | W_WEST) && ov.get(x + 1, y - 1))
                {
                    tmp.set(x, y, true);
                }
            }
        }
        for (set, &grown) in ov.map.iter_mut().zip(&tmp.map) {
            *set |= grown;
        }
        push(state, game, ov);
    }
    1
}

/// C: nhlsel.c:l_selection_numpoints()
unsafe extern "C" fn selection_numpoints(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        let slot = check(state, 1);
        let selection = game(state).lua_selection_slots[slot]
            .as_ref()
            .expect("live selection");
        let count = selection.map.iter().filter(|&&set| set).count();
        ffi::lua_settop(state, 0);
        ffi::lua_pushinteger(state, count as i64);
    }
    1
}

/// C: nhlsel.c:l_selection_rndcoord()
/// C: selvar.c:selection_rndcoord()
unsafe extern "C" fn selection_rndcoord(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        let slot = check(state, 1);
        let remove = ffi::lua_gettop(state) >= 2 && ffi::luaL_checkinteger(state, 2) != 0;
        let game = game(state);
        let bounds = game.lua_selection_slots[slot]
            .as_ref()
            .expect("live selection")
            .bounds();
        let mut selected = None;
        if let Some(bounds) = bounds {
            let mut count = 0;
            for x in bounds.lx..=bounds.hx {
                for y in bounds.ly..=bounds.hy {
                    count += i32::from(
                        game.lua_selection_slots[slot]
                            .as_ref()
                            .expect("live selection")
                            .get(x, y),
                    );
                }
            }
            if count != 0 {
                let mut choice = game.rng.rn2(count);
                'outer: for x in bounds.lx..=bounds.hx {
                    for y in bounds.ly..=bounds.hy {
                        if game.lua_selection_slots[slot]
                            .as_ref()
                            .expect("live selection")
                            .get(x, y)
                        {
                            if choice == 0 {
                                selected = Some((x, y));
                                break 'outer;
                            }
                            choice -= 1;
                        }
                    }
                }
            }
        }
        if let Some((x, y)) = selected
            && remove
        {
            game.lua_selection_slots[slot]
                .as_mut()
                .expect("live selection")
                .set(x, y, false);
        }
        let (x, y) = if let Some((x, y)) = selected {
            if let Some(room) = game.current_room {
                let room = game.level.room(room);
                (x - room.lx, y - room.ly)
            } else {
                (x - game.xstart, y - game.ystart)
            }
        } else {
            (-1, -1)
        };
        ffi::lua_createtable(state, 0, 2);
        super::des::set_int(state, c"x", i64::from(x));
        super::des::set_int(state, c"y", i64::from(y));
    }
    1
}

/// C: nhlsel.c:l_selection_iterate()
unsafe extern "C" fn selection_iterate(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        if ffi::lua_type(state, 2) != LUA_TFUNCTION {
            return nhl_error(state, "wrong parameters");
        }
        let slot = check(state, 1);
        let selection = game(state).lua_selection_slots[slot]
            .as_ref()
            .expect("live selection")
            .clone();
        if let Some(bounds) = selection.bounds() {
            for y in bounds.ly..=bounds.hy {
                for x in bounds.lx.max(1)..=bounds.hx {
                    if !selection.get(x, y) {
                        continue;
                    }
                    let game = game(state);
                    let relative = if let Some(room) = game.current_room {
                        let room = game.level.room(room);
                        (x - room.lx, y - room.ly)
                    } else {
                        (x - game.xstart, y - game.ystart)
                    };
                    ffi::lua_pushvalue(state, 2);
                    ffi::lua_pushinteger(state, i64::from(relative.0));
                    ffi::lua_pushinteger(state, i64::from(relative.1));
                    let status = ffi::lua_pcallk(state, 2, 0, 0, 0, None);
                    if status != super::LUA_OK {
                        return ffi::lua_error(state);
                    }
                }
                const LUA_GCCOLLECT: c_int = 2;
                ffi::lua_gc(state, LUA_GCCOLLECT);
            }
        }
    }
    0
}

unsafe extern "C" fn selection_gc(state: *mut ffi::lua_State) -> c_int {
    unsafe {
        let slot = check(state, 1);
        game(state).lua_selection_slots[slot] = None;
    }
    0
}

/// C: nhlsel.c:l_selection_register()
pub(super) unsafe fn register(state: *mut ffi::lua_State, game: *mut Game) {
    type F = unsafe extern "C" fn(*mut ffi::lua_State) -> c_int;
    let methods: [(&CStr, F); 8] = [
        (c"room", selection_room),
        (c"negate", selection_negate),
        (c"grow", selection_grow),
        (c"numpoints", selection_numpoints),
        (c"percentage", selection_percentage),
        (c"filter_mapchar", selection_filter_mapchar),
        (c"rndcoord", selection_rndcoord),
        (c"iterate", selection_iterate),
    ];
    let mut regs: Vec<ffi::luaL_Reg> = methods
        .iter()
        .map(|(name, function)| ffi::luaL_Reg {
            name: name.as_ptr(),
            func: Some(*function),
        })
        .collect();
    regs.push(ffi::luaL_Reg {
        name: std::ptr::null(),
        func: None,
    });
    let gc = [
        ffi::luaL_Reg {
            name: c"__gc".as_ptr(),
            func: Some(selection_gc),
        },
        ffi::luaL_Reg {
            name: std::ptr::null(),
            func: None,
        },
    ];
    unsafe {
        ffi::lua_createtable(state, 0, methods.len() as c_int);
        ffi::lua_pushlightuserdata(state, game.cast());
        ffi::luaL_setfuncs(state, regs.as_ptr(), 1);
        ffi::luaL_newmetatable(state, SELECTION_META.as_ptr());
        ffi::lua_pushlightuserdata(state, game.cast());
        ffi::luaL_setfuncs(state, gc.as_ptr(), 1);
        ffi::lua_pushvalue(state, -2);
        ffi::lua_setfield(state, -2, c"__index".as_ptr());
        ffi::lua_createtable(state, 0, 1);
        ffi::lua_pushlightuserdata(state, game.cast());
        ffi::luaL_setfuncs(state, gc.as_ptr(), 1);
        ffi::lua_setfield(state, -2, c"__metatable".as_ptr());
        ffi::lua_settop(state, -2);
        ffi::lua_setglobal(state, c"selection".as_ptr());
    }
}

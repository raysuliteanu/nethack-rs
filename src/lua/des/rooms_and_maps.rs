// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from sp_lev.c and nhlua.c. The Git history
// records each change and its date.
//
// Copyright (c) 1989 by Jean-Christophe Collet
// Copyright (c) 2018 by Pasi Kallinen
// NetHack may be freely redistributed.  See license for details.

//! Rooms, map fragments and regions: `des.room()`, `des.map()`,
//! `des.replace_terrain()` and `des.region()`.
//! C: sp_lev.c
//! C: nhlua.c

use super::{
    ANY_LOC, W_ANY, game, get_location, optional_table_string, table_boolean,
    table_coords_or_region, table_int, table_map_char, table_map_char_or, table_option,
    table_position, table_region,
};
use crate::dungeon::level::{COLNO, Level, ROWNO, RoomKind, Terrain};
use crate::end_of_game::game_panic;
use crate::game::Game;
use crate::level_generation::rooms::RoomSpec;
use crate::lua::LUA_TFUNCTION;
use crate::lua::ffi;
use crate::lua::{LUA_TSTRING, LUA_TTABLE, raise_error};
use std::ffi::{CStr, c_int};

/// C: sp_lev.c:get_table_roomtype_opt()
unsafe fn table_room_type_or(
    state: *mut ffi::lua_State,
    name: &CStr,
    default: RoomKind,
) -> RoomKind {
    unsafe {
        match optional_table_string(state, name) {
            // C reports an unknown type with impossible() and keeps the
            // default.
            Some(name) if !name.is_empty() => RoomKind::from_name(&name).unwrap_or(default),
            _ => default,
        }
    }
}

pub(in crate::lua) unsafe fn set_int(state: *mut ffi::lua_State, name: &CStr, value: i64) {
    unsafe {
        ffi::lua_pushstring(state, name.as_ptr());
        ffi::lua_pushinteger(state, value);
        ffi::lua_rawset(state, -3);
    }
}

unsafe fn set_bool(state: *mut ffi::lua_State, name: &CStr, value: bool) {
    unsafe {
        ffi::lua_pushstring(state, name.as_ptr());
        ffi::lua_pushboolean(state, value.into());
        ffi::lua_rawset(state, -3);
    }
}

unsafe fn set_string(state: *mut ffi::lua_State, name: &CStr, value: &CStr) {
    unsafe {
        ffi::lua_pushstring(state, name.as_ptr());
        ffi::lua_pushstring(state, value.as_ptr());
        ffi::lua_rawset(state, -3);
    }
}

/// C: sp_lev.c:l_push_mkroom_table()
unsafe fn push_room_table(
    state: *mut ffi::lua_State,
    game: &Game,
    reference: crate::dungeon::level::RoomHandle,
) {
    let room = game.level.room(reference);
    unsafe {
        ffi::lua_createtable(state, 0, 7);
        set_int(state, c"width", i64::from(1 + room.high_x - room.low_x));
        set_int(state, c"height", i64::from(1 + room.high_y - room.low_y));
        ffi::lua_pushstring(state, c"region".as_ptr());
        ffi::lua_createtable(state, 0, 4);
        set_int(state, c"x1", i64::from(room.low_x));
        set_int(state, c"y1", i64::from(room.low_y));
        set_int(state, c"x2", i64::from(room.high_x));
        set_int(state, c"y2", i64::from(room.high_y));
        ffi::lua_rawset(state, -3);
        set_bool(state, c"lit", room.lit);
        set_bool(state, c"irregular", room.irregular);
        set_bool(state, c"needjoining", room.needs_joining);
        set_string(state, c"type", room.kind.name());
    }
}

/// C: sp_lev.c:l_push_wid_hei_table()
unsafe fn push_size_table(state: *mut ffi::lua_State, width: i16, height: i16) {
    unsafe {
        ffi::lua_createtable(state, 0, 2);
        set_int(state, c"width", i64::from(width));
        set_int(state, c"height", i64::from(height));
    }
}

/// Calls the room contents function on top of the Lua stack.
/// C: sp_lev.c:l_push_mkroom_table()
/// C: sp_lev.c:spo_endroom()
/// C: sp_lev.c:update_croom()
unsafe fn call_room_contents(
    state: *mut ffi::lua_State,
    reference: crate::dungeon::level::RoomHandle,
) -> c_int {
    unsafe {
        let game = game(state);
        let previous_room = game.level_generation.current_room.replace(reference);
        push_room_table(state, game, reference);
        let status = crate::lua::protected_call(state, 1, 0);
        self::game(state).level_generation.current_room = previous_room;
        if status != crate::lua::LUA_OK {
            return ffi::lua_error(state);
        }
    }
    0
}

/// Creates one top-level room and invokes its contents callback.
/// C: sp_lev.c:lspo_room()
pub(super) unsafe extern "C" fn des_room(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        unsafe {
            let game = game(state);
            if game.level_generation.making_themed_rooms && game.level_generation.themed_room_failed
            {
                return 0;
            }

            const XALIGN: [*const std::ffi::c_char; 8] = [
                c"left".as_ptr(),
                c"half-left".as_ptr(),
                c"center".as_ptr(),
                c"half-right".as_ptr(),
                c"right".as_ptr(),
                c"none".as_ptr(),
                c"random".as_ptr(),
                std::ptr::null(),
            ];
            const XALIGN_VALUE: [i16; 7] = [1, 2, 3, 4, 5, -1, -1];
            const YALIGN: [*const std::ffi::c_char; 6] = [
                c"top".as_ptr(),
                c"center".as_ptr(),
                c"bottom".as_ptr(),
                c"none".as_ptr(),
                c"random".as_ptr(),
                std::ptr::null(),
            ];
            const YALIGN_VALUE: [i16; 5] = [1, 3, 5, -1, -1];
            check_param_table(state);
            let (x, y) = table_position(state);
            if (x == -1 || y == -1) && x != y {
                return raise_error(state, "Room must have both x and y");
            }
            let w = table_int(state, c"w", -1);
            let h = table_int(state, c"h", -1);
            if (w == -1 || h == -1) && w != h {
                return raise_error(state, "Room must have both w and h");
            }
            let horizontal_alignment =
                XALIGN_VALUE[table_option(state, c"xalign", c"random", &XALIGN) as usize];
            let vertical_alignment =
                YALIGN_VALUE[table_option(state, c"yalign", c"random", &YALIGN) as usize];
            let kind = table_room_type_or(state, c"type", RoomKind::Ordinary);
            if kind == RoomKind::Vault {
                return raise_error(state, "des.room vaults are not ported yet");
            }
            let spec = RoomSpec {
                x,
                y,
                width: w,
                height: h,
                x_align: horizontal_alignment,
                y_align: vertical_alignment,
                kind,
                chance: table_int(state, c"chance", 100),
                lit: table_int(state, c"lit", -1),
                fill: table_int(
                    state,
                    c"filled",
                    if game.level_generation.making_themed_rooms {
                        0
                    } else {
                        1
                    },
                ) as i8,
                joined: table_boolean(state, c"joined", true),
            };
            let depth = game.topology.depth(game.hero.level);
            let created = game
                .level
                .build_room_in(
                    &mut game.rng,
                    spec,
                    depth,
                    game.level_generation.making_themed_rooms,
                    game.level_generation.current_room,
                )
                .expect("create_room() clips each room to the map before it touches cells");
            let Some(room_index) = created else {
                if game.level_generation.making_themed_rooms {
                    game.level_generation.themed_room_failed = true;
                }
                return 0;
            };

            ffi::lua_getfield(state, 1, c"contents".as_ptr());
            if ffi::lua_type(state, -1) == LUA_TFUNCTION {
                let result = call_room_contents(state, room_index);
                if result != 0 {
                    return result;
                }
            } else {
                ffi::lua_settop(state, -2);
            }
            self::game(state).level.add_doors_to_room(room_index);
        }
        0
    })
}

/// Map characters that are not a location type.
/// C: MAX_TYPE, MATCH_WALL, INVALID_TYPE
const MAX_TYPE: i8 = 37;
const MATCH_WALL: i8 = 38;
pub(in crate::lua) const INVALID_TYPE: i8 = 127;
/// C: MAP_Y_LIM
const MAP_Y_LIM: i16 = 21;
/// C: SPLEV_LEFT, SPLEV_RIGHT, TOP, BOTTOM
const SPLEV_LEFT: i16 = 1;
const SPLEV_H_LEFT: i16 = 2;
const SPLEV_CENTER: i16 = 3;
const SPLEV_H_RIGHT: i16 = 4;
const SPLEV_RIGHT: i16 = 5;
const TOP: i16 = 1;
const BOTTOM: i16 = 5;

/// C macro: sp_lev.c:TYP_CANNOT_MATCH()
fn terrain_cannot_match(terrain: i8) -> bool {
    terrain == MAX_TYPE || terrain == INVALID_TYPE
}

/// The location type a map character stands for.
/// C: nhlua.c:splev_chr2typ()
fn map_char_terrain(ch: u8) -> i8 {
    let terrain = match ch {
        b' ' => Terrain::Stone,
        b'#' => Terrain::Corridor,
        b'.' => Terrain::Room,
        b'-' => Terrain::HorizontalWall,
        b'|' => Terrain::VerticalWall,
        b'+' => Terrain::Door,
        b'A' => Terrain::Air,
        b'C' => Terrain::Cloud,
        b'S' => Terrain::SecretDoor,
        b'H' => Terrain::SecretCorridor,
        b'{' => Terrain::Fountain,
        b'\\' => Terrain::Throne,
        b'K' => Terrain::Sink,
        b'}' => Terrain::Moat,
        b'P' => Terrain::Pool,
        b'L' => Terrain::LavaPool,
        b'Z' => Terrain::LavaWall,
        b'I' => Terrain::Ice,
        b'W' => Terrain::Water,
        b'T' => Terrain::Tree,
        b'F' => Terrain::IronBars,
        b'B' => Terrain::CrossWall,
        b'x' => return MAX_TYPE,
        b'w' => return MATCH_WALL,
        _ => return INVALID_TYPE,
    };
    terrain as i8
}

/// C: nhlua.c:check_mapchr()
pub(in crate::lua) fn check_map_char(s: Option<&str>) -> i8 {
    match s.map(str::as_bytes) {
        Some([ch]) => map_char_terrain(*ch),
        _ => INVALID_TYPE,
    }
}

/// A map from a level script.
/// C: struct mapfragment
pub(in crate::lua) struct MapFragment {
    data: Vec<u8>,
    /// C: wid
    width: i16,
    /// C: hei
    height: i16,
}

impl MapFragment {
    /// C: sp_lev.c:mapfrag_fromstr()
    pub(in crate::lua) fn from_str(text: &[u8]) -> Option<Self> {
        let data = nethack_data::support::util::strip_digits(text);
        let map_width = nethack_data::support::util::longest_line_length(&data) as i16;
        let mut map_height = 0;
        let mut rest: &[u8] = &data;
        while !rest.is_empty() {
            if map_height > MAP_Y_LIM {
                return None;
            }
            rest = match rest.iter().position(|&b| b == b'\n') {
                Some(newline) => &rest[newline + 1..],
                None => &[],
            };
            map_height += 1;
        }
        Some(Self {
            data,
            width: map_width,
            height: map_height,
        })
    }

    /// What is wrong with the fragment for matching, if anything.
    /// C: sp_lev.c:mapfrag_error()
    /// C: sp_lev.c:mapfrag_canmatch()
    pub(in crate::lua) fn error(&self) -> Option<&'static str> {
        if self.width % 2 == 0 || self.height % 2 == 0 {
            Some("mapfragment needs to have odd height and width")
        } else if terrain_cannot_match(self.get(self.width / 2, self.height / 2)) {
            Some("mapfragment center must be valid terrain")
        } else {
            None
        }
    }

    /// Like C, assumes every line is `width` long; past the end of the data
    /// it reads C's string terminator.
    /// C: sp_lev.c:mapfrag_get()
    fn get(&self, x: i16, y: i16) -> i8 {
        if y < 0 || x < 0 || y > self.height - 1 || x > self.width - 1 {
            game_panic(format_args!(
                "outside mapfrag ({},{}), wanted ({x},{y})",
                self.width, self.height
            ));
        }
        let index = (y * (self.width + 1) + x) as usize;
        map_char_terrain(self.data.get(index).copied().unwrap_or(0))
    }
}

/// Places a map, retrying a themed room's position until it overwrites
/// nothing, loads its terrain and runs its contents callback. Returns the
/// selection of the locations it set.
///
/// C: sp_lev.c:lspo_map()
pub(super) unsafe extern "C" fn des_map(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        const LEFT_OR_RIGHT: [*const std::ffi::c_char; 7] = [
            c"left".as_ptr(),
            c"half-left".as_ptr(),
            c"center".as_ptr(),
            c"half-right".as_ptr(),
            c"right".as_ptr(),
            c"none".as_ptr(),
            std::ptr::null(),
        ];
        const L_OR_R2I: [i16; 7] = [
            SPLEV_LEFT,
            SPLEV_H_LEFT,
            SPLEV_CENTER,
            SPLEV_H_RIGHT,
            SPLEV_RIGHT,
            -1,
            -1,
        ];
        const TOP_OR_BOT: [*const std::ffi::c_char; 5] = [
            c"top".as_ptr(),
            c"center".as_ptr(),
            c"bottom".as_ptr(),
            c"none".as_ptr(),
            std::ptr::null(),
        ];
        const T_OR_B2I: [i16; 5] = [TOP, SPLEV_CENTER, BOTTOM, -1, -1];
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            if game(state).level_generation.making_themed_rooms
                && game(state).level_generation.themed_room_failed
            {
                return 0;
            }
            let (left_right, top_bottom, mut x, mut y, text, lit, has_contents);
            if argument_count == 1 && ffi::lua_type(state, 1) == LUA_TSTRING {
                left_right = SPLEV_CENTER;
                top_bottom = SPLEV_CENTER;
                (x, y) = (-1, -1);
                text = CStr::from_ptr(ffi::luaL_checklstring(state, 1, std::ptr::null_mut()))
                    .to_bytes()
                    .to_vec();
                lit = false;
                has_contents = false;
            } else {
                check_param_table(state);
                left_right =
                    L_OR_R2I[table_option(state, c"halign", c"none", &LEFT_OR_RIGHT) as usize];
                top_bottom =
                    T_OR_B2I[table_option(state, c"valign", c"none", &TOP_OR_BOT) as usize];
                (x, y) = table_position(state);
                ffi::lua_getfield(state, -1, c"map".as_ptr());
                text = CStr::from_ptr(ffi::luaL_checklstring(state, -1, std::ptr::null_mut()))
                    .to_bytes()
                    .to_vec();
                ffi::lua_settop(state, -2);
                lit = table_boolean(state, c"lit", false);
                ffi::lua_getfield(state, 1, c"contents".as_ptr());
                has_contents = ffi::lua_type(state, -1) == LUA_TFUNCTION;
                if !has_contents {
                    ffi::lua_settop(state, -2);
                }
            }
            let Some(map_fragment) = MapFragment::from_str(&text) else {
                return raise_error(state, "Map data error");
            };

            let game = game(state);
            let mut chosen = crate::lua::selection::Selection::default();
            let (old_x, old_y) = (x, y);
            let mut tries = 0;
            'redo_maploc: loop {
                game.level_generation.map_width = map_fragment.width;
                game.level_generation.map_height = map_fragment.height;
                if left_right == -1 && top_bottom == -1 {
                    let Some(position) = place_map_at(game, &map_fragment, old_x, old_y, x, y)
                    else {
                        return raise_error(
                            state,
                            "Map requires either x,y or halign,valign params",
                        );
                    };
                    (x, y) = position;
                } else {
                    align_map(game, left_right, top_bottom);
                }

                if !fit_map_vertically(game) {
                    break 'redo_maploc;
                }
                if game.level_generation.map_width <= 1 && game.level_generation.map_height <= 1 {
                    game.level_generation.reset_map_origin_and_size();
                    break 'redo_maploc;
                }

                // Themed rooms should never overwrite anything.
                if game.level_generation.making_themed_rooms
                    && !themed_map_overwrites_nothing(game, &map_fragment)
                {
                    let retry = tries < 100 && (left_right == -1 || top_bottom == -1);
                    tries += 1;
                    if retry {
                        continue 'redo_maploc;
                    }
                    game.level_generation.themed_room_failed = true;
                    break 'redo_maploc;
                }

                load_map_terrain(game, &map_fragment, lit, &mut chosen);
                break;
            }

            if game.level_generation.making_themed_rooms && game.level_generation.themed_room_failed
            {
                // Trying to make a themed room moved xstart and ystart.
                game.level_generation.reset_map_origin_and_size();
            } else if has_contents {
                push_size_table(
                    state,
                    game.level_generation.map_width,
                    game.level_generation.map_height,
                );
                let status = crate::lua::protected_call(state, 1, 0);
                if status != crate::lua::LUA_OK {
                    return ffi::lua_error(state);
                }
                self::game(state)
                    .level_generation
                    .reset_map_origin_and_size();
            }
            crate::lua::selection::push(state, self::game(state), chosen);
        }
        1
    })
}

/// Places a map at (`x`, `y`) in the current room or on the level, at a
/// random spot for a themed room given none (`old_x` or `old_y` -1); `None`
/// if that is off the map. Returns the position used.
/// C: sp_lev.c:lspo_map()
fn place_map_at(
    game: &mut Game,
    map_fragment: &MapFragment,
    old_x: i16,
    old_y: i16,
    mut x: i16,
    mut y: i16,
) -> Option<(i16, i16)> {
    if game.level_generation.making_themed_rooms && (old_x == -1 || old_y == -1) {
        if old_x == -1 {
            x = if let Some(current_room) = game.level_generation.current_room {
                let room = game.level.room(current_room);
                let random_x = game.rng.range(
                    i32::from(room.high_x - room.low_x + 1),
                    i32::from(room.low_x),
                ) as i16;
                (random_x - map_fragment.width).max(1)
            } else {
                1 + game
                    .rng
                    .below(i32::from(COLNO as i16 - 1 - map_fragment.width))
                    as i16
            };
        }
        if old_y == -1 {
            y = if let Some(current_room) = game.level_generation.current_room {
                let room = game.level.room(current_room);
                let random_y = game.rng.range(
                    i32::from(room.high_y - room.low_y + 1),
                    i32::from(room.low_y),
                ) as i16;
                (random_y - map_fragment.height).max(1)
            } else {
                game.rng
                    .below(i32::from(ROWNO as i16 - map_fragment.height)) as i16
            };
        }
    }
    if !crate::dungeon::level::is_on_map(x, y) {
        return None;
    }
    if let Some(current_room) = game.level_generation.current_room {
        let room = game.level.room(current_room);
        game.level_generation.map_origin_x = x + room.low_x;
        game.level_generation.map_origin_y = y + room.low_y;
        game.level_generation.map_width = map_fragment.width.min(room.high_x - room.low_x);
        game.level_generation.map_height = map_fragment.height.min(room.high_y - room.low_y);
    } else {
        game.level_generation.map_width = map_fragment.width;
        game.level_generation.map_height = map_fragment.height;
        game.level_generation.map_origin_x = x;
        game.level_generation.map_origin_y = y;
    }
    Some((x, y))
}

/// Places a map by `left_right` and `top_bottom` alignment, at odd
/// coordinates.
/// C: sp_lev.c:lspo_map()
fn align_map(game: &mut Game, left_right: i16, top_bottom: i16) {
    // Place the map at halign, valign.
    let (max_x, max_y) = (
        game.level_generation.maze_max_x,
        game.level_generation.maze_max_y,
    );
    match left_right {
        SPLEV_LEFT => {
            let init_present = game
                .level_generation
                .level_script
                .as_ref()
                .is_some_and(|c| c.init_present);
            game.level_generation.map_origin_x = if init_present { 1 } else { 3 };
        }
        SPLEV_H_LEFT => {
            game.level_generation.map_origin_x =
                2 + (max_x - 2 - game.level_generation.map_width) / 4
        }
        SPLEV_CENTER => {
            game.level_generation.map_origin_x =
                2 + (max_x - 2 - game.level_generation.map_width) / 2
        }
        SPLEV_H_RIGHT => {
            game.level_generation.map_origin_x =
                2 + (max_x - 2 - game.level_generation.map_width) * 3 / 4
        }
        SPLEV_RIGHT => {
            game.level_generation.map_origin_x = max_x - game.level_generation.map_width - 1
        }
        _ => {}
    }
    match top_bottom {
        TOP => game.level_generation.map_origin_y = 3,
        SPLEV_CENTER => {
            game.level_generation.map_origin_y =
                2 + (max_y - 2 - game.level_generation.map_height) / 2
        }
        BOTTOM => game.level_generation.map_origin_y = max_y - game.level_generation.map_height - 1,
        _ => {}
    }
    if game.level_generation.map_origin_x % 2 == 0 {
        game.level_generation.map_origin_x += 1;
    }
    if game.level_generation.map_origin_y % 2 == 0 {
        game.level_generation.map_origin_y += 1;
    }
}

/// Moves a map that sticks out at the top or bottom back onto the level;
/// false if it is a themed room's, which fails instead.
/// C: sp_lev.c:lspo_map()
fn fit_map_vertically(game: &mut Game) -> bool {
    if game.level_generation.map_origin_y < 0
        || game.level_generation.map_origin_y + game.level_generation.map_height > ROWNO as i16
    {
        if game.level_generation.making_themed_rooms {
            game.level_generation.themed_room_failed = true;
            return false;
        }
        game.level_generation.map_origin_y += if game.level_generation.map_origin_y > 0 {
            -2
        } else {
            2
        };
        if game.level_generation.map_height == ROWNO as i16 {
            game.level_generation.map_origin_y = 0;
        }
        if game.level_generation.map_origin_y < 0
            || game.level_generation.map_origin_y + game.level_generation.map_height > ROWNO as i16
        {
            game.level_generation.map_origin_y = 0;
        }
    }
    true
}

/// Whether a themed room's map, where it is now, overwrites nothing: its
/// border is unused stone and each of its spots is stone or already
/// what the map puts there.
/// C: sp_lev.c:lspo_map()
fn themed_map_overwrites_nothing(game: &Game, map_fragment: &MapFragment) -> bool {
    let (start_x, start_y) = (
        game.level_generation.map_origin_x,
        game.level_generation.map_origin_y,
    );
    let (end_x, end_y) = (
        (COLNO as i16).min(start_x + game.level_generation.map_width),
        (ROWNO as i16).min(start_y + game.level_generation.map_height),
    );
    for yy in start_y - 1..end_y + 1 {
        for xx in start_x - 1..end_x + 1 {
            let placement_valid = if !crate::dungeon::level::is_on_map(xx, yy) {
                false
            } else {
                let cell = game
                    .level
                    .cell(nethack_data::support::coord::Coord { x: xx, y: yy })
                    .expect("is_on_map() was checked just before");
                if yy < start_y
                    || yy >= start_y + game.level_generation.map_height
                    || xx < start_x
                    || xx >= start_x + game.level_generation.map_width
                {
                    cell.terrain == Terrain::Stone && cell.room_no == 0
                } else {
                    let map_terrain = map_fragment.get(xx - start_x, yy - start_y);
                    if map_terrain >= MAX_TYPE {
                        continue;
                    }
                    (cell.terrain == Terrain::Stone || cell.terrain as i8 == map_terrain)
                        && cell.room_no == 0
                }
            };
            if !placement_valid {
                return false;
            }
        }
    }
    true
}

/// Writes the map's terrain onto the level, lit if `lit`, and adds each spot
/// set to `chosen`.
/// C: sp_lev.c:lspo_map()
fn load_map_terrain(
    game: &mut Game,
    map_fragment: &MapFragment,
    lit: bool,
    chosen: &mut crate::lua::selection::Selection,
) {
    for yy in game.level_generation.map_origin_y
        ..(ROWNO as i16).min(game.level_generation.map_origin_y + game.level_generation.map_height)
    {
        for xx in game.level_generation.map_origin_x
            ..(COLNO as i16)
                .min(game.level_generation.map_origin_x + game.level_generation.map_width)
        {
            let map_terrain = map_fragment.get(
                xx - game.level_generation.map_origin_x,
                yy - game.level_generation.map_origin_y,
            );
            if map_terrain >= MAX_TYPE {
                continue;
            }
            let cell = game
                .level
                .cell_mut(nethack_data::support::coord::Coord { x: xx, y: yy })
                .expect("C's maps fit the level, and the loop stops at its edges");
            cell.door_flags = 0;
            cell.horizontal = false;
            cell.room_no = 0;
            cell.edge = false;
            game.des_coder().script_set_locations[crate::dungeon::level::cell_index(xx, yy)] = true;
            chosen.set(xx, yy, true);
            game.selection_set_terrain(xx, yy, map_terrain, i8::from(lit));
        }
    }
}

/// C: nhlua.c:lcheck_param_table()
pub(in crate::lua) unsafe fn check_param_table(state: *mut ffi::lua_State) {
    unsafe {
        if ffi::lua_gettop(state) < 1 {
            ffi::lua_createtable(state, 0, 0);
        }
        ffi::lua_settop(state, 1);
        ffi::luaL_checktype(state, 1, LUA_TTABLE);
    }
}

/// C: sp_lev.c:lspo_replace_terrain()
/// C: sp_lev.c:mapfrag_match()
/// C: sp_lev.c:mapfrag_error()
pub(super) unsafe extern "C" fn des_replace_terrain(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        unsafe {
            check_param_table(state);
            let to_terrain = table_map_char(state, c"toterrain");
            if to_terrain >= MAX_TYPE {
                return 0;
            }
            let from_terrain = table_map_char_or(state, c"fromterrain", INVALID_TYPE);
            let mut map_fragment = None;
            if from_terrain == INVALID_TYPE {
                ffi::lua_getfield(state, -1, c"mapfragment".as_ptr());
                let text = CStr::from_ptr(ffi::luaL_checklstring(state, -1, std::ptr::null_mut()))
                    .to_bytes()
                    .to_vec();
                ffi::lua_settop(state, -2);
                match MapFragment::from_str(&text) {
                    None => return raise_error(state, "mapfragment error"),
                    Some(fragment) if fragment.width % 2 == 0 || fragment.height % 2 == 0 => {
                        return raise_error(
                            state,
                            "mapfragment needs to have odd height and width",
                        );
                    }
                    Some(fragment)
                        if terrain_cannot_match(
                            fragment.get(fragment.width / 2, fragment.height / 2),
                        ) =>
                    {
                        return raise_error(state, "mapfragment center must be valid terrain");
                    }
                    Some(fragment) => map_fragment = Some(fragment),
                }
            }
            let chance = i32::from(table_int(state, c"chance", 100));
            let to_lit = table_int(
                state,
                c"lit",
                i16::from(crate::dungeon::level::SET_LIT_NOCHANGE),
            ) as i8;
            let mut x1 = table_int(state, c"x1", -1);
            let mut y1 = table_int(state, c"y1", -1);
            let mut x2 = table_int(state, c"x2", -1);
            let mut y2 = table_int(state, c"y2", -1);
            if [x1, y1, x2, y2] == [-1; 4]
                && let Some(region) = table_region(state, c"region", true)
            {
                [x1, y1, x2, y2] = region;
            }
            let game = game(state);
            let mut chosen = None;
            if [x1, y1, x2, y2] == [-1; 4] {
                ffi::lua_getfield(state, 1, c"selection".as_ptr());
                if ffi::lua_type(state, -1) != crate::lua::LUA_TNIL {
                    let slot = crate::lua::selection::check(state, -1);
                    chosen = game.level_generation.lua_selection_slots[slot].clone();
                }
                ffi::lua_settop(state, -2);
            }
            let chosen = match chosen {
                Some(chosen) => chosen,
                None => {
                    let mut chosen = crate::lua::selection::Selection::default();
                    if [x1, y1, x2, y2] == [-1; 4] {
                        chosen.clear(true);
                    } else {
                        let room = game.level_generation.current_room;
                        let (mut region_x1, mut region_y1, mut region_x2, mut region_y2) =
                            (x1, y1, x2, y2);
                        get_location(game, &mut region_x1, &mut region_y1, ANY_LOC, room);
                        get_location(game, &mut region_x2, &mut region_y2, ANY_LOC, room);
                        for x in region_x1.max(0)..=region_x2.min(COLNO as i16 - 1) {
                            for y in region_y1.max(0)..=region_y2.min(ROWNO as i16 - 1) {
                                chosen.set(x, y, true);
                            }
                        }
                    }
                    chosen
                }
            };
            let mut chosen = chosen;
            let rect = chosen.bounds_of();
            for x in rect.low_x.max(1)..=rect.high_x {
                for y in rect.low_y..=rect.high_y {
                    if !chosen.get(x, y) {
                        continue;
                    }
                    let matched = if let Some(map_fragment) = &map_fragment {
                        game.level.map_fragment_match(map_fragment, x, y)
                    } else {
                        let terrain = game
                            .level
                            .cell(nethack_data::support::coord::Coord { x, y })
                            .expect("a selection holds only the level's cells")
                            .terrain;
                        (from_terrain == MATCH_WALL && terrain <= Terrain::DrawbridgeWall)
                            || terrain as i8 == from_terrain
                    };
                    if matched && game.rng.below(100) < chance {
                        game.set_terrain_and_lit_if_allowed(x, y, to_terrain, to_lit);
                    }
                }
            }
        }
        0
    })
}

/// C: sp_lev.c:match_maptyps()
pub(in crate::lua) fn match_map_types(terrain: i8, level_terrain: Terrain) -> bool {
    if terrain == MATCH_WALL && level_terrain > Terrain::DrawbridgeWall {
        return false;
    }
    !(terrain < MAX_TYPE && terrain != level_terrain as i8)
}

/// C: sp_lev.c:lspo_region()
/// C: sp_lev.c:sel_set_lit()
pub(super) unsafe extern "C" fn des_region(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            if argument_count == 2 {
                // region(selection, "lit")
                const LITS: [*const std::ffi::c_char; 3] =
                    [c"unlit".as_ptr(), c"lit".as_ptr(), std::ptr::null()];
                let slot = crate::lua::selection::check(state, 1);
                let lit = ffi::luaL_checkoption(state, 2, c"lit".as_ptr(), LITS.as_ptr()) != 0;
                let game = game(state);
                let mut chosen = game.level_generation.lua_selection_slots[slot]
                    .clone()
                    .expect("a selection's userdata keeps its slot filled until it is collected");
                if lit {
                    chosen.do_grow(W_ANY);
                }
                for (x, y) in chosen.iterate() {
                    let cell = game
                        .level
                        .cell_mut(nethack_data::support::coord::Coord { x, y })
                        .expect("iterate() yields only spots on the map");
                    cell.lit = matches!(cell.terrain, Terrain::LavaPool | Terrain::LavaWall) || lit;
                }
                return 0;
            } else if argument_count > 2 {
                return raise_error(state, "Wrong parameters");
            }
            check_param_table(state);
            let needs_fill = table_int(state, c"filled", 0) as i8;
            let irregular = table_boolean(state, c"irregular", false);
            let joined = table_boolean(state, c"joined", true);
            let do_arrival_room = table_boolean(state, c"arrival_room", false);
            let region_type = table_room_type_or(state, c"type", RoomKind::Ordinary);
            let lit = table_int(state, c"lit", -1);
            let [mut dx1, mut dy1, mut dx2, mut dy2] = table_coords_or_region(state);
            if [dx1, dy1, dx2, dy2] == [-1; 4] {
                return raise_error(state, "region needs region");
            }

            let game = game(state);
            let depth = game.topology.depth(game.hero.level);
            let lit = crate::level_generation::rooms::random_lit_state(lit, depth, &mut game.rng);
            get_location(game, &mut dx1, &mut dy1, ANY_LOC, None);
            get_location(game, &mut dx2, &mut dy2, ANY_LOC, None);

            let room_not_needed = region_type == RoomKind::Ordinary
                && !irregular
                && !do_arrival_room
                && !game.level_generation.making_themed_rooms;
            if room_not_needed || game.level.rooms.len() >= crate::dungeon::level::MAX_ROOMS {
                if !room_not_needed {
                    game.impossible("Too many rooms on new level!");
                }
                game.level.light_region(lit, dx1, dy1, dx2, dy2);
                return 0;
            }

            let room_index = game.level.rooms.len();
            let reference = crate::dungeon::level::RoomHandle::Room(room_index);
            if irregular {
                let mut bounds = crate::level_generation::rooms::Rect {
                    low_x: dx1,
                    low_y: dy1,
                    high_x: dx1,
                    high_y: dy1,
                };
                game.level.connected_room[room_index] = room_index;
                game.level.flood_fill_room(
                    dx1,
                    dy1,
                    game.level.room_no(reference),
                    lit,
                    true,
                    &mut bounds,
                );
                game.level
                    .add_irregular_room(bounds, region_type, lit, needs_fill, joined);
            } else {
                game.level.add_special_room(
                    dx1,
                    dy1,
                    dx2,
                    dy2,
                    lit,
                    region_type,
                    needs_fill,
                    joined,
                );
                game.level.topologize_by_reference(reference);
            }

            // Reported with impossible() in C when made inside a subroom's
            // contents.
            ffi::lua_getfield(state, 1, c"contents".as_ptr());
            if ffi::lua_type(state, -1) == LUA_TFUNCTION {
                let result = call_room_contents(state, reference);
                if result != 0 {
                    return result;
                }
            } else {
                ffi::lua_settop(state, -2);
            }
            self::game(state).level.add_doors_to_room(reference);
        }
        0
    })
}

impl Level {
    /// C: sp_lev.c:light_region()
    fn light_region(&mut self, lit: bool, x1: i16, y1: i16, x2: i16, y2: i16) {
        let (mut low_x, mut low_y, mut high_x, mut high_y) = (x1, y1, x2, y2);
        if lit {
            // Adjust the region for walls, but only if lit.
            low_x = (low_x - 1).max(1);
            high_x = (high_x + 1).min(COLNO as i16 - 1);
            low_y = (low_y - 1).max(0);
            high_y = (high_y + 1).min(ROWNO as i16 - 1);
        }
        for x in low_x..=high_x {
            for y in low_y..=high_y {
                let cell = self
                    .cell_mut(nethack_data::support::coord::Coord { x, y })
                    .expect("a lit region is clamped, and C's scripts give regions on the map");
                cell.lit = matches!(cell.terrain, Terrain::LavaPool | Terrain::LavaWall) || lit;
            }
        }
    }

    /// C: sp_lev.c:mapfrag_match()
    pub(in crate::lua) fn map_fragment_match(
        &self,
        map_fragment: &MapFragment,
        x: i16,
        y: i16,
    ) -> bool {
        for relative_x in -(map_fragment.width / 2)..=map_fragment.width / 2 {
            for relative_y in -(map_fragment.height / 2)..=map_fragment.height / 2 {
                let map_char = map_fragment.get(
                    relative_x + map_fragment.width / 2,
                    relative_y + map_fragment.height / 2,
                );
                let level_char = self
                    .cell(nethack_data::support::coord::Coord {
                        x: x + relative_x,
                        y: y + relative_y,
                    })
                    .ok()
                    .filter(|_| crate::dungeon::level::is_on_map(x + relative_x, y + relative_y))
                    .map_or(Terrain::Stone, |cell| cell.terrain);
                if !match_map_types(map_char, level_char) {
                    return false;
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's splev_chr2typ() in nhlua.c over char2typ[]: the location type of
    /// each map character (C's `levl_typ_types` numbers), MAX_TYPE for "x",
    /// MATCH_WALL for "w" and INVALID_TYPE for the rest.
    #[test]
    fn map_characters_stand_for_location_types() {
        for (ch, terrain) in [
            (b' ', 0),
            (b'|', 1),
            (b'-', 2),
            (b'B', 7),
            (b'T', 13),
            (b'S', 14),
            (b'H', 15),
            (b'P', 16),
            (b'}', 17),
            (b'W', 18),
            (b'L', 20),
            (b'Z', 21),
            (b'F', 22),
            (b'+', 23),
            (b'#', 24),
            (b'.', 25),
            (b'{', 28),
            (b'\\', 29),
            (b'K', 30),
            (b'I', 33),
            (b'A', 35),
            (b'C', 36),
            (b'x', 37),
            (b'w', 38),
            (b'q', 127),
            (b'\0', 127),
        ] {
            assert_eq!(map_char_terrain(ch), terrain, "{:?}", char::from(ch));
        }
    }

    /// C's check_mapchr() in nhlua.c: only a text of one character names a
    /// location type.
    #[test]
    fn only_one_character_names_a_location_type() {
        for (text, terrain) in [
            (Some("T"), 13),
            (Some("x"), MAX_TYPE),
            (Some(""), INVALID_TYPE),
            (Some(".."), INVALID_TYPE),
            (None, INVALID_TYPE),
        ] {
            assert_eq!(check_map_char(text), terrain, "{text:?}");
        }
    }

    /// C's match_maptyps() in sp_lev.c: MATCH_WALL fits stone and walls up
    /// to DBWALL; a real type fits only itself; MAX_TYPE and INVALID_TYPE
    /// fit anything.
    #[test]
    fn script_terrain_matches_level_terrain() {
        for (terrain, level_terrain, matches) in [
            (MATCH_WALL, Terrain::Stone, true),
            (MATCH_WALL, Terrain::DrawbridgeWall, true),
            (MATCH_WALL, Terrain::Tree, false),
            (MATCH_WALL, Terrain::Room, false),
            (Terrain::Room as i8, Terrain::Room, true),
            (Terrain::Room as i8, Terrain::Corridor, false),
            (MAX_TYPE, Terrain::LavaPool, true),
            (INVALID_TYPE, Terrain::Water, true),
        ] {
            assert_eq!(
                match_map_types(terrain, level_terrain),
                matches,
                "{terrain} on {level_terrain:?}"
            );
        }
    }
}

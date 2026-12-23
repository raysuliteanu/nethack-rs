// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from sp_lev.c, nhlua.c, drawing.c and
// dbridge.c. The Git history records each change and its date.
//
// Copyright (c) 1989 by Jean-Christophe Collet
// Copyright (c) 2018 by Pasi Kallinen
// Copyright (c) NetHack Development Team 1992.
// NetHack may be freely redistributed.  See license for details.

//! Level-script `des.*` callbacks. This module starts with top-level room
//! creation for ordinary levels; the other callbacks arrive with the scripts
//! that need them.
//! C: sp_lev.c
//! C: nhlua.c

use std::ffi::{CStr, c_int};

use super::ffi;
use super::{LUA_TSTRING, LUA_TTABLE, raise_error};
use crate::dungeon::level::{COLNO, ROWNO, RoomKind, Terrain};
use crate::game::Game;
use crate::level_generation::room_generation::RoomSpec;
use crate::tables::ids::{CORPSE, LOW_PM, NO_MM_FLAGS, NUMMONS, STATUE, STRAT_WAITFORU};

const LUA_TBOOLEAN: c_int = 1;
const LUA_TNUMBER: c_int = 3;
use super::LUA_TFUNCTION;

unsafe fn game<'a>(state: *mut ffi::lua_State) -> &'a mut Game {
    // SAFETY: every function here is registered with its state's game cell
    // as its first upvalue.
    unsafe { &mut *super::upvalue_game(state) }
}

/// C: nhlua.c:get_table_int_opt()
pub(super) unsafe fn table_int(state: *mut ffi::lua_State, name: &CStr, default: i16) -> i16 {
    unsafe {
        ffi::lua_getfield(state, 1, name.as_ptr());
        let value = if ffi::lua_type(state, -1) == super::LUA_TNIL {
            default
        } else {
            ffi::luaL_checkinteger(state, -1) as i16
        };
        ffi::lua_settop(state, -2);
        value
    }
}

/// C: nhlua.c:get_table_option()
pub(super) unsafe fn table_option(
    state: *mut ffi::lua_State,
    name: &CStr,
    default: &CStr,
    options: &[*const std::ffi::c_char],
) -> i16 {
    unsafe {
        ffi::lua_getfield(state, 1, name.as_ptr());
        let value = ffi::luaL_checkoption(state, -1, default.as_ptr(), options.as_ptr()) as i16;
        ffi::lua_settop(state, -2);
        value
    }
}

/// C: nhlua.c:get_table_boolean_opt()
unsafe fn table_boolean(state: *mut ffi::lua_State, name: &CStr, default: bool) -> bool {
    unsafe { table_boolean_opt(state, name, i32::from(default)) != 0 }
}

/// A boolean field whose default need not be a boolean, such as
/// `BOOL_RANDOM` (-1).
/// C: nhlua.c:get_table_boolean_opt()
unsafe fn table_boolean_opt(state: *mut ffi::lua_State, name: &CStr, default: i32) -> i32 {
    unsafe {
        ffi::lua_getfield(state, 1, name.as_ptr());
        let value = match ffi::lua_type(state, -1) {
            super::LUA_TNIL => default,
            LUA_TBOOLEAN => ffi::lua_toboolean(state, -1),
            LUA_TNUMBER => {
                let value = ffi::luaL_checkinteger(state, -1);
                if !(0..=1).contains(&value) {
                    return raise_error(state, "Expected a boolean");
                }
                value as i32
            }
            LUA_TSTRING => {
                const OPTIONS: [*const std::ffi::c_char; 5] = [
                    c"true".as_ptr(),
                    c"false".as_ptr(),
                    c"yes".as_ptr(),
                    c"no".as_ptr(),
                    std::ptr::null(),
                ];
                i32::from(matches!(
                    ffi::luaL_checkoption(state, -1, std::ptr::null(), OPTIONS.as_ptr()),
                    0 | 2
                ))
            }
            _ => return raise_error(state, "Expected a boolean"),
        };
        ffi::lua_settop(state, -2);
        value
    }
}

/// Flags of `get_location()`.
/// C: getloc_flags_t
const DRY: i32 = 0x01;
const WET: i32 = 0x02;
const HOT: i32 = 0x04;
const SOLID: i32 = 0x08;
pub(super) const ANY_LOC: i32 = 0x10;
const NO_LOC_WARN: i32 = 0x20;
const SPACELOC: i32 = 0x40;

/// A script coordinate as C packs it in a `long`: a position, with each
/// coordinate masked to 8 bits (`SP_COORD_PACK()`), or a random spot
/// satisfying `getloc` flags (`SP_COORD_PACK_RANDOM()`).
#[derive(Clone, Copy, Debug)]
pub(super) enum ScriptCoord {
    At(i16, i16),
    Random(i32),
}

impl ScriptCoord {
    /// C macro: sp_lev.h:SP_COORD_PACK()
    pub(super) fn pack(x: i16, y: i16) -> Self {
        Self::At(x & 0xff, y & 0xff)
    }

    /// A script's coordinate, or a random one when it gave none (-1, -1).
    /// C macro: sp_lev.h:SP_COORD_PACK()
    pub(super) fn from_script(x: i16, y: i16) -> Self {
        if x == -1 && y == -1 {
            Self::Random(0)
        } else {
            Self::pack(x, y)
        }
    }
}

/// The room whose contents are being made, for a `get_location()` call.
/// C: gc.coder->croom
fn script_current_room(game: &Game) -> Option<crate::dungeon::level::RoomRef> {
    game.current_room
}

/// C: sp_lev.c:is_ok_location()
/// C: sp_lev.c:good_stair_loc()
pub(crate) fn is_ok_location(game: &Game, x: i16, y: i16, humidity: i32) -> bool {
    let terrain = game
        .level
        .cell(crate::dungeon::level::Coord { x, y })
        .expect("get_location() keeps to the map")
        .terrain;
    if game.topology.is_named(game.hero.level, "water") {
        return true;
    }
    // C's is_ok_location_func, good_stair_loc(), while placing stairs.
    if game
        .level_script
        .as_ref()
        .is_some_and(|c| c.stair_locations)
    {
        return matches!(terrain, Terrain::Room | Terrain::Corridor | Terrain::Ice);
    }
    if humidity & ANY_LOC != 0 {
        return true;
    }
    if humidity & SOLID != 0 && terrain.is_obstructed() {
        return true;
    }
    // SPACE_POS(): everything after DOOR.
    if humidity & (DRY | SPACELOC) != 0 && terrain > Terrain::Door {
        let boulder_char = game.object_kind_at(crate::tables::ids::BOULDER, x, y);
        if !boulder_char || humidity & SOLID != 0 {
            return true;
        }
    }
    if humidity & WET != 0 && game.is_pool(x, y) {
        return true;
    }
    humidity & HOT != 0 && game.is_lava(x, y)
}

/// Turns a script coordinate into a map position: relative to `current_room` or
/// the map being placed, or a random acceptable spot when `x` is negative.
/// C: sp_lev.c:get_location()
fn get_location(
    game: &mut Game,
    x: &mut i16,
    y: &mut i16,
    humidity: i32,
    current_room: Option<crate::dungeon::level::RoomRef>,
) {
    let (map_x, map_y, span_x, span_y) = if let Some(current_room) = current_room {
        let room = game.level.room(current_room);
        (
            room.low_x,
            room.low_y,
            room.high_x - room.low_x + 1,
            room.high_y - room.low_y + 1,
        )
    } else {
        (
            game.map_origin_x,
            game.map_origin_y,
            game.map_width,
            game.map_height,
        )
    };
    if *x >= 0 {
        *x += map_x;
        *y += map_y;
    } else {
        let mut tries = 0;
        loop {
            if let Some(current_room) = current_room {
                let (_, position) = game.level.random_room_spot(current_room, &mut game.rng);
                (*x, *y) = (position.x, position.y);
            } else {
                *x = map_x + game.rng.below(i32::from(span_x)) as i16;
                *y = map_y + game.rng.below(i32::from(span_y)) as i16;
            }
            if is_ok_location(game, *x, *y, humidity) {
                break;
            }
            tries += 1;
            if tries >= 100 {
                break;
            }
        }
        if tries >= 100 {
            // Last try.
            let mut found = false;
            'last_try: for xx in 0..span_x {
                for yy in 0..span_y {
                    (*x, *y) = (map_x + xx, map_y + yy);
                    if is_ok_location(game, *x, *y, humidity) {
                        found = true;
                        break 'last_try;
                    }
                }
            }
            // C reports a failure with impossible() unless NO_LOC_WARN.
            if !found && humidity & NO_LOC_WARN != 0 {
                (*x, *y) = (-1, -1);
            }
        }
    }
    if humidity & ANY_LOC == 0 && !crate::dungeon::teleport::is_on_map(*x, *y) {
        if humidity & NO_LOC_WARN == 0 {
            (*x, *y) = (game.maze_max_x, game.maze_max_y);
        } else {
            (*x, *y) = (-1, -1);
        }
    }
}

/// C: sp_lev.c:get_location_coord()
/// C: sp_lev.c:get_unpacked_coord()
pub(super) fn location_coord(
    game: &mut Game,
    humidity: i32,
    room: Option<crate::dungeon::level::RoomRef>,
    coordinate: ScriptCoord,
) -> (i16, i16) {
    let (mut x, mut y, flags, is_random) = match coordinate {
        ScriptCoord::Random(flags) => (-1, -1, if flags == 0 { humidity } else { flags }, true),
        ScriptCoord::At(x, y) => (x, y, humidity, false),
    };
    get_location(
        game,
        &mut x,
        &mut y,
        flags | if is_random { NO_LOC_WARN } else { 0 },
        room,
    );
    if x == -1 && y == -1 && is_random {
        get_location(game, &mut x, &mut y, humidity, room);
    }
    (x, y)
}

/// A script coordinate relative to the room or map being made.
/// C: sp_lev.c:cvt_to_abscoord()
pub(super) fn absolute_coord(game: &Game, x: i16, y: i16) -> crate::dungeon::level::Coord {
    if let Some(room) = game.current_room {
        let room = game.level.room(room);
        crate::dungeon::level::Coord {
            x: x + room.low_x,
            y: y + room.low_y,
        }
    } else {
        crate::dungeon::level::Coord {
            x: x + game.map_origin_x,
            y: y + game.map_origin_y,
        }
    }
}

/// C: nhlua.c:get_table_str_opt()
unsafe fn table_string_opt(state: *mut ffi::lua_State, name: &CStr) -> Option<Vec<u8>> {
    unsafe {
        ffi::lua_getfield(state, -1, name.as_ptr());
        let value = (ffi::lua_type(state, -1) != super::LUA_TNIL).then(|| {
            CStr::from_ptr(ffi::luaL_checklstring(state, -1, std::ptr::null_mut()))
                .to_bytes()
                .to_vec()
        });
        ffi::lua_settop(state, -2);
        value
    }
}

/// C: nhlua.c:get_table_mapchr()
unsafe fn table_map_char(state: *mut ffi::lua_State, name: &CStr) -> i8 {
    unsafe {
        ffi::lua_getfield(state, -1, name.as_ptr());
        let terrain_name = CStr::from_ptr(ffi::luaL_checklstring(state, -1, std::ptr::null_mut()));
        let terrain = check_map_char(terrain_name.to_str().ok());
        ffi::lua_settop(state, -2);
        if terrain == INVALID_TYPE {
            raise_error(state, "Erroneous map char");
        }
        terrain
    }
}

/// C: nhlua.c:get_table_mapchr_opt()
unsafe fn table_map_char_opt(state: *mut ffi::lua_State, name: &CStr, default: i8) -> i8 {
    unsafe {
        match table_string_opt(state, name) {
            Some(terrain_name) if !terrain_name.is_empty() => {
                let terrain = check_map_char(std::str::from_utf8(&terrain_name).ok());
                if terrain == INVALID_TYPE {
                    raise_error(state, "Erroneous map char");
                }
                terrain
            }
            _ => default,
        }
    }
}

/// C: sp_lev.c:get_table_region()
/// C: sp_lev.c:get_table_intarray_entry()
unsafe fn table_region(
    state: *mut ffi::lua_State,
    name: &CStr,
    optional: bool,
) -> Option<[i16; 4]> {
    unsafe {
        ffi::lua_getfield(state, 1, name.as_ptr());
        if optional && ffi::lua_type(state, -1) == super::LUA_TNIL {
            ffi::lua_settop(state, -2);
            return None;
        }
        ffi::luaL_checktype(state, -1, LUA_TTABLE);
        if ffi::lua_rawlen(state, -1) != 4 {
            raise_error(state, "Not a region");
        }
        let mut region = [0; 4];
        for (index, value) in region.iter_mut().enumerate() {
            ffi::lua_rawgeti(state, -1, index as i64 + 1);
            *value = ffi::luaL_checkinteger(state, -1) as i16;
            ffi::lua_settop(state, -2);
        }
        ffi::lua_settop(state, -2);
        Some(region)
    }
}

/// C: sp_lev.c:get_table_coords_or_region()
unsafe fn table_coords_or_region(state: *mut ffi::lua_State) -> [i16; 4] {
    unsafe {
        let coords = [
            table_int(state, c"x1", -1),
            table_int(state, c"y1", -1),
            table_int(state, c"x2", -1),
            table_int(state, c"y2", -1),
        ];
        if coords == [-1; 4] {
            table_region(state, c"region", false).expect("not optional")
        } else {
            coords
        }
    }
}

/// C: sp_lev.c:get_table_roomtype_opt()
unsafe fn table_room_type_opt(
    state: *mut ffi::lua_State,
    name: &CStr,
    default: RoomKind,
) -> RoomKind {
    unsafe {
        match table_string_opt(state, name) {
            // C reports an unknown type with impossible() and keeps the
            // default.
            Some(name) if !name.is_empty() => RoomKind::from_name(&name).unwrap_or(default),
            _ => default,
        }
    }
}

pub(super) unsafe fn set_int(state: *mut ffi::lua_State, name: &CStr, value: i64) {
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
    reference: crate::dungeon::level::RoomRef,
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
    reference: crate::dungeon::level::RoomRef,
) -> c_int {
    unsafe {
        let game = game(state);
        let previous_room = game.current_room.replace(reference);
        push_room_table(state, game, reference);
        let status = super::protected_call(state, 1, 0);
        self::game(state).current_room = previous_room;
        if status != super::LUA_OK {
            return ffi::lua_error(state);
        }
    }
    0
}

/// Creates one top-level room and invokes its contents callback.
/// C: sp_lev.c:lspo_room()
unsafe extern "C" fn des_room(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        unsafe {
            let game = game(state);
            if game.making_themed_rooms && game.themed_room_failed {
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
            let kind = table_room_type_opt(state, c"type", RoomKind::Ordinary);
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
                    if game.making_themed_rooms { 0 } else { 1 },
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
                    game.making_themed_rooms,
                    game.current_room,
                )
                .expect("room creation keeps coordinates in bounds");
            let Some(room_index) = created else {
                if game.making_themed_rooms {
                    game.themed_room_failed = true;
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
pub(super) const INVALID_TYPE: i8 = 127;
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
pub(super) fn map_char_terrain(ch: u8) -> i8 {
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
pub(super) fn check_map_char(s: Option<&str>) -> i8 {
    match s.map(str::as_bytes) {
        Some([ch]) => map_char_terrain(*ch),
        _ => INVALID_TYPE,
    }
}

/// A map from a level script.
/// C: struct mapfragment
pub(super) struct MapFragment {
    data: Vec<u8>,
    /// C: wid
    width: i16,
    /// C: hei
    height: i16,
}

impl MapFragment {
    /// C: sp_lev.c:mapfrag_fromstr()
    pub(super) fn from_str(text: &[u8]) -> Option<Self> {
        let data = crate::support::util::strip_digits(text);
        let map_width = crate::support::util::longest_line_length(&data) as i16;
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
    pub(super) fn error(&self) -> Option<&'static str> {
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
        assert!(
            !(y < 0 || x < 0 || y > self.height - 1 || x > self.width - 1),
            "outside mapfrag ({},{}), wanted ({x},{y})",
            self.width,
            self.height
        );
        let index = (y * (self.width + 1) + x) as usize;
        map_char_terrain(self.data.get(index).copied().unwrap_or(0))
    }
}

/// Places a map, retrying a themed room's position until it overwrites
/// nothing, loads its terrain and runs its contents callback. Returns the
/// selection of the locations it set.
///
/// C: sp_lev.c:lspo_map()
unsafe extern "C" fn des_map(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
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
            if game(state).making_themed_rooms && game(state).themed_room_failed {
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
            let mut chosen = super::selection::Selection::default();
            let (old_x, old_y) = (x, y);
            let mut tries = 0;
            'redo_maploc: loop {
                game.map_width = map_fragment.width;
                game.map_height = map_fragment.height;
                if left_right == -1 && top_bottom == -1 {
                    if game.making_themed_rooms && (old_x == -1 || old_y == -1) {
                        if old_x == -1 {
                            x = if let Some(current_room) = game.current_room {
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
                            y = if let Some(current_room) = game.current_room {
                                let room = game.level.room(current_room);
                                let random_y = game.rng.range(
                                    i32::from(room.high_y - room.low_y + 1),
                                    i32::from(room.low_y),
                                ) as i16;
                                (random_y - map_fragment.height).max(1)
                            } else {
                                game.rng
                                    .below(i32::from(ROWNO as i16 - map_fragment.height))
                                    as i16
                            };
                        }
                    }
                    if !crate::dungeon::teleport::is_on_map(x, y) {
                        return raise_error(
                            state,
                            "Map requires either x,y or halign,valign params",
                        );
                    }
                    if let Some(current_room) = game.current_room {
                        let room = game.level.room(current_room);
                        game.map_origin_x = x + room.low_x;
                        game.map_origin_y = y + room.low_y;
                        game.map_width = map_fragment.width.min(room.high_x - room.low_x);
                        game.map_height = map_fragment.height.min(room.high_y - room.low_y);
                    } else {
                        game.map_width = map_fragment.width;
                        game.map_height = map_fragment.height;
                        game.map_origin_x = x;
                        game.map_origin_y = y;
                    }
                } else {
                    // Place the map at halign, valign.
                    let (max_x, max_y) = (game.maze_max_x, game.maze_max_y);
                    match left_right {
                        SPLEV_LEFT => {
                            let init_present =
                                game.level_script.as_ref().is_some_and(|c| c.init_present);
                            game.map_origin_x = if init_present { 1 } else { 3 };
                        }
                        SPLEV_H_LEFT => game.map_origin_x = 2 + (max_x - 2 - game.map_width) / 4,
                        SPLEV_CENTER => game.map_origin_x = 2 + (max_x - 2 - game.map_width) / 2,
                        SPLEV_H_RIGHT => {
                            game.map_origin_x = 2 + (max_x - 2 - game.map_width) * 3 / 4
                        }
                        SPLEV_RIGHT => game.map_origin_x = max_x - game.map_width - 1,
                        _ => {}
                    }
                    match top_bottom {
                        TOP => game.map_origin_y = 3,
                        SPLEV_CENTER => game.map_origin_y = 2 + (max_y - 2 - game.map_height) / 2,
                        BOTTOM => game.map_origin_y = max_y - game.map_height - 1,
                        _ => {}
                    }
                    if game.map_origin_x % 2 == 0 {
                        game.map_origin_x += 1;
                    }
                    if game.map_origin_y % 2 == 0 {
                        game.map_origin_y += 1;
                    }
                }

                if game.map_origin_y < 0 || game.map_origin_y + game.map_height > ROWNO as i16 {
                    if game.making_themed_rooms {
                        game.themed_room_failed = true;
                        break 'redo_maploc;
                    }
                    game.map_origin_y += if game.map_origin_y > 0 { -2 } else { 2 };
                    if game.map_height == ROWNO as i16 {
                        game.map_origin_y = 0;
                    }
                    if game.map_origin_y < 0 || game.map_origin_y + game.map_height > ROWNO as i16 {
                        game.map_origin_y = 0;
                    }
                }
                if game.map_width <= 1 && game.map_height <= 1 {
                    game.reset_map_origin_and_size();
                    break 'redo_maploc;
                }

                // Themed rooms should never overwrite anything.
                if game.making_themed_rooms {
                    let (start_x, start_y) = (game.map_origin_x, game.map_origin_y);
                    let (end_x, end_y) = (
                        (COLNO as i16).min(start_x + game.map_width),
                        (ROWNO as i16).min(start_y + game.map_height),
                    );
                    for yy in start_y - 1..end_y + 1 {
                        for xx in start_x - 1..end_x + 1 {
                            let placement_valid = if !crate::dungeon::teleport::is_on_map(xx, yy) {
                                false
                            } else {
                                let cell = game
                                    .level
                                    .cell(crate::dungeon::level::Coord { x: xx, y: yy })
                                    .expect("isok");
                                if yy < start_y
                                    || yy >= start_y + game.map_height
                                    || xx < start_x
                                    || xx >= start_x + game.map_width
                                {
                                    cell.terrain == Terrain::Stone && cell.room_no == 0
                                } else {
                                    let map_terrain = map_fragment.get(xx - start_x, yy - start_y);
                                    if map_terrain >= MAX_TYPE {
                                        continue;
                                    }
                                    (cell.terrain == Terrain::Stone
                                        || cell.terrain as i8 == map_terrain)
                                        && cell.room_no == 0
                                }
                            };
                            if !placement_valid {
                                let retry = tries < 100 && (left_right == -1 || top_bottom == -1);
                                tries += 1;
                                if retry {
                                    continue 'redo_maploc;
                                }
                                game.themed_room_failed = true;
                                break 'redo_maploc;
                            }
                        }
                    }
                }

                for yy in game.map_origin_y..(ROWNO as i16).min(game.map_origin_y + game.map_height)
                {
                    for xx in
                        game.map_origin_x..(COLNO as i16).min(game.map_origin_x + game.map_width)
                    {
                        let map_terrain =
                            map_fragment.get(xx - game.map_origin_x, yy - game.map_origin_y);
                        if map_terrain >= MAX_TYPE {
                            continue;
                        }
                        let cell = game
                            .level
                            .cell_mut(crate::dungeon::level::Coord { x: xx, y: yy })
                            .expect("map in bounds");
                        cell.door_flags = 0;
                        cell.horizontal = false;
                        cell.room_no = 0;
                        cell.edge = false;
                        game.des_coder().script_set_locations
                            [crate::dungeon::level::cell_index(xx, yy)] = true;
                        chosen.set(xx, yy, true);
                        game.selection_set_terrain(xx, yy, map_terrain, i8::from(lit));
                    }
                }
                break;
            }

            if game.making_themed_rooms && game.themed_room_failed {
                // Trying to make a themed room moved xstart and ystart.
                game.reset_map_origin_and_size();
            } else if has_contents {
                push_size_table(state, game.map_width, game.map_height);
                let status = super::protected_call(state, 1, 0);
                if status != super::LUA_OK {
                    return ffi::lua_error(state);
                }
                self::game(state).reset_map_origin_and_size();
            }
            super::selection::push(state, self::game(state), chosen);
        }
        1
    })
}

/// C: nhlua.c:lcheck_param_table()
pub(super) unsafe fn check_param_table(state: *mut ffi::lua_State) {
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
unsafe extern "C" fn des_replace_terrain(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        unsafe {
            check_param_table(state);
            let to_terrain = table_map_char(state, c"toterrain");
            if to_terrain >= MAX_TYPE {
                return 0;
            }
            let from_terrain = table_map_char_opt(state, c"fromterrain", INVALID_TYPE);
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
                if ffi::lua_type(state, -1) != super::LUA_TNIL {
                    let slot = super::selection::check(state, -1);
                    chosen = game.lua_selection_slots[slot].clone();
                }
                ffi::lua_settop(state, -2);
            }
            let chosen = match chosen {
                Some(chosen) => chosen,
                None => {
                    let mut chosen = super::selection::Selection::default();
                    if [x1, y1, x2, y2] == [-1; 4] {
                        chosen.clear(true);
                    } else {
                        let room = script_current_room(game);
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
                        map_fragment_match(game, map_fragment, x, y)
                    } else {
                        let terrain = game
                            .level
                            .cell(crate::dungeon::level::Coord { x, y })
                            .expect("selection in bounds")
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

/// C: sp_lev.c:mapfrag_match()
pub(super) fn map_fragment_match(game: &Game, map_fragment: &MapFragment, x: i16, y: i16) -> bool {
    for relative_x in -(map_fragment.width / 2)..=map_fragment.width / 2 {
        for relative_y in -(map_fragment.height / 2)..=map_fragment.height / 2 {
            let map_char = map_fragment.get(
                relative_x + map_fragment.width / 2,
                relative_y + map_fragment.height / 2,
            );
            let level_char = game
                .level
                .cell(crate::dungeon::level::Coord {
                    x: x + relative_x,
                    y: y + relative_y,
                })
                .ok()
                .filter(|_| crate::dungeon::teleport::is_on_map(x + relative_x, y + relative_y))
                .map_or(Terrain::Stone, |cell| cell.terrain);
            if !match_map_types(map_char, level_char) {
                return false;
            }
        }
    }
    true
}

/// C: sp_lev.c:match_maptyps()
pub(super) fn match_map_types(terrain: i8, level_terrain: Terrain) -> bool {
    if terrain == MATCH_WALL && level_terrain > Terrain::DrawbridgeWall {
        return false;
    }
    !(terrain < MAX_TYPE && terrain != level_terrain as i8)
}

/// C: sp_lev.c:lspo_region()
/// C: sp_lev.c:sel_set_lit()
unsafe extern "C" fn des_region(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            if argument_count == 2 {
                // region(selection, "lit")
                const LITS: [*const std::ffi::c_char; 3] =
                    [c"unlit".as_ptr(), c"lit".as_ptr(), std::ptr::null()];
                let slot = super::selection::check(state, 1);
                let lit = ffi::luaL_checkoption(state, 2, c"lit".as_ptr(), LITS.as_ptr()) != 0;
                let game = game(state);
                let mut chosen = game.lua_selection_slots[slot]
                    .clone()
                    .expect("a live selection");
                if lit {
                    chosen.do_grow(W_ANY);
                }
                for (x, y) in chosen.iterate() {
                    let cell = game
                        .level
                        .cell_mut(crate::dungeon::level::Coord { x, y })
                        .expect("isok");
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
            let region_type = table_room_type_opt(state, c"type", RoomKind::Ordinary);
            let lit = table_int(state, c"lit", -1);
            let [mut dx1, mut dy1, mut dx2, mut dy2] = table_coords_or_region(state);
            if [dx1, dy1, dx2, dy2] == [-1; 4] {
                return raise_error(state, "region needs region");
            }

            let game = game(state);
            let depth = game.topology.depth(game.hero.level);
            let lit = crate::level_generation::room_generation::random_lit_state(
                lit,
                depth,
                &mut game.rng,
            );
            get_location(game, &mut dx1, &mut dy1, ANY_LOC, None);
            get_location(game, &mut dx2, &mut dy2, ANY_LOC, None);

            let room_not_needed = region_type == RoomKind::Ordinary
                && !irregular
                && !do_arrival_room
                && !game.making_themed_rooms;
            if room_not_needed || game.level.rooms.len() >= crate::dungeon::level::MAX_ROOMS {
                // C reports a full room list with impossible().
                light_region(game, lit, dx1, dy1, dx2, dy2);
                return 0;
            }

            let room_index = game.level.rooms.len();
            let reference = crate::dungeon::level::RoomRef::Room(room_index);
            if irregular {
                let mut bounds = crate::level_generation::room_generation::Rect {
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
                    &mut 0,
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

/// C: sp_lev.c:light_region()
fn light_region(game: &mut Game, lit: bool, x1: i16, y1: i16, x2: i16, y2: i16) {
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
            let cell = game
                .level
                .cell_mut(crate::dungeon::level::Coord { x, y })
                .expect("region in bounds");
            cell.lit = matches!(cell.terrain, Terrain::LavaPool | Terrain::LavaWall) || lit;
        }
    }
}

/// C: sp_lev.c:get_table_xy_or_coord()
unsafe fn table_position(state: *mut ffi::lua_State) -> (i16, i16) {
    unsafe {
        let x = table_int(state, c"x", -1);
        let y = table_int(state, c"y", -1);
        if x != -1 || y != -1 {
            return (x, y);
        }
        ffi::lua_getfield(state, 1, c"coord".as_ptr());
        let coord = table_coord_at(state, -1);
        ffi::lua_settop(state, -2);
        coord.unwrap_or((x, y))
    }
}

/// The coordinate at stack index `index`: a table `{x=, y=}` or `{x, y}`,
/// or nothing for nil.
/// C: sp_lev.c:get_coord()
pub(super) unsafe fn table_coord_at(
    state: *mut ffi::lua_State,
    index: c_int,
) -> Option<(i16, i16)> {
    unsafe {
        let index = if index < 0 {
            ffi::lua_gettop(state) + index + 1
        } else {
            index
        };
        match ffi::lua_type(state, index) {
            LUA_TTABLE => {}
            super::LUA_TNIL => return None,
            _ => {
                raise_error(state, "non-table coord specified");
                return None;
            }
        }
        ffi::lua_getfield(state, index, c"x".as_ptr());
        let x = (ffi::lua_type(state, -1) != super::LUA_TNIL)
            .then(|| ffi::luaL_checkinteger(state, -1) as i16);
        ffi::lua_settop(state, -2);
        if let Some(x) = x {
            ffi::lua_getfield(state, index, c"y".as_ptr());
            if ffi::lua_type(state, -1) == super::LUA_TNIL {
                raise_error(state, "Not a coordinate");
            }
            let y = ffi::luaL_checkinteger(state, -1) as i16;
            ffi::lua_settop(state, -2);
            return Some((x, y));
        }
        if ffi::lua_rawlen(state, index) != 2 {
            raise_error(state, "Not a coordinate");
        }
        let entry = |n| {
            ffi::lua_rawgeti(state, index, n);
            if ffi::lua_type(state, -1) != LUA_TNUMBER {
                raise_error(state, "Array entry is not a number");
            }
            let value = ffi::luaL_checkinteger(state, -1) as i16;
            ffi::lua_settop(state, -2);
            value
        };
        let x = entry(1);
        let y = entry(2);
        Some((x, y))
    }
}

/// An object a level script asks for.
/// C: object
struct ScriptObject {
    id: i16,
    class: i32,
    coord: ScriptCoord,
    /// C: spe
    special: i32,
    curse_state: i32,
    /// C: corpsenm
    corpse_species: i32,
    name: Option<String>,
    /// C: quan
    quantity: i64,
    buried: bool,
    lit: bool,
    eroded: i16,
    locked: i32,
    trapped: i32,
    /// C: tknown
    trap_known: i32,
    recharged: i16,
    greased: bool,
    broken: bool,
    achievement: bool,
    /// [`SP_OBJ_CONTENT`] and [`SP_OBJ_CONTAINER`].
    /// C: containment
    containment: u8,
}

/// The object goes in the container being filled.
/// C: SP_OBJ_CONTENT
const SP_OBJ_CONTENT: u8 = 0x1;
/// The object is a container with a contents function.
/// C: SP_OBJ_CONTAINER
const SP_OBJ_CONTAINER: u8 = 0x2;
/// How deeply containers can nest.
/// C: MAX_CONTAINMENT
const MAX_CONTAINMENT: usize = 10;

/// C: sp_lev.c:get_table_int_or_random()
unsafe fn table_int_or_random(state: *mut ffi::lua_State, name: &CStr, random_value: i32) -> i32 {
    unsafe {
        ffi::lua_getfield(state, 1, name.as_ptr());
        let value = match ffi::lua_type(state, -1) {
            super::LUA_TNIL => random_value,
            LUA_TNUMBER => ffi::luaL_checkinteger(state, -1) as i32,
            _ => {
                let text = ffi::luaL_checklstring(state, -1, std::ptr::null_mut());
                if crate::support::util::compare_ignore_case(
                    CStr::from_ptr(text).to_bytes(),
                    b"random",
                ) != 0
                {
                    let message = format!(
                        "Expected integer or \"random\" for \"{}\", got \"{}\"",
                        name.to_string_lossy(),
                        CStr::from_ptr(text).to_string_lossy()
                    );
                    return raise_error(state, message);
                }
                random_value
            }
        };
        ffi::lua_settop(state, -2);
        value
    }
}

/// C: sp_lev.c:lspo_object()
/// C: sp_lev.c:get_table_buc()
/// C: sp_lev.c:get_table_objclass()
/// C: sp_lev.c:get_table_objtype()
/// C: sp_lev.c:spo_pop_container()
unsafe extern "C" fn des_object(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        use crate::tables::ids::{
            CORPSTAT_FEMALE, CORPSTAT_HISTORIC, CORPSTAT_MALE, EGG, FIGURINE, G_IGNORE, G_NOGEN,
            NON_PM, STRANGE_OBJECT, TIN,
        };
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            let mut o = ScriptObject {
                id: 0,
                class: 0,
                coord: ScriptCoord::Random(0),
                special: -127,
                curse_state: 0,
                corpse_species: i32::from(NON_PM),
                name: None,
                quantity: -1,
                buried: false,
                lit: false,
                eroded: 0,
                locked: -1,
                trapped: -1,
                trap_known: -1,
                recharged: 0,
                greased: false,
                broken: false,
                achievement: false,
                containment: 0,
            };
            let (mut object_x, mut object_y) = (-1, -1);
            let mut maybe_contents = false;
            let by_string = |o: &mut ScriptObject, given: &[u8]| {
                if given.len() == 1 {
                    o.class = i32::from(given[0]);
                    o.id = STRANGE_OBJECT;
                } else {
                    o.class = -1;
                    let name = String::from_utf8_lossy(given);
                    o.id = super::obj::find_object_type(state, game(state), Some(&name), -1);
                }
            };
            let checkstring = |index| {
                CStr::from_ptr(ffi::luaL_checklstring(state, index, std::ptr::null_mut()))
                    .to_bytes()
                    .to_vec()
            };
            if argument_count == 1 && ffi::lua_type(state, 1) == LUA_TSTRING {
                by_string(&mut o, &checkstring(1));
            } else if argument_count == 2
                && ffi::lua_type(state, 1) == LUA_TSTRING
                && ffi::lua_type(state, 2) == LUA_TTABLE
            {
                let given = checkstring(1);
                (object_x, object_y) = table_coord_at(state, 2).unwrap_or((object_x, object_y));
                by_string(&mut o, &given);
            } else if argument_count == 3
                && ffi::lua_type(state, 2) == LUA_TNUMBER
                && ffi::lua_type(state, 3) == LUA_TNUMBER
            {
                let given = checkstring(1);
                object_x = ffi::luaL_checkinteger(state, 2) as i16;
                object_y = ffi::luaL_checkinteger(state, 3) as i16;
                by_string(&mut o, &given);
            } else {
                check_param_table(state);
                o.special = table_int_or_random(state, c"spe", -127);
                const BUCS: [*const std::ffi::c_char; 8] = [
                    c"random".as_ptr(),
                    c"blessed".as_ptr(),
                    c"uncursed".as_ptr(),
                    c"cursed".as_ptr(),
                    c"not-cursed".as_ptr(),
                    c"not-uncursed".as_ptr(),
                    c"not-blessed".as_ptr(),
                    std::ptr::null(),
                ];
                o.curse_state = i32::from(table_option(state, c"buc", c"random", &BUCS));
                o.name = table_string_opt(state, c"name")
                    .map(|name| String::from_utf8_lossy(&name).into_owned());
                o.quantity = i64::from(table_int_or_random(state, c"quantity", -1));
                o.buried = table_boolean(state, c"buried", false);
                o.lit = table_boolean(state, c"lit", false);
                o.eroded = table_int(state, c"eroded", 0);
                o.locked = table_boolean_opt(state, c"locked", -1);
                o.trapped = table_boolean_opt(state, c"trapped", -1);
                o.trap_known = table_boolean_opt(state, c"trap_known", -1);
                o.recharged = table_int(state, c"recharged", 0);
                o.greased = table_boolean(state, c"greased", false);
                o.broken = table_boolean(state, c"broken", false);
                o.achievement = table_boolean(state, c"achievement", false);
                (object_x, object_y) = table_position(state);
                let class = |state| match table_string_opt(state, c"class") {
                    Some(class) if class.len() == 1 => i32::from(class[0]),
                    _ => -1,
                };
                let id = table_string_opt(state, c"id")
                    .map(|id| String::from_utf8_lossy(&id).into_owned());
                o.id = super::obj::find_object_type(
                    state,
                    game(state),
                    id.as_deref(),
                    class(state) as i8,
                );
                o.class = class(state);
                maybe_contents = true;
            }
            o.coord = ScriptCoord::from_script(object_x, object_y);
            let game = game(state);
            if o.class == -1 && o.id > STRANGE_OBJECT {
                o.class = i32::from(game.object_types.types[o.id as usize].class);
            } else if o.class > -1 && o.id == STRANGE_OBJECT {
                o.id = -1;
            }

            if matches!(o.id, STATUE | EGG | CORPSE | TIN | FIGURINE) {
                let mut species = None;
                let mut not_species_object = false;
                if let Some(wanted_species) = table_string_opt(state, c"montype") {
                    let is = |name: &[u8]| {
                        crate::support::util::compare_ignore_case(&wanted_species, name) == 0
                    };
                    if (o.id == TIN && (is(b"spinach") || is(b"empty")))
                        || (o.id == EGG && is(b"empty"))
                    {
                        o.corpse_species = i32::from(NON_PM);
                        o.special = i32::from(is(b"spinach"));
                        not_species_object = true;
                    } else if wanted_species.len() == 1
                        && monster_class_from_char(wanted_species[0])
                            != crate::tables::ids::MAXMCLASSES
                    {
                        species = game.random_species_of_class(
                            monster_class_from_char(wanted_species[0]),
                            G_NOGEN | G_IGNORE,
                        );
                    } else {
                        species = (LOW_PM..NUMMONS).find(|&i| {
                            game.monster_types[i as usize]
                                .names
                                .iter()
                                .flatten()
                                .any(|name| is(name.as_bytes()))
                        });
                    }
                    match species {
                        Some(species) => o.corpse_species = i32::from(species),
                        None if !not_species_object => {
                            return raise_error(state, "Unknown montype");
                        }
                        None => {}
                    }
                }
                if o.id == STATUE || o.id == CORPSE {
                    let mut level_flags = 0;
                    if table_boolean(state, c"historic", false) {
                        level_flags |= CORPSTAT_HISTORIC;
                    }
                    if table_boolean(state, c"male", false) {
                        level_flags |= CORPSTAT_MALE;
                    }
                    if table_boolean(state, c"female", false) {
                        level_flags |= CORPSTAT_FEMALE;
                    }
                    o.special = i32::from(level_flags);
                } else if o.id == EGG {
                    o.special = i32::from(table_boolean(state, c"laid_by_you", false));
                } else if !not_species_object {
                    o.special = 0;
                }
            }

            let merges = |game: &Game, id: i16| game.object_types.types[id as usize].merge;
            let mut quantity_left = if o.id > STRANGE_OBJECT { o.quantity } else { 0 };
            if !game.filling_containers.is_empty() {
                o.containment |= SP_OBJ_CONTENT;
            }
            if maybe_contents {
                ffi::lua_getfield(state, 1, c"contents".as_ptr());
                if ffi::lua_type(state, -1) != super::LUA_TNIL {
                    o.containment |= SP_OBJ_CONTAINER;
                }
            }
            let mut object;
            loop {
                object = match create_object(game, &o, script_current_room(game)) {
                    Ok(object) => object,
                    Err(message) => return raise_error(state, message),
                };
                quantity_left -= 1;
                if !(quantity_left > 0 && o.id > STRANGE_OBJECT && !merges(game, o.id)) {
                    break;
                }
            }
            if ffi::lua_type(state, -1) == LUA_TFUNCTION {
                super::obj::push_obj(state, game, object);
                if super::protected_call(state, 1, 0) != super::LUA_OK {
                    return ffi::lua_error(state);
                }
            } else {
                ffi::lua_settop(state, -2);
            }
            let game = self::game(state);
            if o.containment & SP_OBJ_CONTAINER != 0 {
                game.filling_containers.pop();
            }
            // Upstream bug UB-010 (docs/upstream-bugs.md): bug-compatible with C,
            // which returns an object that merged into a monster's inventory;
            // it is pushed as one freed while the script held it.
            let pushed = object.filter(|&object| game.objects.contains(object));
            super::obj::push_obj(state, game, pushed);
        }
        1
    })
}

/// Makes the object a level script asked for. Errors name C paths that are
/// not ported yet.
/// C: sp_lev.c:create_object()
fn create_object(
    game: &mut Game,
    o: &ScriptObject,
    room: Option<crate::dungeon::level::RoomRef>,
) -> Result<Option<crate::game::ObjectId>, &'static str> {
    use crate::tables::ids::{COIN_CLASS, MAXOCLASSES, NON_PM, ONAME_LEVEL_DEF, RANDOM_CLASS};
    let named = o.name.is_some();
    let (x, y) = location_coord(game, DRY, room, o.coord);
    let c = if o.class >= 0 { o.class } else { 0 };
    let mut object = if c == 0 {
        game.make_random_object_at(RANDOM_CLASS, x, y, !named)
    } else if o.id != -1 {
        game.make_object_at(o.id, x, y, true, !named)
    } else {
        // Level scripts use the default object class symbols.
        let class = super::obj::object_class_from_char(c as i8);
        assert!(
            class != MAXOCLASSES,
            "create_object:  unexpected object class '{}'",
            c as u8 as char
        );
        // Create piles of gold properly.
        if class == COIN_CLASS {
            game.make_gold(0, x, y)
        } else {
            game.make_random_object_at(class, x, y, !named)
        }
    };
    if o.special != -127 {
        game.objects.get_mut(object).special = o.special as i8;
    }
    match o.curse_state {
        1 => game.bless(object),
        2 => {
            game.unbless(object);
            game.uncurse(object);
        }
        3 => game.curse(object),
        4 => game.uncurse(object),
        5 => game.bless_or_curse(object, 1),
        6 => game.unbless(object),
        _ => {}
    }
    // corpsenm is "empty" if -1, random if -2, otherwise specific.
    if o.corpse_species != i32::from(NON_PM) {
        let corpse_species = if o.corpse_species == i32::from(NON_PM) - 1 {
            game.random_monster_species()
        } else {
            o.corpse_species
        };
        game.set_corpse_species(object, corpse_species);
    }
    if let Some(name) = &o.name {
        object = game.name_object(object, name, ONAME_LEVEL_DEF);
        if game.objects.get(object).kind == crate::tables::ids::SPE_NOVEL {
            let index = game.objects.get(object).corpse_species;
            if let Some((index, _)) = game.find_novel(name, index) {
                game.objects.get_mut(object).corpse_species = index;
            }
        }
    }
    let item = game.objects.get_mut(object);
    if o.eroded != 0 {
        if o.eroded < 0 {
            item.erosion_proof = true;
        } else {
            item.erosion = (o.eroded % 4) as u8;
            item.corrosion = ((o.eroded >> 2) % 4) as u8;
        }
    } else {
        item.erosion = 0;
        item.corrosion = 0;
        item.erosion_proof = false;
    }
    if o.recharged != 0 {
        item.recharge_count = (o.recharged % 8) as u8;
    }
    if o.locked == 0 || o.locked == 1 {
        item.locked = o.locked != 0;
    } else if o.broken {
        item.lock_broken = true;
        item.locked = false;
    }
    if o.trapped == 0 || o.trapped == 1 {
        item.trapped = o.trapped != 0;
    }
    if o.trapped != 0 && (o.trap_known == 0 || o.trap_known == 1) {
        item.trap_known = o.trap_known != 0;
    }
    item.greased = o.greased;
    let object_type = item.kind;
    if o.quantity > 0 && game.object_types.types[object_type as usize].merge {
        game.objects.get_mut(object).quantity = o.quantity;
        game.objects.get_mut(object).weight = game.weight(object) as u32;
    }
    if o.containment & SP_OBJ_CONTENT == 0
        && game.filling_containers.is_empty()
        && let Some(carrier) = game.inventory_carrying_monster
    {
        // A monster's custom inventory.
        game.remove_object(object);
        if game.objects.get(object).kind == crate::tables::ids::SADDLE && game.can_saddle(carrier) {
            game.put_saddle_on_monster(Some(object), carrier);
        } else {
            game.monster_pick_up(carrier, object);
        }
    } else if o.containment & SP_OBJ_CONTENT != 0
        && let Some(&contained) = game.filling_containers.last()
    {
        game.remove_object(object);
        match contained {
            Some(contained) => {
                object = game.add_to_container(contained, object);
                game.objects.get_mut(contained).weight = game.weight(contained) as u32;
            }
            None => {
                // The container was freed.
                if game.objects.get(object).artifact != 0 {
                    // Uncreate a random artifact.
                    let name = game
                        .objects
                        .get(object)
                        .given_name()
                        .unwrap_or_default()
                        .to_owned();
                    game.artifact_exists(object, &name, false, crate::tables::ids::ONAME_NO_FLAGS);
                }
                game.free_object_tree(object);
                return Ok(None);
            }
        }
    }
    if o.containment & SP_OBJ_CONTAINER != 0 {
        game.delete_contents(object);
        // C reports deeper nesting with impossible().
        if game.filling_containers.len() < MAX_CONTAINMENT {
            game.filling_containers.push(Some(object));
        }
    }
    if o.id == STATUE
        && game.topology.is_named(game.hero.level, "medusa")
        && o.corpse_species == i32::from(NON_PM)
    {
        // Medusa's statues are petrified monsters: not stone-resistant, and
        // holding the monster's inventory.
        game.medusa_statue(object);
    }
    if o.achievement {
        let hero_level = game.hero.level;
        let (o_id, object_type) = (game.objects.get(object).id, game.objects.get(object).kind);
        let achievements = &mut game.action_context.achievements;
        // C reports a second prize, or one elsewhere, with impossible().
        if game.topology.is_named(hero_level, "minend") {
            if achievements.mines_prize_id == 0 {
                achievements.mines_prize_id = o_id;
                achievements.mines_prize_type = object_type;
                // Prevent stacking; reset when picked up.
                game.objects.get_mut(object).no_merge = true;
            }
        } else if game.topology.is_named(hero_level, "soko1") && achievements.sokoban_prize_id == 0
        {
            achievements.sokoban_prize_id = o_id;
            achievements.sokoban_prize_type = object_type;
            game.objects.get_mut(object).no_merge = true;
        }
    }
    if o.containment & SP_OBJ_CONTENT == 0 {
        game.stack_object(object);
        if o.lit {
            game.begin_burn(object, false);
        }
        if o.buried && game.bury_an_object(object) {
            if let Some(top) = game.filling_containers.last_mut() {
                *top = None;
            }
            return Ok(None);
        }
    }
    Ok(Some(object))
}

const D_NODOOR: i32 = 0x00;
const D_BROKEN: i32 = 0x01;
const D_ISOPEN: i32 = 0x02;
const D_CLOSED: i32 = 0x04;
const D_LOCKED: i32 = 0x08;
const D_TRAPPED: i32 = 0x10;
const D_SECRET: i32 = 0x20;
const W_NORTH: i32 = 1;
const W_SOUTH: i32 = 2;
/// Any wall, chosen at random.
/// C: W_RANDOM
const W_RANDOM: i32 = -1;
const W_EAST: i32 = 4;
const W_WEST: i32 = 8;
const W_ANY: i32 = W_NORTH | W_SOUTH | W_EAST | W_WEST;

/// C: sp_lev.c:lspo_door()
/// C: sp_lev.c:rnddoor()
unsafe extern "C" fn des_door(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        const DOORSTATES: [*const std::ffi::c_char; 8] = [
            c"random".as_ptr(),
            c"open".as_ptr(),
            c"closed".as_ptr(),
            c"locked".as_ptr(),
            c"nodoor".as_ptr(),
            c"broken".as_ptr(),
            c"secret".as_ptr(),
            std::ptr::null(),
        ];
        const DOORSTATES2I: [i32; 7] = [
            -1, D_ISOPEN, D_CLOSED, D_LOCKED, D_NODOOR, D_BROKEN, D_SECRET,
        ];
        const WALLDIRS: [*const std::ffi::c_char; 7] = [
            c"all".as_ptr(),
            c"random".as_ptr(),
            c"north".as_ptr(),
            c"west".as_ptr(),
            c"east".as_ptr(),
            c"south".as_ptr(),
            std::ptr::null(),
        ];
        // "random" is also W_ANY: create_door() wants a mask of acceptable walls.
        const WALLDIRS2I: [i32; 6] = [W_ANY, W_ANY, W_NORTH, W_WEST, W_EAST, W_SOUTH];
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            let (door_state, x, y);
            if argument_count == 3 {
                door_state = DOORSTATES2I[ffi::luaL_checkoption(
                    state,
                    1,
                    c"random".as_ptr(),
                    DOORSTATES.as_ptr(),
                ) as usize];
                x = ffi::luaL_checkinteger(state, 2) as i16;
                y = ffi::luaL_checkinteger(state, 3) as i16;
            } else {
                check_param_table(state);
                (x, y) = table_position(state);
                door_state =
                    DOORSTATES2I[table_option(state, c"state", c"random", &DOORSTATES) as usize];
            }
            let game = game(state);
            const RNDDOOR: [i32; 5] = [D_NODOOR, D_BROKEN, D_ISOPEN, D_CLOSED, D_LOCKED];
            let door_flags = if door_state == -1 {
                RNDDOOR[game.rng.below(RNDDOOR.len() as i32) as usize]
            } else {
                door_state
            };
            if x == -1 && y == -1 {
                let secret = door_flags == D_SECRET;
                let position = table_int(state, c"pos", -1);
                let wall = WALLDIRS2I[table_option(state, c"wall", c"all", &WALLDIRS) as usize];
                let game = self::game(state);
                let room =
                    script_current_room(game).expect("des.door() without a position needs a room");
                create_door(game, secret, door_state, position, wall, room);
            } else {
                let room = script_current_room(game);
                let (x, y) = location_coord(game, ANY_LOC, room, ScriptCoord::pack(x, y));
                if !crate::dungeon::teleport::is_on_map(x, y) {
                    return raise_error(state, "door coord not ok");
                }
                selection_set_door(game, x, y, door_flags);
            }
        }
        0
    })
}

/// C: sp_lev.c:create_door()
fn create_door(
    game: &mut Game,
    secret: bool,
    mut mask: i32,
    position: i16,
    wall: i32,
    broom: crate::dungeon::level::RoomRef,
) {
    if mask == -1 {
        // Is it a locked door, closed, or a doorway?
        if !secret {
            if game.rng.below(3) == 0 {
                mask = if game.rng.below(5) == 0 {
                    D_ISOPEN
                } else if game.rng.below(6) == 0 {
                    D_LOCKED
                } else {
                    D_CLOSED
                };
                if mask != D_ISOPEN && game.rng.below(25) == 0 {
                    mask |= D_TRAPPED;
                }
            } else {
                mask = D_NODOOR;
            }
        } else {
            mask = if game.rng.below(5) == 0 {
                D_LOCKED
            } else {
                D_CLOSED
            };
            if game.rng.below(20) == 0 {
                mask |= D_TRAPPED;
            }
        }
    }
    let room = game.level.room(broom).clone();
    let obstructed = |game: &Game, x: i16, y: i16| {
        !crate::dungeon::teleport::is_on_map(x, y)
            || game
                .level
                .cell(crate::dungeon::level::Coord { x, y })
                .expect("isok")
                .terrain
                .is_obstructed()
    };
    let (mut x, mut y) = (0, 0);
    let mut placed = false;
    for _ in 0..100 {
        // Convert wall and pos into an absolute coordinate.
        let along = |game: &mut Game, low: i16, high: i16| {
            low + if position == -1 {
                game.rng.below(i32::from(1 + high - low)) as i16
            } else {
                position
            }
        };
        match game.rng.below(4) {
            0 => {
                if wall & W_NORTH == 0 {
                    continue;
                }
                y = room.low_y - 1;
                x = along(game, room.low_x, room.high_x);
                if obstructed(game, x, y - 1) {
                    continue;
                }
            }
            1 => {
                if wall & W_SOUTH == 0 {
                    continue;
                }
                y = room.high_y + 1;
                x = along(game, room.low_x, room.high_x);
                if obstructed(game, x, y + 1) {
                    continue;
                }
            }
            2 => {
                if wall & W_WEST == 0 {
                    continue;
                }
                x = room.low_x - 1;
                y = along(game, room.low_y, room.high_y);
                if obstructed(game, x - 1, y) {
                    continue;
                }
            }
            _ => {
                if wall & W_EAST == 0 {
                    continue;
                }
                x = room.high_x + 1;
                y = along(game, room.low_y, room.high_y);
                if obstructed(game, x + 1, y) {
                    continue;
                }
            }
        }
        if game.level.door_ok(crate::dungeon::level::Coord { x, y }) {
            placed = true;
            break;
        }
    }
    if !placed {
        // C reports this with impossible().
        return;
    }
    let terrain = if secret {
        Terrain::SecretDoor
    } else {
        Terrain::Door
    };
    if !game.set_terrain_if_allowed(x, y, terrain as i8) {
        return;
    }
    // C's levl[][].doormask is a 5-bit field, which drops D_SECRET from a
    // "secret" door's mask; finding the door closes it.
    game.level
        .cell_mut(crate::dungeon::level::Coord { x, y })
        .expect("set above")
        .door_flags = (mask & 0x1f) as u8;
}

/// C: sp_lev.c:sel_set_door()
fn selection_set_door(game: &mut Game, x: i16, y: i16, mut door_flags: i32) {
    let position = crate::dungeon::level::Coord { x, y };
    let cell = game.level.cell_mut(position).expect("isok");
    if !matches!(cell.terrain, Terrain::Door | Terrain::SecretDoor) {
        cell.terrain = if door_flags & D_SECRET != 0 {
            Terrain::SecretDoor
        } else {
            Terrain::Door
        };
    }
    if door_flags & D_SECRET != 0 {
        door_flags &= !D_SECRET;
        if door_flags < D_CLOSED {
            door_flags = D_CLOSED;
        }
    }
    set_door_orientation(game, x, y);
    game.level.cell_mut(position).expect("isok").door_flags = door_flags as u8;
}

/// Makes a door horizontal if a wall or door is beside it.
/// C: sp_lev.c:set_door_orientation()
pub(crate) fn set_door_orientation(game: &mut Game, x: i16, y: i16) {
    let terrain = |x: i16, y: i16| {
        crate::dungeon::teleport::is_on_map(x, y).then(|| {
            game.level
                .cell(crate::dungeon::level::Coord { x, y })
                .expect("isok")
                .terrain
        })
    };
    let is_wall_like = |x, y| {
        terrain(x, y)
            .is_some_and(|t| t.is_wall() || matches!(t, Terrain::Door | Terrain::SecretDoor))
    };
    let (mut wall_left, mut wall_right, mut wall_up, mut wall_down) = (
        is_wall_like(x - 1, y),
        is_wall_like(x + 1, y),
        is_wall_like(x, y - 1),
        is_wall_like(x, y + 1),
    );
    if !wall_left && !wall_right && !wall_up && !wall_down {
        // Out of bounds is an implicit wall.
        let door_join =
            |x, y| terrain(x, y).is_none_or(|t| t.is_obstructed() || t == Terrain::IronBars);
        (wall_left, wall_right, wall_up, wall_down) = (
            door_join(x - 1, y),
            door_join(x + 1, y),
            door_join(x, y - 1),
            door_join(x, y + 1),
        );
    }
    game.level
        .cell_mut(crate::dungeon::level::Coord { x, y })
        .expect("isok")
        .horizontal = (wall_left || wall_right) && !(wall_up && wall_down);
}

/// Flags for what inventory a monster gets.
/// C: has_invent
const NO_INVENT: u8 = 0;
const CUSTOM_INVENT: u8 = 0x01;
const DEFAULT_INVENT: u8 = 0x02;
/// C: AM_SPLEV_*, M_AP_*
const AM_SPLEV_RANDOM: i32 = 0x80;
const APPEARANCE_FURNITURE: u8 = 1;
const APPEARANCE_OBJECT: u8 = 2;
const APPEARANCE_MONSTER: u8 = 3;
const BOOL_RANDOM: i32 = -1;

/// A monster a level script asks for.
/// C: monster
struct ScriptMonster {
    id: i16,
    class: i32,
    coord: ScriptCoord,
    peaceful: i32,
    asleep: i32,
    female: i32,
    name: Option<String>,
    /// C: appear
    appearance_type: u8,
    /// C: appear_as
    appearance: Option<String>,
    /// C: sp_amask
    alignment_mask: i32,
    /// C: invis
    invisible: bool,
    cancelled: bool,
    revived: bool,
    avenge: bool,
    fleeing: i16,
    blinded: i16,
    paralyzed: i16,
    stunned: bool,
    confused: bool,
    waiting: bool,
    /// C: m_lev_adj
    level_adjustment: i16,
    /// C: has_invent
    inventory_flags: u8,
    /// C: mm_flags
    creation_flags: u32,
}

/// The monster type a script names, with its gender: the species' own, or
/// the name's, or random.
/// C: sp_lev.c:find_montype()
fn find_monster_type(game: &mut Game, s: &str) -> (i16, i32) {
    const MALE: i32 = 0;
    const FEMALE: i32 = 1;
    const NEUTRAL: i32 = 2;
    let mut gender = NEUTRAL;
    let (i, _) = crate::monster::monster_type::name_to_monster_plus(s, Some(&mut gender));
    if (LOW_PM..NUMMONS).contains(&i) {
        let data = &game.monster_types[i as usize];
        let gender = if data.is_male() || data.is_female() {
            if data.is_female() { FEMALE } else { MALE }
        } else if gender == FEMALE {
            FEMALE
        } else if gender == MALE {
            MALE
        } else {
            game.rng.below(2)
        };
        return (i, gender);
    }
    (crate::tables::ids::NON_PM, NEUTRAL)
}

/// C: sp_lev.c:lspo_monster()
/// C: sp_lev.c:get_table_monclass()
/// C: sp_lev.c:get_table_montype()
/// C: sp_lev.c:spo_end_moninvent()
unsafe extern "C" fn des_monster(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        const NEUTRAL: i32 = 2;
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            let mut m = ScriptMonster {
                id: crate::tables::ids::NON_PM,
                class: -1,
                coord: ScriptCoord::Random(0),
                peaceful: -1,
                asleep: -1,
                female: 0,
                name: None,
                appearance_type: 0,
                appearance: None,
                alignment_mask: AM_SPLEV_RANDOM,
                invisible: false,
                cancelled: false,
                revived: false,
                avenge: false,
                fleeing: 0,
                blinded: 0,
                paralyzed: 0,
                stunned: false,
                confused: false,
                waiting: false,
                level_adjustment: 0,
                inventory_flags: DEFAULT_INVENT,
                creation_flags: NO_MM_FLAGS,
            };
            let (mut monster_x, mut monster_y) = (-1, -1);
            let game = game(state);
            let mut by_string = |m: &mut ScriptMonster, given: &[u8]| {
                if given.len() == 1 {
                    m.class = i32::from(given[0]);
                    m.id = crate::tables::ids::NON_PM;
                } else {
                    m.class = -1;
                    let (id, gender) = find_monster_type(game, &String::from_utf8_lossy(given));
                    m.id = id;
                    // find_montype() picked a gender for every known species.
                    m.female = if gender == NEUTRAL {
                        game.rng.below(2)
                    } else {
                        gender
                    };
                }
            };
            let checkstring = |index| {
                CStr::from_ptr(ffi::luaL_checklstring(state, index, std::ptr::null_mut()))
                    .to_bytes()
                    .to_vec()
            };
            if argument_count == 1 && ffi::lua_type(state, 1) == LUA_TSTRING {
                by_string(&mut m, &checkstring(1));
            } else if argument_count == 2
                && ffi::lua_type(state, 1) == LUA_TSTRING
                && ffi::lua_type(state, 2) == LUA_TTABLE
            {
                let given = checkstring(1);
                (monster_x, monster_y) = table_coord_at(state, 2).unwrap_or((monster_x, monster_y));
                by_string(&mut m, &given);
            } else if argument_count == 3 {
                let given = checkstring(1);
                monster_x = ffi::luaL_checkinteger(state, 2) as i16;
                monster_y = ffi::luaL_checkinteger(state, 3) as i16;
                by_string(&mut m, &given);
            } else {
                check_param_table(state);
                m.peaceful = table_boolean_opt(state, c"peaceful", BOOL_RANDOM);
                m.asleep = table_boolean_opt(state, c"asleep", BOOL_RANDOM);
                m.name = table_string_opt(state, c"name")
                    .map(|name| String::from_utf8_lossy(&name).into_owned());
                m.alignment_mask = table_align(state);
                m.female = table_boolean_opt(state, c"female", BOOL_RANDOM);
                m.invisible = table_boolean(state, c"invisible", false);
                m.cancelled = table_boolean(state, c"cancelled", false);
                m.revived = table_boolean(state, c"revived", false);
                m.avenge = table_boolean(state, c"avenge", false);
                m.fleeing = table_int(state, c"fleeing", 0);
                m.blinded = table_int(state, c"blinded", 0);
                m.paralyzed = table_int(state, c"paralyzed", 0);
                m.stunned = table_boolean(state, c"stunned", false);
                m.confused = table_boolean(state, c"confused", false);
                m.waiting = table_boolean(state, c"waiting", false);
                m.level_adjustment = table_int(state, c"m_lev_adj", 0);
                let keep_default_invent = table_boolean_opt(state, c"keep_default_invent", -1);
                use crate::tables::ids::{
                    MM_ADJACENTOK, MM_IGNOREWATER, MM_NOCOUNTBIRTH, MM_NOGRP, MM_NOTAIL,
                };
                if !table_boolean(state, c"tail", true) {
                    m.creation_flags |= MM_NOTAIL;
                }
                if !table_boolean(state, c"group", true) {
                    m.creation_flags |= MM_NOGRP;
                }
                if table_boolean(state, c"adjacentok", false) {
                    m.creation_flags |= MM_ADJACENTOK;
                }
                if table_boolean(state, c"ignorewater", false) {
                    m.creation_flags |= MM_IGNOREWATER;
                }
                if !table_boolean(state, c"countbirth", true) {
                    m.creation_flags |= MM_NOCOUNTBIRTH;
                }
                if let Some(appear_as) = table_string_opt(state, c"appear_as") {
                    m.appearance_type = match appear_as.get(..4) {
                        Some(b"obj:") => APPEARANCE_OBJECT,
                        Some(b"mon:") => APPEARANCE_MONSTER,
                        Some(b"ter:") => APPEARANCE_FURNITURE,
                        _ => return raise_error(state, "Unknown appear_as type"),
                    };
                    m.appearance = Some(String::from_utf8_lossy(&appear_as[4..]).into_owned());
                }
                (monster_x, monster_y) = table_position(state);
                let mut gender = NEUTRAL;
                if let Some(id) = table_string_opt(state, c"id") {
                    let game = self::game(state);
                    (m.id, gender) = find_monster_type(game, &String::from_utf8_lossy(&id));
                    if m.id == crate::tables::ids::NON_PM {
                        return raise_error(state, "Unknown monster id");
                    }
                }
                if gender != NEUTRAL {
                    let data = &self::game(state).monster_types[m.id as usize];
                    if m.female == BOOL_RANDOM || data.is_female() || data.is_male() {
                        m.female = gender;
                    }
                }
                if m.female == BOOL_RANDOM {
                    m.female = 0;
                }
                m.class = match table_string_opt(state, c"class") {
                    Some(class) if class.len() == 1 => i32::from(class[0]),
                    _ => -1,
                };
                ffi::lua_getfield(state, 1, c"inventory".as_ptr());
                if ffi::lua_type(state, -1) != super::LUA_TNIL {
                    // Most monsters given an inventory lose their default.
                    m.inventory_flags = CUSTOM_INVENT;
                    if keep_default_invent == 1 {
                        m.inventory_flags |= DEFAULT_INVENT;
                    }
                } else if keep_default_invent == 0 {
                    m.inventory_flags = NO_INVENT;
                }
            }
            m.coord = ScriptCoord::from_script(monster_x, monster_y);
            let game = self::game(state);
            if m.id != crate::tables::ids::NON_PM && m.class == -1 {
                let symbol = game.monster_types[m.id as usize].symbol;
                m.class = i32::from(crate::tables::DEF_MONSYMS[symbol as usize].symbol as u8);
            }
            let room = script_current_room(game);
            if let Err(message) = create_monster(game, &m, room) {
                return raise_error(state, message);
            }
            if m.inventory_flags & CUSTOM_INVENT != 0 && ffi::lua_type(state, -1) == LUA_TFUNCTION {
                if super::protected_call(state, 0, 0) != super::LUA_OK {
                    return ffi::lua_error(state);
                }
                let game = self::game(state);
                if let Some(monster) = game.inventory_carrying_monster.take() {
                    game.monster_wear(monster, true);
                }
            }
        }
        0
    })
}

/// C: drawing.c:def_char_to_monclass()
pub(crate) fn monster_class_from_char(ch: u8) -> i8 {
    (1..crate::tables::ids::MAXMCLASSES)
        .find(|&i| crate::tables::DEF_MONSYMS[i as usize].symbol as u8 == ch)
        .unwrap_or(crate::tables::ids::MAXMCLASSES)
}

/// C: sp_lev.c:pm_to_humidity()
pub(crate) fn monster_humidity(game: &Game, monster_type: Option<i16>) -> i32 {
    let Some(monster_type) = monster_type else {
        return DRY;
    };
    let monster_type = &game.monster_types[monster_type as usize];
    let mut humidity = DRY;
    if monster_type.symbol == crate::tables::ids::S_EEL
        || monster_type.amphibious()
        || monster_type.is_swimmer()
    {
        humidity = WET;
    }
    if monster_type.is_flyer() || monster_type.is_floater() {
        humidity |= HOT | WET;
    }
    if monster_type.passes_walls() || monster_type.noncorporeal() {
        humidity |= SOLID;
    }
    if monster_type.likes_fire() {
        humidity |= HOT;
    }
    humidity
}

/// Makes the monster a level script asked for. Errors name C paths that
/// are not ported yet.
/// C: sp_lev.c:create_monster()
/// C macro: align.h:Amask2align()
/// C macro: monst.h:vampshifted()
fn create_monster(
    game: &mut Game,
    m: &ScriptMonster,
    room: Option<crate::dungeon::level::RoomRef>,
) -> Result<(), &'static str> {
    use crate::tables::ids::{G_EXTINCT, G_GONE, G_NOGEN, G_UNIQ, PM_ARCHEOLOGIST, PM_WIZARD};
    let class = if m.class >= 0 {
        monster_class_from_char(m.class as u8)
    } else {
        0
    };
    assert!(
        class != crate::tables::ids::MAXMCLASSES,
        "create_monster: unknown monster class '{}'",
        m.class as u8 as char
    );
    let altar_mask = script_alignment_mask(game, m.alignment_mask)?;
    let mut species = if class == 0 {
        None
    } else if m.id != crate::tables::ids::NON_PM {
        let vitals_flags = u16::from(game.monster_vitals[m.id as usize].flags);
        if game.monster_types[m.id as usize].generation_flags & G_UNIQ != 0
            && vitals_flags & G_EXTINCT != 0
        {
            return Ok(());
        }
        (vitals_flags & G_GONE == 0).then_some(m.id)
    } else {
        // A genocided class settles for a random monster.
        game.random_species_of_class(class, G_NOGEN)
    };
    if game.topology.in_mines(game.hero.level)
        && species.is_some_and(|species| {
            game.monster_types[species as usize].your_race(game.race.self_mask)
        })
        && matches!(
            game.race.species,
            crate::tables::ids::PM_DWARF | crate::tables::ids::PM_GNOME
        )
        && game.rng.below(3) != 0
    {
        species = None;
    }

    let (mut x, mut y);
    if species.is_some() {
        let mut humidity = monster_humidity(game, species);
        // A water-liking monster's first try is without DRY.
        (x, y) = location_coord(game, humidity | NO_LOC_WARN, room, m.coord);
        if x == -1 && y == -1 {
            humidity |= DRY;
            (x, y) = location_coord(game, humidity, room, m.coord);
        }
    } else {
        (x, y) = location_coord(game, DRY, room, m.coord);
    }
    // Try to find a close place if someone else is already there.
    if game.level.monster_at[x as usize * ROWNO + y as usize].is_some()
        && let Some(spot) =
            game.nearby_position(x, y, species.unwrap_or(crate::tables::ids::NON_PM))
    {
        (x, y) = (spot.x, spot.y);
    }
    if let Some(room) = room
        && !game
            .level
            .inside_ref(room, crate::dungeon::level::Coord { x, y })
    {
        return Ok(());
    }
    let made = if m.alignment_mask != AM_SPLEV_RANDOM {
        let alignment = match altar_mask & AM_MASK {
            0 => crate::object::artifact::A_NONE,
            4 => 1,
            mask => mask as i8 - 2,
        };
        game.make_roamer(species, alignment, x, y, m.peaceful != 0)
    } else if (PM_ARCHEOLOGIST..=PM_WIZARD).contains(&m.id) {
        game.make_player_monster(m.id, x, y, false)
    } else {
        game.make_monster(species, x, y, m.creation_flags)
    };
    let Some(monster) = made else {
        return Ok(());
    };
    if let Some(name) = &m.name {
        game.name_monster(monster, name);
    }
    if let Some(appear_as) = &m.appearance
        && !game.protected_from_shape_changers()
    {
        let target_monster = game.monsters.get(monster);
        let is_mimic = game.monster_types[target_monster.species as usize].symbol
            == crate::tables::ids::S_MIMIC;
        let shapechanger = target_monster.shapeshifter_species != crate::tables::ids::NON_PM;
        if is_mimic || (shapechanger && m.appearance_type == APPEARANCE_MONSTER) {
            match m.appearance_type {
                APPEARANCE_FURNITURE => {
                    let found = crate::tables::DEFSYMS
                        .iter()
                        .position(|d| d.explanation == Some(appear_as.as_str()));
                    // C reports an unknown feature with impossible().
                    if let Some(i) = found {
                        let target_monster = game.monsters.get_mut(monster);
                        target_monster.appearance_type = APPEARANCE_FURNITURE;
                        target_monster.appearance = i as u32;
                    }
                }
                APPEARANCE_OBJECT => {
                    let found = (0..crate::tables::ids::NUM_OBJECTS as usize)
                        .find(|&i| game.object_types.types[i].name == Some(appear_as.as_str()));
                    // C reports an unknown object with impossible().
                    if let Some(i) = found {
                        let target_monster = game.monsters.get_mut(monster);
                        target_monster.appearance_type = APPEARANCE_OBJECT;
                        target_monster.appearance = i as u32;
                        // Upstream bug UB-017 (docs/upstream-bugs.md):
                        // bug-compatible with C, whose retry to keep a mimic
                        // boulder off traps never runs.
                    }
                }
                APPEARANCE_MONSTER => {
                    // C handles Wizard clones and shapechangers; no level
                    // script asks for one.
                    return Err("a monster appearance");
                }
                _ => {}
            }
            if game.does_block(x, y) != 0 {
                game.block_point(x, y);
            }
        }
    }

    let target_monster = game.monsters.get_mut(monster);
    target_monster.female = m.female != 0;
    if m.peaceful > BOOL_RANDOM {
        target_monster.peaceful = m.peaceful != 0;
        // Changed mpeaceful again; have to reset malign.
        game.set_malign(monster);
    }
    let target_monster = game.monsters.get_mut(monster);
    if m.asleep > BOOL_RANDOM {
        target_monster.sleeping = m.asleep != 0;
    }
    if m.cancelled {
        target_monster.cancelled = true;
    }
    if m.revived {
        target_monster.revived = true;
    }
    if m.avenge {
        target_monster.deserves_retaliation = true;
    }
    if m.stunned {
        target_monster.stunned = true;
    }
    if m.confused {
        target_monster.confused = true;
    }
    if m.invisible {
        target_monster.invisible = true;
        target_monster.permanently_invisible = true;
    }
    if m.blinded != 0 {
        target_monster.can_see = false;
        target_monster.blinded_timeout = (m.blinded % 127) as u8;
    }
    if m.paralyzed != 0 {
        target_monster.can_move = false;
        target_monster.frozen_timeout = (m.paralyzed % 127) as u8;
    }
    if m.fleeing != 0 {
        target_monster.fleeing = true;
        target_monster.flee_timeout = (m.fleeing % 127) as u8;
    }
    if m.waiting {
        target_monster.strategy |= STRAT_WAITFORU;
        // A vampire made already shifted into bat, fog or wolf form shifts
        // back unless the script asked for a shape.
        let (shifter_species, data) = (target_monster.shapeshifter_species, target_monster.species);
        let shifted_vampire = target_monster.is_vampire_shapeshifter()
            && !game.monster_types[data as usize].is_vampire();
        if shifted_vampire && m.appearance_type != APPEARANCE_MONSTER {
            game.change_shape(monster, Some(shifter_species), false, false);
        }
    }
    let target_monster = game.monsters.get_mut(monster);
    if m.level_adjustment != 0 {
        target_monster.level =
            (i16::from(target_monster.level) + m.level_adjustment).clamp(0, 49) as u8;
    }
    if m.inventory_flags & DEFAULT_INVENT == 0 {
        // Quest nemeses and the like keep the Bell or artifact they need.
        game.monster_drop_special_objects(monster);
        game.discard_monster_inventory(monster, true);
    }
    if m.inventory_flags & CUSTOM_INVENT != 0 {
        game.inventory_carrying_monster = Some(monster);
    }
    Ok(())
}

/// C: AM_MASK, AM_SPLEV_CO, AM_SPLEV_NONCO
const AM_MASK: i32 = 0x07;
const AM_SPLEV_CO: i32 = 0x20;
const AM_SPLEV_NONCO: i32 = 0x40;

/// C: sp_lev.c:get_table_align()
unsafe fn table_align(state: *mut ffi::lua_State) -> i32 {
    const ALIGNS: [*const std::ffi::c_char; 8] = [
        c"noalign".as_ptr(),
        c"law".as_ptr(),
        c"neutral".as_ptr(),
        c"chaos".as_ptr(),
        c"coaligned".as_ptr(),
        c"noncoaligned".as_ptr(),
        c"random".as_ptr(),
        std::ptr::null(),
    ];
    const ALIGNS2I: [i32; 7] = [0, 4, 2, 1, AM_SPLEV_CO, AM_SPLEV_NONCO, AM_SPLEV_RANDOM];
    unsafe { ALIGNS2I[table_option(state, c"align", c"random", &ALIGNS) as usize] }
}

/// C macro: align.h:Align2amask()
pub fn alignment_to_mask(x: i8) -> i32 {
    match x {
        crate::object::artifact::A_NONE => 0,
        1 => 4,
        x => i32::from(x) + 2,
    }
}

/// C: sp_lev.c:sp_amask_to_amask()
fn script_alignment_mask(game: &mut Game, script_mask: i32) -> Result<i32, &'static str> {
    match script_mask {
        AM_SPLEV_CO => Ok(alignment_to_mask(game.hero.base_alignments[1])),
        AM_SPLEV_NONCO => {
            // Upstream bug UB-018 (docs/upstream-bugs.md): bug-compatible
            // with C, whose Align2amask() macro calls noncoalignment()
            // once for each test and once more for its result.
            let base = game.hero.base_alignments[1];
            Ok(
                if game.non_coaligned(base) == crate::object::artifact::A_NONE {
                    0
                } else if game.non_coaligned(base) == 1 {
                    4
                } else {
                    i32::from(game.non_coaligned(base)) + 2
                },
            )
        }
        AM_SPLEV_RANDOM => Ok(game.induced_align(80)),
        _ => Ok(script_mask & AM_MASK),
    }
}

/// C: sp_lev.c:lspo_altar()
unsafe extern "C" fn des_altar(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        const SHRINES: [*const std::ffi::c_char; 4] = [
            c"altar".as_ptr(),
            c"shrine".as_ptr(),
            c"sanctum".as_ptr(),
            std::ptr::null(),
        ];
        const SHRINES2I: [i32; 3] = [0, 1, 2];
        unsafe {
            check_param_table(state);
            let (x, y) = table_position(state);
            let alignment = table_align(state);
            let shrine = SHRINES2I[table_option(state, c"type", c"altar", &SHRINES) as usize];
            let game = game(state);
            let room = script_current_room(game);
            if let Err(message) = create_altar(
                game,
                ScriptCoord::from_script(x, y),
                alignment,
                shrine,
                room,
            ) {
                return raise_error(state, message);
            }
        }
        0
    })
}

/// C: sp_lev.c:create_altar()
fn create_altar(
    game: &mut Game,
    coordinate: ScriptCoord,
    script_mask: i32,
    shrine: i32,
    room: Option<crate::dungeon::level::RoomRef>,
) -> Result<(), &'static str> {
    const AM_SHRINE: u8 = 0x08;
    const AM_SANCTUM: u8 = 0x10;
    let (x, y);
    // C `croom - svr.rooms`, for the priest's shrine room.
    let mut index = None;
    let room_is_temple;
    if let Some(room) = room {
        (x, y) = free_room_location(game, room, coordinate);
        room_is_temple = game.level.room(room).kind == RoomKind::Temple;
        index = Some(usize::from(
            game.level.room_no(room) - crate::dungeon::level::ROOM_OFFSET,
        ));
    } else {
        (x, y) = location_coord(game, DRY, room, coordinate);
        let special_room = game
            .level
            .in_rooms(x, y, Some(RoomKind::Temple))
            .first()
            .copied()
            .unwrap_or(0);
        room_is_temple = special_room != 0;
        if special_room != 0 {
            index = Some(usize::from(
                special_room - crate::dungeon::level::ROOM_OFFSET,
            ));
        }
    }
    // Check for existing features.
    if !game.set_terrain_if_allowed(x, y, Terrain::Altar as i8) {
        return Ok(());
    }
    let altar_mask = script_alignment_mask(game, script_mask)?;
    let position = crate::dungeon::level::Coord { x, y };
    game.level.cell_mut(position).expect("set above").door_flags = altar_mask as u8;
    if !room_is_temple || shrine == 0 {
        return Ok(());
    }
    // A shrine or a sanctum.
    game.init_priest(index.expect("a temple room"), position, shrine > 1);
    let cell = game.level.cell_mut(position).expect("set above");
    cell.door_flags |= AM_SHRINE;
    if shrine == 2 {
        cell.door_flags |= AM_SANCTUM;
    }
    game.level.has_temple = true;
    Ok(())
}

/// C: sp_lev.c:l_get_lregion()
/// C: sp_lev.c:levregion_add()
unsafe fn add_level_region(
    state: *mut ffi::lua_State,
    region_type: i16,
    region_name: Option<String>,
) {
    unsafe {
        let [mut x1, mut y1, mut x2, mut y2] =
            table_region(state, c"region", false).expect("required");
        let excluded = table_region(state, c"exclude", true);
        let [mut d1, mut e1, mut d2, mut e2] = excluded.unwrap_or([-1; 4]);
        let region_is_level = table_boolean_opt(state, c"region_islev", 0) != 0;
        let mut exclusion_is_level = table_boolean_opt(state, c"exclude_islev", 0) != 0;
        // No exclude area: keep the -1s off the map.
        if d1 < 0 {
            exclusion_is_level = true;
        }
        let game = game(state);
        if !region_is_level {
            get_location(game, &mut x1, &mut y1, ANY_LOC, None);
            get_location(game, &mut x2, &mut y2, ANY_LOC, None);
        }
        if !exclusion_is_level {
            get_location(game, &mut d1, &mut e1, ANY_LOC, None);
            get_location(game, &mut d2, &mut e2, ANY_LOC, None);
        }
        game.level_regions
            .push(crate::level_generation::special_level::LevelRegion {
                area: [x1, y1, x2, y2],
                excluded_area: [d1, e1, d2, e2],
                kind: region_type,
                destination_name: region_name,
            });
    }
}

/// C: sp_lev.c:lspo_wallify()
unsafe extern "C" fn des_wallify(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || unsafe {
        game(state).des_coder();
        let (mut dx1, mut dy1, mut dx2, mut dy2) = (-1, -1, -1, -1);
        if ffi::lua_gettop(state) == 1 {
            // C get_table_int(): required.
            let required = |name: &CStr| {
                ffi::lua_getfield(state, 1, name.as_ptr());
                let v = ffi::luaL_checkinteger(state, -1) as i16;
                ffi::lua_settop(state, -2);
                v
            };
            (dx1, dy1, dx2, dy2) = (
                required(c"x1"),
                required(c"y1"),
                required(c"x2"),
                required(c"y2"),
            );
        }
        let game = game(state);
        let (start_x, start_y, size_x, size_y) = (
            game.map_origin_x,
            game.map_origin_y,
            game.map_width,
            game.map_height,
        );
        game.level.wallify_map(
            if dx1 < 0 { start_x - 1 } else { dx1 },
            if dy1 < 0 { start_y - 1 } else { dy1 },
            if dx2 < 0 { start_x + size_x + 1 } else { dx2 },
            if dy2 < 0 { start_y + size_y + 1 } else { dy2 },
        );
        0
    })
}

/// C: sp_lev.c:lspo_drawbridge()
/// C: dbridge.c:create_drawbridge()
unsafe extern "C" fn des_drawbridge(state: *mut ffi::lua_State) -> c_int {
    const MWDIRS: [*const std::ffi::c_char; 6] = [
        c"north".as_ptr(),
        c"south".as_ptr(),
        c"west".as_ptr(),
        c"east".as_ptr(),
        c"random".as_ptr(),
        std::ptr::null(),
    ];
    // C DB_NORTH, DB_SOUTH, DB_WEST, DB_EAST, and -1 for random.
    const MWDIRS2I: [i32; 5] = [0, 1, 3, 2, -1];
    const DBOPENS: [*const std::ffi::c_char; 4] = [
        c"open".as_ptr(),
        c"closed".as_ptr(),
        c"random".as_ptr(),
        std::ptr::null(),
    ];
    const DBOPENS2I: [i32; 3] = [1, 0, -1];
    super::guard(state, || unsafe {
        game(state).des_coder();
        check_param_table(state);
        let (script_x, script_y) = table_position(state);
        let direction = MWDIRS2I[table_option(state, c"dir", c"random", &MWDIRS) as usize];
        let mut db_open = DBOPENS2I[table_option(state, c"state", c"random", &DBOPENS) as usize];
        let game = game(state);
        let room = script_current_room(game);
        let (x, y) = location_coord(
            game,
            DRY | WET | HOT,
            room,
            ScriptCoord::pack(script_x, script_y),
        );
        // C tests the script's coordinates.
        if !crate::dungeon::teleport::is_on_map(script_x, script_y) {
            return raise_error(state, "drawbridge coord not ok");
        }
        if db_open == -1 {
            db_open = i32::from(game.rng.below(2) == 0);
        }
        // As C's `create_drawbridge()`; "random" (-1) is reported with
        // impossible() and made west.
        let lava = game
            .level
            .cell(crate::dungeon::level::Coord { x, y })
            .expect("isok")
            .terrain
            == Terrain::LavaPool;
        let (horizontal, x2, y2) = match direction {
            0 => (true, x, y - 1),
            1 => (true, x, y + 1),
            2 => (false, x + 1, y),
            _ => (false, x - 1, y),
        };
        let wall = game
            .level
            .cell(crate::dungeon::level::Coord { x: x2, y: y2 })
            .expect("on the map")
            .terrain;
        if wall != Terrain::Stone && wall <= Terrain::DrawbridgeWall {
            let (a, b) = (
                crate::dungeon::level::Coord { x, y },
                crate::dungeon::level::Coord { x: x2, y: y2 },
            );
            if db_open != 0 {
                game.level.cell_mut(a).expect("isok").terrain = Terrain::DrawbridgeDown;
                let c = game.level.cell_mut(b).expect("on the map");
                c.terrain = Terrain::Door;
                c.door_flags = D_NODOOR as u8;
            } else {
                game.level.cell_mut(a).expect("isok").terrain = Terrain::DrawbridgeUp;
                let c = game.level.cell_mut(b).expect("on the map");
                c.terrain = Terrain::DrawbridgeWall;
                // Drawbridges are non-diggable.
                c.door_flags = crate::dungeon::level::W_NONDIGGABLE;
            }
            game.level.cell_mut(a).expect("isok").horizontal = !horizontal;
            game.level.cell_mut(b).expect("on the map").horizontal = horizontal;
            let cell = game.level.cell_mut(a).expect("isok");
            cell.door_flags = direction as u8;
            if lava {
                // C DB_LAVA
                cell.door_flags |= 4;
            }
        }
        // C reports a failure with impossible().
        game.des_coder().script_set_locations[crate::dungeon::level::cell_index(x, y)] = true;
        0
    })
}

/// C: sp_lev.c:lspo_gold()
unsafe extern "C" fn des_gold(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || unsafe {
        game(state).des_coder();
        let argument_count = ffi::lua_gettop(state);
        let (amount, x, y);
        if argument_count == 3 {
            amount = ffi::luaL_checkinteger(state, 1);
            x = ffi::luaL_checkinteger(state, 2) as i16;
            y = ffi::luaL_checkinteger(state, 3) as i16;
        } else if argument_count == 2 && ffi::lua_type(state, 2) == LUA_TTABLE {
            amount = ffi::luaL_checkinteger(state, 1);
            (x, y) = table_coord_at(state, 2).unwrap_or((0, 0));
        } else if argument_count == 0
            || (argument_count == 1 && ffi::lua_type(state, 1) == LUA_TTABLE)
        {
            check_param_table(state);
            amount = i64::from(table_int(state, c"amount", -1));
            (x, y) = table_position(state);
        } else {
            return raise_error(state, "Wrong parameters");
        }
        let game = game(state);
        let room = script_current_room(game);
        let (x, y) = location_coord(game, DRY, room, ScriptCoord::from_script(x, y));
        let amount = if amount < 0 {
            i64::from(game.rng.roll(200))
        } else {
            amount
        };
        game.make_gold(amount, x, y);
        0
    })
}

/// C: sp_lev.c:lspo_levregion()
unsafe extern "C" fn des_level_region(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        const REGIONTYPES: [*const std::ffi::c_char; 8] = [
            c"stair-down".as_ptr(),
            c"stair-up".as_ptr(),
            c"portal".as_ptr(),
            c"branch".as_ptr(),
            c"teleport".as_ptr(),
            c"teleport-up".as_ptr(),
            c"teleport-down".as_ptr(),
            std::ptr::null(),
        ];
        unsafe {
            game(state).des_coder();
            check_param_table(state);
            // The LR_* values are the option indices.
            let region_type = table_option(state, c"type", c"stair-down", &REGIONTYPES);
            let region_name =
                table_string_opt(state, c"name").map(|n| String::from_utf8_lossy(&n).into_owned());
            add_level_region(state, region_type, region_name);
        }
        0
    })
}

/// C: sp_lev.c:lspo_teleport_region()
unsafe extern "C" fn des_teleport_region(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        use crate::level_generation::special_level::{LR_DOWNTELE, LR_TELE, LR_UPTELE};
        const TELEDIRS: [*const std::ffi::c_char; 4] = [
            c"both".as_ptr(),
            c"down".as_ptr(),
            c"up".as_ptr(),
            std::ptr::null(),
        ];
        const TELEDIRS2I: [i16; 3] = [LR_TELE, LR_DOWNTELE, LR_UPTELE];
        unsafe {
            game(state).des_coder();
            check_param_table(state);
            let region_type = TELEDIRS2I[table_option(state, c"dir", c"both", &TELEDIRS) as usize];
            add_level_region(state, region_type, None);
        }
        0
    })
}

/// Sets wall property `prop` at (`x`, `y`) if it is a wall, a tree or
/// iron bars.
/// C: sp_lev.c:sel_set_wall_property()
fn selection_set_wall_property(game: &mut Game, x: i16, y: i16, prop: u8) {
    let cell = game
        .level
        .cell_mut(crate::dungeon::level::Coord { x, y })
        .expect("isok");
    if cell.terrain <= Terrain::DrawbridgeWall
        || cell.terrain == Terrain::Tree
        || cell.terrain == Terrain::IronBars
    {
        cell.door_flags |= prop;
    }
}

/// C: sp_lev.c:set_wallprop_in_selection()
unsafe fn set_wall_property_in_selection(state: *mut ffi::lua_State, prop: u8) -> c_int {
    unsafe {
        let argument_count = ffi::lua_gettop(state);
        game(state).des_coder();
        let chosen = if argument_count == 1 {
            let slot = super::selection::check(state, -1);
            game(state).lua_selection_slots[slot]
                .as_mut()
                .expect("a live selection")
                .iterate()
        } else if argument_count == 0 {
            let mut chosen = super::selection::Selection::default();
            chosen.clear(true);
            chosen.iterate()
        } else {
            Vec::new()
        };
        let game = game(state);
        for (x, y) in chosen {
            selection_set_wall_property(game, x, y, prop);
        }
    }
    0
}

/// Sets a wall property (undiggable or not passable) in a rectangle,
/// by default the map being placed with a border of one.
/// C: sp_lev.c:lspo_wall_property()
/// C: sp_lev.c:get_table_coords_or_region()
unsafe extern "C" fn des_wall_property(state: *mut ffi::lua_State) -> c_int {
    const WPROPS: [*const std::ffi::c_char; 3] = [
        c"nondiggable".as_ptr(),
        c"nonpasswall".as_ptr(),
        std::ptr::null(),
    ];
    const WPROP2I: [u8; 2] = [
        crate::dungeon::level::W_NONDIGGABLE,
        crate::dungeon::level::W_NONPASSWALL,
    ];
    super::guard(state, || unsafe {
        game(state).des_coder();
        check_param_table(state);
        let (mut dx1, mut dy1, mut dx2, mut dy2) = (
            table_int(state, c"x1", -1),
            table_int(state, c"y1", -1),
            table_int(state, c"x2", -1),
            table_int(state, c"y2", -1),
        );
        if (dx1, dy1, dx2, dy2) == (-1, -1, -1, -1) {
            [dx1, dy1, dx2, dy2] = table_region(state, c"region", false).expect("required");
        }
        let wall_property =
            WPROP2I[table_option(state, c"property", c"nondiggable", &WPROPS) as usize];
        let game = game(state);
        if dx1 == -1 {
            dx1 = game.map_origin_x - 1;
        }
        if dy1 == -1 {
            dy1 = game.map_origin_y - 1;
        }
        if dx2 == -1 {
            dx2 = game.map_origin_x + game.map_width + 1;
        }
        if dy2 == -1 {
            dy2 = game.map_origin_y + game.map_height + 1;
        }
        get_location(game, &mut dx1, &mut dy1, ANY_LOC, None);
        get_location(game, &mut dx2, &mut dy2, ANY_LOC, None);
        set_wall_property(game, dx1, dy1, dx2, dy2, wall_property);
        0
    })
}

/// C: sp_lev.c:set_wall_property()
fn set_wall_property(game: &mut Game, x1: i16, y1: i16, x2: i16, y2: i16, prop: u8) {
    let (x1, x2) = (x1.max(1), x2.min(crate::dungeon::level::COLNO as i16 - 1));
    let (y1, y2) = (y1.max(0), y2.min(crate::dungeon::level::ROWNO as i16 - 1));
    for y in y1..=y2 {
        for x in x1..=x2 {
            selection_set_wall_property(game, x, y, prop);
        }
    }
}

/// Joins two rooms' doors by a corridor, or with no source room makes the
/// level's random corridors.
/// C: sp_lev.c:lspo_corridor()
unsafe extern "C" fn des_corridor(state: *mut ffi::lua_State) -> c_int {
    const WALLDIRS: [*const std::ffi::c_char; 7] = [
        c"all".as_ptr(),
        c"random".as_ptr(),
        c"north".as_ptr(),
        c"west".as_ptr(),
        c"east".as_ptr(),
        c"south".as_ptr(),
        std::ptr::null(),
    ];
    const WALLDIRS2I: [i32; 6] = [W_ANY, W_RANDOM, W_NORTH, W_WEST, W_EAST, W_SOUTH];
    super::guard(state, || unsafe {
        game(state).des_coder();
        check_param_table(state);
        // C get_table_int(): required.
        let required = |name: &CStr| {
            ffi::lua_getfield(state, 1, name.as_ptr());
            let v = ffi::luaL_checkinteger(state, -1) as i32;
            ffi::lua_settop(state, -2);
            v
        };
        let source_room = required(c"srcroom");
        let source_door = required(c"srcdoor");
        let source_wall = WALLDIRS2I[table_option(state, c"srcwall", c"all", &WALLDIRS) as usize];
        let destination_room = required(c"destroom");
        let destination_door = required(c"destdoor");
        let destination_wall =
            WALLDIRS2I[table_option(state, c"destwall", c"all", &WALLDIRS) as usize];
        create_corridor(
            game(state),
            (source_room, source_door, source_wall),
            (destination_room, destination_door, destination_wall),
        );
        0
    })
}

/// Digs a corridor from the `door`th door in `wall` of room `room` of the
/// source to that of the destination; each is (room, door, wall).
/// C: sp_lev.c:create_corridor()
fn create_corridor(game: &mut Game, source: (i32, i32, i32), destination: (i32, i32, i32)) {
    if source.0 == -1 {
        game.make_level_corridors();
        return;
    }
    // C reports a random wall with impossible().
    if [W_ANY, W_RANDOM].contains(&source.2) || [W_ANY, W_RANDOM].contains(&destination.2) {
        return;
    }
    let Some(mut org) = search_door(game, source.0 as usize, source.2, source.1) else {
        return;
    };
    if destination.0 == -1 {
        return;
    }
    let Some(mut corridor_end) =
        search_door(game, destination.0 as usize, destination.2, destination.1)
    else {
        return;
    };
    // Just outside each door.
    let step = |c: &mut crate::dungeon::level::Coord, wall: i32| match wall {
        W_NORTH => c.y -= 1,
        W_SOUTH => c.y += 1,
        W_WEST => c.x -= 1,
        W_EAST => c.x += 1,
        _ => {}
    };
    step(&mut org, source.2);
    step(&mut corridor_end, destination.2);
    let mut level = std::mem::take(&mut game.level);
    let mut rng = std::mem::replace(&mut game.rng, crate::rng::GameRng::new(0, 0));
    level.dig_corridor(
        org,
        corridor_end,
        false,
        Terrain::Corridor,
        Terrain::Stone,
        &mut rng,
        game,
    );
    game.level = level;
    game.rng = rng;
}

/// The `count`th door (from 0) in wall `wall` of room `room`.
/// C: sp_lev.c:search_door()
fn search_door(
    game: &Game,
    room: usize,
    wall: i32,
    mut count: i32,
) -> Option<crate::dungeon::level::Coord> {
    let r = &game.level.rooms[room];
    let (dx, dy, mut xx, mut yy) = match wall {
        W_SOUTH => (1, 0, r.low_x, r.high_y + 1),
        W_NORTH => (1, 0, r.low_x, r.low_y - 1),
        W_EAST => (0, 1, r.high_x + 1, r.low_y),
        W_WEST => (0, 1, r.low_x - 1, r.low_y),
        _ => panic!("search_door: Bad wall!"),
    };
    while xx <= r.high_x + 1 && yy <= r.high_y + 1 {
        let t = game
            .level
            .cell(crate::dungeon::level::Coord { x: xx, y: yy })
            .expect("by the room")
            .terrain;
        if t == Terrain::Door || t == Terrain::SecretDoor {
            if count <= 0 {
                return Some(crate::dungeon::level::Coord { x: xx, y: yy });
            }
            count -= 1;
        }
        xx += dx;
        yy += dy;
    }
    None
}

/// Makes a grave, with an epitaph if given or a random one.
/// C: sp_lev.c:lspo_grave()
unsafe extern "C" fn des_grave(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || unsafe {
        let argument_count = ffi::lua_gettop(state);
        game(state).des_coder();
        let (x, y, text);
        if argument_count == 3 {
            x = ffi::luaL_checkinteger(state, 1) as i16;
            y = ffi::luaL_checkinteger(state, 2) as i16;
            text = Some(
                CStr::from_ptr(ffi::luaL_checklstring(state, 3, std::ptr::null_mut()))
                    .to_string_lossy()
                    .into_owned(),
            );
        } else {
            check_param_table(state);
            (x, y) = table_position(state);
            text =
                table_string_opt(state, c"text").map(|t| String::from_utf8_lossy(&t).into_owned());
        }
        let game = game(state);
        let room = script_current_room(game);
        let (x, y) = location_coord(game, DRY, room, ScriptCoord::from_script(x, y));
        if crate::dungeon::teleport::is_on_map(x, y)
            && game
                .trap_at(crate::dungeon::level::Coord { x, y })
                .is_none()
        {
            game.level
                .cell_mut(crate::dungeon::level::Coord { x, y })
                .expect("isok")
                .terrain = Terrain::Grave;
            game.make_grave(x, y, text.as_deref());
        }
        0
    })
}

/// Kelp, gold and gems as `mineralize()` places them, with its chances
/// given or C's defaults (-1).
/// C: sp_lev.c:lspo_mineralize()
unsafe extern "C" fn des_mineralize(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || unsafe {
        game(state).des_coder();
        check_param_table(state);
        let gem_prob = table_int(state, c"gem_prob", -1);
        let gold_prob = table_int(state, c"gold_prob", -1);
        let kelp_moat = table_int(state, c"kelp_moat", -1);
        let kelp_pool = table_int(state, c"kelp_pool", -1);
        game(state).mineralize(
            i32::from(kelp_pool),
            i32::from(kelp_moat),
            i32::from(gold_prob),
            i32::from(gem_prob),
            true,
        );
        0
    })
}

/// C: sp_lev.c:lspo_non_diggable()
unsafe extern "C" fn des_non_diggable(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || unsafe {
        set_wall_property_in_selection(state, crate::dungeon::level::W_NONDIGGABLE)
    })
}

/// C: sp_lev.c:lspo_non_passwall()
unsafe extern "C" fn des_non_passwall(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || unsafe {
        set_wall_property_in_selection(state, crate::dungeon::level::W_NONPASSWALL)
    })
}

/// Adds a line to the message shown on arriving on the level.
/// C: sp_lev.c:lspo_message()
unsafe extern "C" fn des_message(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            if ffi::lua_gettop(state) < 1 {
                return raise_error(state, "Wrong parameters");
            }
            game(state).des_coder();
            let msg = CStr::from_ptr(ffi::luaL_checklstring(state, 1, std::ptr::null_mut()))
                .to_string_lossy()
                .into_owned();
            let game = game(state);
            match &mut game.level_message {
                Some(text) => {
                    text.push('\n');
                    text.push_str(&msg);
                }
                None => game.level_message = Some(msg),
            }
        }
        0
    })
}

/// C: sp_lev.c:lspo_mazewalk()
/// C: sp_lev.c:random_wdir()
unsafe extern "C" fn des_maze_walk(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        const MWDIRS: [*const std::ffi::c_char; 6] = [
            c"north".as_ptr(),
            c"south".as_ptr(),
            c"east".as_ptr(),
            c"west".as_ptr(),
            c"random".as_ptr(),
            std::ptr::null(),
        ];
        const MWDIRS2I: [i32; 5] = [W_NORTH, W_SOUTH, W_EAST, W_WEST, -1];
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            game(state).des_coder();
            let (script_x, script_y, mut feature_kind, already_stocked, mut direction);
            if argument_count == 3 {
                script_x = ffi::luaL_checkinteger(state, 1) as i16;
                script_y = ffi::luaL_checkinteger(state, 2) as i16;
                direction = MWDIRS2I
                    [ffi::luaL_checkoption(state, 3, c"random".as_ptr(), MWDIRS.as_ptr()) as usize];
                (feature_kind, already_stocked) = (Terrain::Room as i8, true);
            } else {
                check_param_table(state);
                (script_x, script_y) = table_position(state);
                feature_kind = table_map_char_opt(state, c"typ", Terrain::Room as i8);
                already_stocked = table_boolean_opt(state, c"stocked", 1) != 0;
                direction = MWDIRS2I[table_option(state, c"dir", c"random", &MWDIRS) as usize];
            }
            let game = game(state);
            let room = script_current_room(game);
            let (mut x, mut y) =
                location_coord(game, ANY_LOC, room, ScriptCoord::pack(script_x, script_y));
            if !crate::dungeon::teleport::is_on_map(x, y) {
                return raise_error(state, "mazewalk coord not ok");
            }
            if feature_kind < 1 {
                feature_kind = if game.level.corridor_maze {
                    Terrain::Corridor
                } else {
                    Terrain::Room
                } as i8;
            }
            let feature_kind = u8::try_from(feature_kind)
                .ok()
                .and_then(Terrain::from_c)
                .expect("a map character");
            if direction == -1 {
                direction = [W_NORTH, W_SOUTH, W_EAST, W_WEST][game.rng.below(4) as usize];
            }
            match direction {
                W_NORTH => y -= 1,
                W_SOUTH => y += 1,
                W_EAST => x += 1,
                _ => x -= 1,
            }
            let set = |game: &mut Game, x: i16, y: i16| {
                let cell = game
                    .level
                    .cell_mut(crate::dungeon::level::Coord { x, y })
                    .expect("on the map");
                cell.terrain = feature_kind;
                cell.door_flags = 0;
            };
            if game
                .level
                .cell(crate::dungeon::level::Coord { x, y })
                .expect("on the map")
                .terrain
                != Terrain::Door
            {
                set(game, x, y);
            }
            // walkfrom() needs odd coordinates, given the direction.
            if x % 2 == 0 {
                x += if direction == W_EAST { 1 } else { -1 };
                set(game, x, y);
            }
            if y % 2 == 0 {
                y += if direction == W_SOUTH { 1 } else { -1 };
            }
            game.walk_from(x, y, Some(feature_kind));
            if already_stocked {
                game.fill_empty_maze();
            }
        }
        0
    })
}

/// C: sp_lev.c:lspo_level_init()
/// C: sp_lev.c:splev_initlev()
unsafe extern "C" fn des_level_init(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        const INITSTYLES: [*const std::ffi::c_char; 7] = [
            c"solidfill".as_ptr(),
            c"mazegrid".as_ptr(),
            c"maze".as_ptr(),
            c"rogue".as_ptr(),
            c"mines".as_ptr(),
            c"swamp".as_ptr(),
            std::ptr::null(),
        ];
        const BOOL_RANDOM: i32 = -1;
        unsafe {
            game(state).des_coder();
            check_param_table(state);
            let style = table_option(state, c"style", c"solidfill", &INITSTYLES);
            let foreground_char = table_map_char_opt(state, c"fg", Terrain::Room as i8);
            let mut background_char = table_map_char_opt(state, c"bg", INVALID_TYPE);
            let smoothed = table_boolean_opt(state, c"smoothed", 0) != 0;
            let joined = table_boolean_opt(state, c"joined", 0) != 0;
            let mut lit = table_boolean_opt(state, c"lit", BOOL_RANDOM);
            let walled = table_boolean_opt(state, c"walled", 0) != 0;
            let filling = table_map_char_opt(state, c"filling", foreground_char);
            let corridor_width = i32::from(table_int(state, c"corrwid", -1));
            let wall_thickness = i32::from(table_int(state, c"wallthick", -1));
            let remove_dead_ends = table_boolean_opt(state, c"deadends", 1) == 0;
            let game = game(state);
            let coder = game.des_coder();
            coder.init_present = true;
            coder.level_is_joined = joined;
            if background_char == INVALID_TYPE {
                background_char = if style == 5 {
                    Terrain::Moat
                } else {
                    Terrain::Stone
                } as i8;
            }
            let terrain = |t: i8| u8::try_from(t).ok().and_then(Terrain::from_c);
            match style {
                0 => {
                    if lit == BOOL_RANDOM {
                        lit = game.rng.below(2);
                    }
                    game.fill_solid(filling, lit as i8);
                }
                1 => {
                    let (x2, y2) = (game.maze_max_x, game.maze_max_y);
                    game.fill_maze_grid(
                        2,
                        0,
                        x2,
                        y2,
                        terrain(background_char).expect("a map character"),
                    );
                }
                2 => game.create_maze(corridor_width, wall_thickness, remove_dead_ends),
                3 => {
                    return raise_error(
                        state,
                        "the Rogue level (makeroguerooms()) is not ported yet",
                    );
                }
                4 => {
                    if lit == BOOL_RANDOM {
                        lit = game.rng.below(2);
                    }
                    if filling > -1 {
                        game.fill_solid(filling, 0);
                    }
                    let ice_pools = game.des_coder().iced_pools;
                    game.make_cave_map(&crate::level_generation::cave_generation::LevelInit {
                        foreground: terrain(foreground_char).expect("a map character"),
                        background: terrain(background_char).expect("a map character"),
                        smoothed,
                        joined,
                        lit: lit as i16,
                        walled,
                        iced_pools: ice_pools,
                    });
                }
                _ => {
                    if lit == BOOL_RANDOM {
                        lit = game.rng.below(2);
                    }
                    game.fill_swamp(foreground_char, background_char, lit as i8);
                }
            }
        }
        0
    })
}

/// C: sp_lev.c:lspo_level_flags()
unsafe extern "C" fn des_level_flags(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            let game = game(state);
            game.des_coder();
            if argument_count < 1 {
                return raise_error(state, "expected string params");
            }
            for i in 1..=argument_count {
                let s = CStr::from_ptr(ffi::luaL_checklstring(state, i, std::ptr::null_mut()));
                let s = s.to_bytes();
                let is = |w: &[u8]| crate::support::util::compare_ignore_case(s, w) == 0;
                let game = self::game(state);
                let level = &mut game.level;
                let coder = game.level_script.as_mut().expect("made above");
                if is(b"noteleport") {
                    level.no_teleport = true;
                } else if is(b"hardfloor") {
                    level.hard_floor = true;
                } else if is(b"nommap") {
                    level.no_magic_mapping = true;
                } else if is(b"shortsighted") {
                    level.short_sighted = true;
                } else if is(b"arboreal") {
                    level.arboreal = true;
                } else if is(b"mazelevel") {
                    level.is_maze = true;
                } else if is(b"shroud") {
                    level.hero_memory = true;
                } else if is(b"graveyard") {
                    level.graveyard = true;
                } else if is(b"icedpools") {
                    coder.iced_pools = true;
                } else if is(b"corrmaze") {
                    level.corridor_maze = true;
                } else if is(b"premapped") {
                    coder.premapped = true;
                } else if is(b"solidify") {
                    coder.solidify = true;
                } else if is(b"sokoban") {
                    level.sokoban_rules = true;
                } else if is(b"inaccessibles") {
                    coder.check_inaccessibles = true;
                } else if is(b"noflipx") {
                    coder.allow_flips &= !2;
                } else if is(b"noflipy") {
                    coder.allow_flips &= !1;
                } else if is(b"noflip") {
                    coder.allow_flips = 0;
                } else if is(b"temperate") {
                    level.temperature = 0;
                } else if is(b"hot") {
                    level.temperature = 1;
                } else if is(b"cold") {
                    level.temperature = -1;
                } else if is(b"nomongen") {
                    level.random_monster_generation = false;
                } else if is(b"nodeathdrops") {
                    level.death_drops = false;
                } else if is(b"noautosearch") {
                    level.no_auto_search = true;
                } else if is(b"fumaroles") {
                    level.fumaroles = true;
                } else if is(b"stormy") {
                    level.stormy = true;
                } else {
                    let message = format!("Unknown level flag {}", String::from_utf8_lossy(s));
                    return raise_error(state, message);
                }
            }
        }
        0
    })
}

/// C: sp_lev.c:lspo_stair()
unsafe extern "C" fn des_stair(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || unsafe { create_stairway(state, false) })
}

/// C: sp_lev.c:lspo_ladder()
unsafe extern "C" fn des_ladder(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || unsafe { create_stairway(state, true) })
}

/// C: sp_lev.c:l_create_stairway()
/// C: sp_lev.c:set_ok_location_func()
/// C: nhlua.c:nhl_get_xy_params()
unsafe fn create_stairway(state: *mut ffi::lua_State, using_ladder: bool) -> c_int {
    const STAIRDIRS: [*const std::ffi::c_char; 3] =
        [c"down".as_ptr(), c"up".as_ptr(), std::ptr::null()];
    unsafe {
        let argument_count = ffi::lua_gettop(state);
        let argument_type = ffi::lua_type(state, 1);
        game(state).des_coder();
        let (x, y, up);
        if argument_count == 1 && argument_type == LUA_TTABLE {
            check_param_table(state);
            (x, y) = table_position(state);
            up = table_option(state, c"dir", c"down", &STAIRDIRS) == 1;
        } else {
            let mut is_up = false;
            if argument_count > 0 && argument_type == LUA_TSTRING {
                is_up = ffi::luaL_checkoption(state, 1, c"down".as_ptr(), STAIRDIRS.as_ptr()) == 1;
                // C lua_remove(L, 1)
                ffi::lua_rotate(state, 1, -1);
                ffi::lua_settop(state, -2);
            }
            up = is_up;
            (x, y) = match ffi::lua_gettop(state) {
                2 => (
                    ffi::lua_tointegerx(state, 1, std::ptr::null_mut()) as i16,
                    ffi::lua_tointegerx(state, 2, std::ptr::null_mut()) as i16,
                ),
                1 if ffi::lua_type(state, 1) == LUA_TTABLE => {
                    table_coord_at(state, 1).unwrap_or((-1, -1))
                }
                _ => (-1, -1),
            };
        }
        let game = game(state);
        let random = x == -1 && y == -1;
        if random {
            game.des_coder().stair_locations = true;
        }
        let room = script_current_room(game);
        let (x, y) = location_coord(game, DRY, room, ScriptCoord::from_script(x, y));
        game.des_coder().stair_locations = false;
        if let Some(t) = game.trap_at(crate::dungeon::level::Coord { x, y }) {
            game.level.traps.remove(t);
        }
        game.des_coder().script_set_locations[crate::dungeon::level::cell_index(x, y)] = true;
        if using_ladder {
            let hero_level = game.hero.level;
            let destination = crate::dungeon::LevelAddress {
                level: hero_level.level + if up { -1 } else { 1 },
                ..hero_level
            };
            let position = crate::dungeon::level::Coord { x, y };
            game.level.cell_mut(position).expect("isok").terrain =
                crate::dungeon::level::Terrain::Ladder;
            game.level.stairway_add(position, up, true, destination);
            game.level.cell_mut(position).expect("isok").door_flags = if up {
                crate::dungeon::level::LA_UP
            } else {
                crate::dungeon::level::LA_DOWN
            };
        } else {
            game.place_stairs(x, y, up, !random);
        }
    }
    0
}

/// C: sp_lev.c:lspo_random_corridors()
/// C: sp_lev.c:create_corridor()
unsafe extern "C" fn des_random_corridors(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        let game = unsafe { game(state) };
        game.des_coder();
        game.make_level_corridors();
        0
    })
}

/// C: sp_lev.c:lspo_exclusion()
unsafe extern "C" fn des_exclusion(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        // C `LR_TELE`, `LR_UPTELE`, `LR_DOWNTELE`, `LR_MONGEN` (`dungeon.h`).
        const EZ_TYPES: [*const std::ffi::c_char; 5] = [
            c"teleport".as_ptr(),
            c"teleport-up".as_ptr(),
            c"teleport-down".as_ptr(),
            c"monster-generation".as_ptr(),
            std::ptr::null(),
        ];
        const EZ_TYPES2I: [i16; 4] = [4, 5, 6, 7];
        unsafe {
            check_param_table(state);
            let zone_kind =
                EZ_TYPES2I[table_option(state, c"type", c"teleport", &EZ_TYPES) as usize];
            let [x1, y1, x2, y2] = table_region(state, c"region", false).expect("not optional");
            let game = game(state);
            let room = script_current_room(game);
            let (left_x, top_y) =
                location_coord(game, ANY_LOC | NO_LOC_WARN, room, ScriptCoord::pack(x1, y1));
            let (right_x, bottom_y) =
                location_coord(game, ANY_LOC | NO_LOC_WARN, room, ScriptCoord::pack(x2, y2));
            game.level.exclusion_zones.insert(
                0,
                crate::dungeon::level::ExclusionZone {
                    zone_type: zone_kind,
                    low_x: left_x,
                    low_y: top_y,
                    high_x: right_x,
                    high_y: bottom_y,
                },
            );
        }
        0
    })
}

/// C: sp_lev.c:lspo_engraving()
/// C: nhlua.c:get_table_str()
unsafe extern "C" fn des_engraving(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        use crate::action::engrave::{BURN, DUST, ENGR_BLOOD, ENGRAVE, MARK};
        const ENGRTYPES: [*const std::ffi::c_char; 6] = [
            c"dust".as_ptr(),
            c"engrave".as_ptr(),
            c"burn".as_ptr(),
            c"mark".as_ptr(),
            c"blood".as_ptr(),
            std::ptr::null(),
        ];
        const ENGRTYPES2I: [i8; 5] = [DUST, ENGRAVE, BURN, MARK, ENGR_BLOOD];
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            let checkstring = |index| {
                String::from_utf8_lossy(
                    CStr::from_ptr(ffi::luaL_checklstring(state, index, std::ptr::null_mut()))
                        .to_bytes(),
                )
                .into_owned()
            };
            let (x, y, engraving_type, text, wipeout, guards_objects);
            if argument_count == 1 {
                check_param_table(state);
                (x, y) = table_position(state);
                engraving_type =
                    ENGRTYPES2I[table_option(state, c"type", c"engrave", &ENGRTYPES) as usize];
                ffi::lua_getfield(state, -1, c"text".as_ptr());
                text = checkstring(-1);
                ffi::lua_settop(state, -2);
                wipeout = table_boolean(state, c"degrade", true);
                guards_objects = table_boolean(state, c"guardobjects", false);
            } else if argument_count == 3 {
                (x, y) = table_coord_at(state, 1).unwrap_or((-1, -1));
                engraving_type = ENGRTYPES2I[ffi::luaL_checkoption(
                    state,
                    2,
                    c"engrave".as_ptr(),
                    ENGRTYPES.as_ptr(),
                ) as usize];
                text = checkstring(3);
                (wipeout, guards_objects) = (true, false);
            } else {
                return raise_error(state, "Wrong parameters");
            }
            let game = game(state);
            let room = script_current_room(game);
            let (x, y) = location_coord(game, DRY, room, ScriptCoord::from_script(x, y));
            game.make_engraving_at(x, y, &text, None, 0, engraving_type);
            if let Some(engraving) = game.engraving_at(x, y) {
                let engraving = &mut game.level.engravings[engraving];
                engraving.guards_objects = guards_objects;
                engraving.no_wipeout = !wipeout;
            }
        }
        0
    })
}

/// C: sp_lev.c:lspo_feature()
/// C: sp_lev.c:l_table_getset_feature_flag()
/// C: sp_lev.c:sel_set_feature()
unsafe extern "C" fn des_feature(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        const FEATURES: [*const std::ffi::c_char; 6] = [
            c"fountain".as_ptr(),
            c"sink".as_ptr(),
            c"pool".as_ptr(),
            c"throne".as_ptr(),
            c"tree".as_ptr(),
            std::ptr::null(),
        ];
        const FEATURES2I: [Terrain; 5] = [
            Terrain::Fountain,
            Terrain::Sink,
            Terrain::Pool,
            Terrain::Throne,
            Terrain::Tree,
        ];
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            let check_option = |index| {
                FEATURES2I[ffi::luaL_checkoption(state, index, std::ptr::null(), FEATURES.as_ptr())
                    as usize]
            };
            let (kind, mut x, mut y);
            let mut can_have_flags = false;
            if argument_count == 1 && ffi::lua_type(state, 1) == LUA_TSTRING {
                kind = check_option(1);
                (x, y) = (-1, -1);
            } else if argument_count == 2
                && ffi::lua_type(state, 1) == LUA_TSTRING
                && ffi::lua_type(state, 2) == LUA_TTABLE
            {
                kind = check_option(1);
                (x, y) = table_coord_at(state, 2).unwrap_or((-1, -1));
            } else if argument_count == 3 {
                kind = check_option(1);
                x = ffi::luaL_checkinteger(state, 2) as i16;
                y = ffi::luaL_checkinteger(state, 3) as i16;
            } else {
                check_param_table(state);
                (x, y) = table_position(state);
                ffi::lua_getfield(state, 1, c"type".as_ptr());
                kind = FEATURES2I[ffi::luaL_checkoption(
                    state,
                    -1,
                    std::ptr::null(),
                    FEATURES.as_ptr(),
                ) as usize];
                ffi::lua_settop(state, -2);
                can_have_flags = true;
            }
            let (coordinate, humidity) = if x == -1 && y == -1 {
                // A regular space, no rock or other furniture.
                (ScriptCoord::Random(0), DRY)
            } else {
                // Assume the author knows what they're doing.
                (ScriptCoord::pack(x, y), ANY_LOC)
            };
            let game = game(state);
            let room = script_current_room(game);
            (x, y) = location_coord(game, humidity, room, coordinate);
            // As C's `sel_set_feature()`, which does not recount fountains.
            if crate::dungeon::teleport::is_on_map(x, y) {
                let cell = game
                    .level
                    .cell_mut(crate::dungeon::level::Coord { x, y })
                    .expect("isok");
                if !(Terrain::Stairs..=Terrain::Altar).contains(&cell.terrain) {
                    cell.terrain = kind;
                }
            }
            if game
                .level
                .cell(crate::dungeon::level::Coord { x, y })
                .ok()
                .map(|c| c.terrain)
                != Some(kind)
                || !can_have_flags
            {
                return 0;
            }
            let flags: &[(&CStr, u8)] = match kind {
                Terrain::Fountain => &[(c"looted", 1), (c"warned", 2)],
                Terrain::Sink => &[(c"pudding", 1), (c"dishwasher", 2), (c"ring", 4)],
                Terrain::Throne => &[(c"looted", 1)],
                Terrain::Tree => &[(c"looted", 1), (c"swarm", 2)],
                _ => &[],
            };
            for &(name, flag) in flags {
                let mut value = table_boolean_opt(state, name, -2);
                if value != -2 {
                    let game = self::game(state);
                    if value == -1 {
                        value = game.rng.below(2);
                    }
                    let cell = game
                        .level
                        .cell_mut(crate::dungeon::level::Coord { x, y })
                        .expect("isok");
                    if value != 0 {
                        cell.door_flags |= flag;
                    } else {
                        cell.door_flags &= !flag;
                    }
                }
            }
        }
        0
    })
}

/// Changes all selected locations to one terrain type.
/// C: sp_lev.c:lspo_terrain()
unsafe extern "C" fn des_terrain(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            let mut chosen = None;
            let (mut x, mut y) = (0, 0);
            let terrain_name;
            let mut terrain_lit = crate::dungeon::level::SET_LIT_NOCHANGE;
            if argument_count == 1 {
                check_param_table(state);
                (x, y) = table_position(state);
                if x == -1 && y == -1 {
                    ffi::lua_getfield(state, 1, c"selection".as_ptr());
                    chosen = Some(super::selection::check(state, -1));
                    ffi::lua_settop(state, -2);
                }
                terrain_name = table_map_char(state, c"typ");
                terrain_lit = table_int(
                    state,
                    c"lit",
                    i16::from(crate::dungeon::level::SET_LIT_NOCHANGE),
                ) as i8;
            } else if argument_count == 2
                && ffi::lua_type(state, 1) == LUA_TTABLE
                && ffi::lua_type(state, 2) == LUA_TSTRING
            {
                let map_char =
                    CStr::from_ptr(ffi::luaL_checklstring(state, 2, std::ptr::null_mut()));
                terrain_name = check_map_char(map_char.to_str().ok());
                ffi::lua_settop(state, -2);
                (x, y) = table_coord_at(state, 1).unwrap_or((x, y));
            } else if argument_count == 2 {
                chosen = Some(super::selection::check(state, 1));
                let map_char =
                    CStr::from_ptr(ffi::luaL_checklstring(state, 2, std::ptr::null_mut()));
                terrain_name = check_map_char(map_char.to_str().ok());
            } else if argument_count == 3 {
                x = ffi::luaL_checkinteger(state, 1) as i16;
                y = ffi::luaL_checkinteger(state, 2) as i16;
                let map_char =
                    CStr::from_ptr(ffi::luaL_checklstring(state, 3, std::ptr::null_mut()));
                terrain_name = check_map_char(map_char.to_str().ok());
            } else {
                return raise_error(state, "wrong parameters");
            }
            if terrain_name == INVALID_TYPE {
                return raise_error(state, "Erroneous map char");
            }
            let game = game(state);
            if let Some(slot) = chosen {
                let points = game.lua_selection_slots[slot]
                    .as_mut()
                    .expect("live selection")
                    .iterate();
                for (x, y) in points {
                    game.selection_set_terrain(x, y, terrain_name, terrain_lit);
                }
            } else {
                let room = script_current_room(game);
                let (x, y) = location_coord(game, ANY_LOC, room, ScriptCoord::pack(x, y));
                if !crate::dungeon::teleport::is_on_map(x, y) {
                    return raise_error(state, "terrain coord not ok");
                }
                game.selection_set_terrain(x, y, terrain_name, terrain_lit);
            }
        }
        0
    })
}

/// Creates a statue trap at a random location in the current room.
/// C `trap_types[]` in `sp_lev.c`; "random" is -1.
const TRAP_TYPES: [(&[u8], i32); 24] = [
    (b"arrow", crate::tables::ids::ARROW_TRAP),
    (b"dart", crate::tables::ids::DART_TRAP),
    (b"falling rock", crate::tables::ids::ROCKTRAP),
    (b"board", crate::tables::ids::SQKY_BOARD),
    (b"bear", crate::tables::ids::BEAR_TRAP),
    (b"land mine", crate::tables::ids::LANDMINE),
    (b"rolling boulder", crate::tables::ids::ROLLING_BOULDER_TRAP),
    (b"sleep gas", crate::tables::ids::SLP_GAS_TRAP),
    (b"rust", crate::tables::ids::RUST_TRAP),
    (b"fire", crate::tables::ids::FIRE_TRAP),
    (b"pit", crate::tables::ids::PIT),
    (b"spiked pit", crate::tables::ids::SPIKED_PIT),
    (b"hole", crate::tables::ids::HOLE),
    (b"trap door", crate::tables::ids::TRAPDOOR),
    (b"teleport", crate::tables::ids::TELEP_TRAP),
    (b"level teleport", crate::tables::ids::LEVEL_TELEP),
    (b"magic portal", crate::tables::ids::MAGIC_PORTAL),
    (b"web", crate::tables::ids::WEB),
    (b"statue", crate::tables::ids::STATUE_TRAP),
    (b"magic", crate::tables::ids::MAGIC_TRAP),
    (b"anti magic", crate::tables::ids::ANTI_MAGIC),
    (b"polymorph", crate::tables::ids::POLY_TRAP),
    (b"vibrating square", crate::tables::ids::VIBRATING_SQUARE),
    (b"random", -1),
];

/// C: sp_lev.c:get_traptype_byname()
/// C: sp_lev.c:get_table_traptype_opt()
fn trap_type_by_name(name: &[u8]) -> Option<i32> {
    TRAP_TYPES
        .iter()
        .find(|(candidate, _)| crate::support::util::compare_ignore_case(candidate, name) == 0)
        .map(|&(_, trap_type)| trap_type)
}

/// C: sp_lev.c:lspo_trap()
unsafe extern "C" fn des_trap(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            let mut spider_on_web = true;
            let mut seen = false;
            let mut no_victim = false;
            let checkstring = |index| {
                CStr::from_ptr(ffi::luaL_checklstring(state, index, std::ptr::null_mut()))
                    .to_bytes()
                    .to_vec()
            };
            let (trap_type, x, y);
            if argument_count == 1 && ffi::lua_type(state, 1) == LUA_TSTRING {
                trap_type = trap_type_by_name(&checkstring(1));
                (x, y) = (-1, -1);
            } else if argument_count == 2
                && ffi::lua_type(state, 1) == LUA_TSTRING
                && ffi::lua_type(state, 2) == LUA_TTABLE
            {
                trap_type = trap_type_by_name(&checkstring(1));
                // C leaves x and y unset for a nil coordinate.
                (x, y) = table_coord_at(state, 2).unwrap_or((-1, -1));
            } else if argument_count == 3 {
                trap_type = trap_type_by_name(&checkstring(1));
                x = ffi::luaL_checkinteger(state, 2) as i16;
                y = ffi::luaL_checkinteger(state, 3) as i16;
            } else {
                check_param_table(state);
                (x, y) = table_position(state);
                trap_type = match table_string_opt(state, c"type") {
                    Some(name) if !name.is_empty() => trap_type_by_name(&name).or(Some(-1)),
                    _ => Some(-1),
                };
                spider_on_web = table_boolean(state, c"spider_on_web", true);
                seen = table_boolean(state, c"seen", false);
                no_victim = !table_boolean(state, c"victim", true);
                for field in [c"launchfrom", c"teledest"] {
                    ffi::lua_getfield(state, -1, field.as_ptr());
                    if ffi::lua_type(state, -1) == LUA_TTABLE {
                        let (low_x, low_y) = table_coord_at(state, -1).unwrap_or((-1, -1));
                        game(state).launch_place =
                            crate::dungeon::level::Coord { x: low_x, y: low_y };
                    }
                    ffi::lua_settop(state, -2);
                }
            }
            let Some(trap_type) =
                trap_type.filter(|&trap_type| trap_type != crate::tables::ids::NO_TRAP)
            else {
                return raise_error(state, "Unknown trap type");
            };
            let game = game(state);
            let room = script_current_room(game);
            create_trap(
                game,
                trap_type,
                spider_on_web,
                seen,
                no_victim,
                ScriptCoord::from_script(x, y),
                room,
            );
            game.launch_place = crate::dungeon::level::Coord { x: 0, y: 0 };
        }
        0
    })
}

/// C: sp_lev.c:create_trap()
fn create_trap(
    game: &mut Game,
    trap_type: i32,
    spider_on_web: bool,
    seen: bool,
    no_victim: bool,
    coordinate: ScriptCoord,
    room: Option<crate::dungeon::level::RoomRef>,
) {
    use crate::dungeon::trap::{
        MKTRAP_MAZEFLAG, MKTRAP_NOSPIDERONWEB, MKTRAP_NOVICTIM, MKTRAP_SEEN,
    };
    if trap_type == crate::tables::ids::VIBRATING_SQUARE {
        let position = game.pick_vibrating_square_location();
        game.make_trap(position, crate::tables::ids::VIBRATING_SQUARE);
        return;
    }
    let (x, y) = if let Some(room) = room {
        free_room_location(game, room, coordinate)
    } else {
        let mut tries = 0;
        loop {
            let (x, y) = location_coord(game, DRY, room, coordinate);
            let terrain = game
                .level
                .cell(crate::dungeon::level::Coord { x, y })
                .expect("get_location() keeps to the map")
                .terrain;
            if !matches!(terrain, Terrain::Stairs | Terrain::Ladder) {
                break (x, y);
            }
            tries += 1;
            if tries > 100 {
                return;
            }
        }
    };
    let mut flags = MKTRAP_MAZEFLAG;
    if !spider_on_web {
        flags |= MKTRAP_NOSPIDERONWEB;
    }
    if seen {
        flags |= MKTRAP_SEEN;
    }
    if no_victim {
        flags |= MKTRAP_NOVICTIM;
    }
    game.make_random_trap(
        trap_type,
        flags,
        None,
        Some(crate::dungeon::level::Coord { x, y }),
    );
}

/// A room floor spot for a script coordinate, retrying random ones.
/// C: sp_lev.c:get_free_room_loc()
fn free_room_location(
    game: &mut Game,
    room: crate::dungeon::level::RoomRef,
    coordinate: ScriptCoord,
) -> (i16, i16) {
    let is_room = |game: &Game, x, y| {
        game.level
            .cell(crate::dungeon::level::Coord { x, y })
            .is_ok_and(|cell| cell.terrain == Terrain::Room)
    };
    let (mut try_x, mut try_y) = location_coord(game, DRY, Some(room), coordinate);
    if !is_room(game, try_x, try_y) {
        // C starts each retry from the caller's x and y, which are -1.
        let mut tries = 0;
        loop {
            (try_x, try_y) = room_location(game, -1, -1, room);
            if is_room(game, try_x, try_y) {
                break;
            }
            tries += 1;
            assert!(tries <= 100, "get_free_room_loc:  can't find a place!");
        }
    }
    (try_x, try_y)
}

/// C: sp_lev.c:get_room_loc()
fn room_location(
    game: &mut Game,
    mut x: i16,
    mut y: i16,
    current_room: crate::dungeon::level::RoomRef,
) -> (i16, i16) {
    if x < 0 && y < 0 {
        let (found, c) = game.level.random_room_spot(current_room, &mut game.rng);
        assert!(found, "get_room_loc : can't find a place!");
        (c.x, c.y)
    } else {
        let room = game.level.room(current_room).clone();
        if x < 0 {
            x = game.rng.below(i32::from(room.high_x - room.low_x + 1)) as i16;
        }
        if y < 0 {
            y = game.rng.below(i32::from(room.high_y - room.low_y + 1)) as i16;
        }
        (x + room.low_x, y + room.low_y)
    }
}

/// Makes a gas cloud, at a place or where a selection says.
/// C: sp_lev.c:lspo_gas_cloud()
unsafe extern "C" fn des_gas_cloud(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        unsafe {
            if !(ffi::lua_gettop(state) == 1 && ffi::lua_type(state, 1) == LUA_TTABLE) {
                return raise_error(state, "wrong parameters");
            }
            check_param_table(state);
            let (x, y) = table_position(state);
            let mut chosen = None;
            if x == -1 && y == -1 {
                ffi::lua_getfield(state, 1, c"selection".as_ptr());
                chosen = Some(super::selection::check(state, -1));
                ffi::lua_settop(state, -2);
            }
            let damage = i32::from(table_int(state, c"damage", 0));
            let time_to_live = i64::from(table_int(state, c"ttl", -2));
            let game = game(state);
            let Some(slot) = chosen else {
                game.create_gas_cloud(x, y, 1, damage);
                if time_to_live > -2 {
                    let region = game.level.regions.last_mut().expect("the new cloud");
                    region.time_to_live = time_to_live;
                }
                return 0;
            };
            let chosen = game.lua_selection_slots[slot]
                .as_mut()
                .expect("a live selection");
            // C's selection_getbounds() updates the script's selection.
            chosen.bounds_of();
            let chosen = chosen.clone();
            let region = game.create_gas_cloud_selection(&chosen, damage);
            if time_to_live > -2 {
                game.level.regions[region].time_to_live = time_to_live;
            }
        }
        0
    })
}

/// C: sp_lev.c:l_register_des()
pub(super) unsafe fn register_des(state: *mut ffi::lua_State, game: *mut super::GameCell) {
    let functions = [
        ffi::luaL_Reg {
            name: c"room".as_ptr(),
            func: Some(des_room),
        },
        ffi::luaL_Reg {
            name: c"object".as_ptr(),
            func: Some(des_object),
        },
        ffi::luaL_Reg {
            name: c"trap".as_ptr(),
            func: Some(des_trap),
        },
        ffi::luaL_Reg {
            name: c"terrain".as_ptr(),
            func: Some(des_terrain),
        },
        ffi::luaL_Reg {
            name: c"map".as_ptr(),
            func: Some(des_map),
        },
        ffi::luaL_Reg {
            name: c"replace_terrain".as_ptr(),
            func: Some(des_replace_terrain),
        },
        ffi::luaL_Reg {
            name: c"region".as_ptr(),
            func: Some(des_region),
        },
        ffi::luaL_Reg {
            name: c"altar".as_ptr(),
            func: Some(des_altar),
        },
        ffi::luaL_Reg {
            name: c"feature".as_ptr(),
            func: Some(des_feature),
        },
        ffi::luaL_Reg {
            name: c"gas_cloud".as_ptr(),
            func: Some(des_gas_cloud),
        },
        ffi::luaL_Reg {
            name: c"engraving".as_ptr(),
            func: Some(des_engraving),
        },
        ffi::luaL_Reg {
            name: c"exclusion".as_ptr(),
            func: Some(des_exclusion),
        },
        ffi::luaL_Reg {
            name: c"wallify".as_ptr(),
            func: Some(des_wallify),
        },
        ffi::luaL_Reg {
            name: c"drawbridge".as_ptr(),
            func: Some(des_drawbridge),
        },
        ffi::luaL_Reg {
            name: c"gold".as_ptr(),
            func: Some(des_gold),
        },
        ffi::luaL_Reg {
            name: c"levregion".as_ptr(),
            func: Some(des_level_region),
        },
        ffi::luaL_Reg {
            name: c"teleport_region".as_ptr(),
            func: Some(des_teleport_region),
        },
        ffi::luaL_Reg {
            name: c"non_diggable".as_ptr(),
            func: Some(des_non_diggable),
        },
        ffi::luaL_Reg {
            name: c"wall_property".as_ptr(),
            func: Some(des_wall_property),
        },
        ffi::luaL_Reg {
            name: c"corridor".as_ptr(),
            func: Some(des_corridor),
        },
        ffi::luaL_Reg {
            name: c"grave".as_ptr(),
            func: Some(des_grave),
        },
        ffi::luaL_Reg {
            name: c"mineralize".as_ptr(),
            func: Some(des_mineralize),
        },
        ffi::luaL_Reg {
            name: c"non_passwall".as_ptr(),
            func: Some(des_non_passwall),
        },
        ffi::luaL_Reg {
            name: c"message".as_ptr(),
            func: Some(des_message),
        },
        ffi::luaL_Reg {
            name: c"mazewalk".as_ptr(),
            func: Some(des_maze_walk),
        },
        ffi::luaL_Reg {
            name: c"level_init".as_ptr(),
            func: Some(des_level_init),
        },
        ffi::luaL_Reg {
            name: c"level_flags".as_ptr(),
            func: Some(des_level_flags),
        },
        ffi::luaL_Reg {
            name: c"stair".as_ptr(),
            func: Some(des_stair),
        },
        ffi::luaL_Reg {
            name: c"ladder".as_ptr(),
            func: Some(des_ladder),
        },
        ffi::luaL_Reg {
            name: c"random_corridors".as_ptr(),
            func: Some(des_random_corridors),
        },
        ffi::luaL_Reg {
            name: c"monster".as_ptr(),
            func: Some(des_monster),
        },
        ffi::luaL_Reg {
            name: c"door".as_ptr(),
            func: Some(des_door),
        },
        ffi::luaL_Reg {
            name: std::ptr::null(),
            func: None,
        },
    ];
    unsafe {
        ffi::lua_createtable(state, 0, 9);
        ffi::lua_pushlightuserdata(state, game.cast());
        ffi::luaL_setfuncs(state, functions.as_ptr(), 1);
        ffi::lua_setglobal(state, c"des".as_ptr());
    }
}

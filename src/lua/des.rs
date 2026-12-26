// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from sp_lev.c and nhlua.c. The Git history
// records each change and its date.
//
// Copyright (c) 1989 by Jean-Christophe Collet
// Copyright (c) 2018 by Pasi Kallinen
// NetHack may be freely redistributed.  See license for details.

//! Level-script `des.*` callbacks. This module starts with top-level room
//! creation for ordinary levels; the other callbacks arrive with the scripts
//! that need them.
//! C: sp_lev.c
//! C: nhlua.c

use std::ffi::{CStr, c_int};

use super::ffi;
use super::{LUA_TSTRING, LUA_TTABLE, raise_error};
use crate::dungeon::DungeonTopology;
use crate::dungeon::level::{Level, Terrain};
use crate::game::{Game, Hero};
use crate::level_generation::LevelGeneration;
use crate::monster::creation::non_coaligned;
use nethack_data::rng::GameRng;

const LUA_TBOOLEAN: c_int = 1;
const LUA_TNUMBER: c_int = 3;
use features::{
    des_altar, des_corridor, des_door, des_drawbridge, des_engraving, des_exclusion, des_feature,
    des_gas_cloud, des_gold, des_grave, des_ladder, des_level_flags, des_level_init,
    des_level_region, des_maze_walk, des_message, des_mineralize, des_non_diggable,
    des_non_passwall, des_random_corridors, des_stair, des_teleport_region, des_terrain, des_trap,
    des_wall_property, des_wallify,
};
use monsters::des_monster;
use objects::des_object;
use rooms_and_maps::{
    INVALID_TYPE, check_map_char, des_map, des_region, des_replace_terrain, des_room,
};

pub(crate) mod features;
pub(crate) mod monsters;
mod objects;
pub(super) mod rooms_and_maps;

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
    unsafe { table_boolean_or(state, name, i32::from(default)) != 0 }
}

/// A boolean field whose default need not be a boolean, such as
/// `BOOL_RANDOM` (-1).
/// C: nhlua.c:get_table_boolean_opt()
unsafe fn table_boolean_or(state: *mut ffi::lua_State, name: &CStr, default: i32) -> i32 {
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

/// C: sp_lev.c:is_ok_location()
/// C: sp_lev.c:good_stair_loc()
pub(crate) fn is_ok_location(game: &Game, x: i16, y: i16, humidity: i32) -> bool {
    let terrain = game
        .level
        .cell(nethack_data::support::coord::Coord { x, y })
        .expect("callers pass only spots on the map")
        .terrain;
    if game.topology.is_named(game.hero.level, "water") {
        return true;
    }
    // C's is_ok_location_func, good_stair_loc(), while placing stairs.
    if game
        .level_generation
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
        let boulder_char =
            game.level
                .object_kind_at(&game.objects, nethack_data::tables::ids::BOULDER, x, y);
        if !boulder_char || humidity & SOLID != 0 {
            return true;
        }
    }
    if humidity & WET != 0 && game.is_pool(x, y) {
        return true;
    }
    humidity & HOT != 0 && game.level.is_lava(x, y)
}

/// Turns a script coordinate into a map position: relative to `current_room` or
/// the map being placed, or a random acceptable spot when `x` is negative.
/// C: sp_lev.c:get_location()
fn get_location(
    game: &mut Game,
    x: &mut i16,
    y: &mut i16,
    humidity: i32,
    current_room: Option<crate::dungeon::level::RoomHandle>,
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
            game.level_generation.map_origin_x,
            game.level_generation.map_origin_y,
            game.level_generation.map_width,
            game.level_generation.map_height,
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
            if !found {
                if humidity & NO_LOC_WARN == 0 {
                    game.impossible("get_location:  can't find a place!");
                } else {
                    (*x, *y) = (-1, -1);
                }
            }
        }
    }
    if humidity & ANY_LOC == 0 && !crate::dungeon::level::is_on_map(*x, *y) {
        if humidity & NO_LOC_WARN == 0 {
            (*x, *y) = (
                game.level_generation.maze_max_x,
                game.level_generation.maze_max_y,
            );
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
    room: Option<crate::dungeon::level::RoomHandle>,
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

impl LevelGeneration {
    /// A script coordinate relative to the room or map being made.
    /// C: sp_lev.c:cvt_to_abscoord()
    pub(super) fn absolute_coord(
        &self,
        level: &Level,
        x: i16,
        y: i16,
    ) -> nethack_data::support::coord::Coord {
        if let Some(room) = self.current_room {
            let room = level.room(room);
            nethack_data::support::coord::Coord {
                x: x + room.low_x,
                y: y + room.low_y,
            }
        } else {
            nethack_data::support::coord::Coord {
                x: x + self.map_origin_x,
                y: y + self.map_origin_y,
            }
        }
    }
}

/// C: nhlua.c:get_table_str_opt()
unsafe fn optional_table_string(state: *mut ffi::lua_State, name: &CStr) -> Option<Vec<u8>> {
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
unsafe fn table_map_char_or(state: *mut ffi::lua_State, name: &CStr, default: i8) -> i8 {
    unsafe {
        match optional_table_string(state, name) {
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
            table_region(state, c"region", false)
                .expect("a required region is never None: table_region() raises a Lua error")
        } else {
            coords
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

/// A door state of `des.door()` only, not stored in a map location.
/// C: D_SECRET
const D_SECRET: i32 = 0x20;
const W_NORTH: i32 = 1;
const W_SOUTH: i32 = 2;
/// Any wall, chosen at random.
/// C: W_RANDOM
const W_RANDOM: i32 = -1;
const W_EAST: i32 = 4;
const W_WEST: i32 = 8;
const W_ANY: i32 = W_NORTH | W_SOUTH | W_EAST | W_WEST;
/// C: AM_SPLEV_*
const AM_SPLEV_RANDOM: i32 = 0x80;
const BOOL_RANDOM: i32 = -1;

/// C: AM_SPLEV_CO, AM_SPLEV_NONCO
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
        crate::game::A_NONE => 0,
        1 => 4,
        x => i32::from(x) + 2,
    }
}

impl Hero {
    /// C: sp_lev.c:sp_amask_to_amask()
    fn script_alignment_mask(
        &self,
        topology: &DungeonTopology,
        rng: &mut GameRng,
        script_mask: i32,
    ) -> Result<i32, &'static str> {
        // C draws the non-co-alignment whatever the mask asks for.
        let non_coaligned = non_coaligned(rng, self.base_alignments[1]);
        match script_mask {
            AM_SPLEV_CO => Ok(alignment_to_mask(self.base_alignments[1])),
            AM_SPLEV_NONCO => Ok(alignment_to_mask(non_coaligned)),
            AM_SPLEV_RANDOM => Ok(self.induced_align(topology, rng, 80)),
            _ => Ok(script_mask & i32::from(crate::display::AM_MASK)),
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// C's Align2amask() in align.h: none is 0, lawful 4, and the others
    /// are moved up by 2 (chaotic 1, neutral 2).
    #[test]
    fn alignments_become_masks() {
        for (alignment, mask) in [(crate::game::A_NONE, 0), (1, 4), (0, 2), (-1, 1), (-2, 0)] {
            assert_eq!(alignment_to_mask(alignment), mask, "{alignment}");
        }
    }

    use crate::interface::window::{HeadlessWindowPort, WindowEvent};

    type EventLog = std::rc::Rc<std::cell::RefCell<Vec<WindowEvent>>>;

    /// A game with a dungeon, which the callbacks consult, and a window
    /// that keeps what it is told. `Game::new()`'s level is all stone.
    fn game_with_log() -> (Game, EventLog) {
        let mut game = Game::new(1, 1);
        game.init_dungeons(std::path::Path::new(crate::REFERENCE_DAT_DIR), false, "Arc")
            .expect("load dungeon.lua");
        let port = HeadlessWindowPort::new();
        let log = port.event_log();
        game.window = Box::new(port);
        game.init_windows();
        log.borrow_mut().clear();
        (game, log)
    }

    /// The texts the window was told to show, in order.
    fn texts(log: &EventLog) -> Vec<String> {
        log.borrow()
            .iter()
            .filter_map(|e| match e {
                WindowEvent::PutString { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// Runs `script` as a level script would.
    fn run_script(game: &mut Game, script: &str) {
        let mut engine = crate::lua::LuaEngine::new(game).expect("create Lua engine");
        engine.execute("test", script).expect("the script runs");
    }

    /// C's get_location() in sp_lev.c: when neither the hundred random
    /// tries nor the walk over the whole area find a spot, NO_LOC_WARN
    /// gives (-1, -1); without it C reports "get_location:  can't find a
    /// place!" with impossible() and keeps the last spot of the walk.
    #[test]
    fn get_location_reports_finding_no_place() {
        let (mut game, log) = game_with_log();
        game.level_generation.map_origin_x = 1;
        game.level_generation.map_origin_y = 0;
        game.level_generation.map_width = 3;
        game.level_generation.map_height = 2;
        // No stone is dry.
        let (mut x, mut y) = (-1, -1);
        get_location(&mut game, &mut x, &mut y, DRY | NO_LOC_WARN, None);
        assert_eq!((x, y), (-1, -1));
        assert_eq!(texts(&log), Vec::<String>::new());
        let (mut x, mut y) = (-1, -1);
        get_location(&mut game, &mut x, &mut y, DRY, None);
        assert_eq!((x, y), (3, 1));
        assert_eq!(texts(&log)[0], "get_location:  can't find a place!");
    }

    /// C's lspo_drawbridge() in sp_lev.c and create_drawbridge() in
    /// dbridge.c: "random" is direction -1, which create_drawbridge()
    /// reports as "bad direction in create_drawbridge" and makes west; with
    /// no wall there, lspo_drawbridge() reports "Cannot create drawbridge."
    #[test]
    fn drawbridge_reports_a_bad_direction_and_a_missing_wall() {
        let (mut game, log) = game_with_log();
        run_script(
            &mut game,
            "des.drawbridge({ dir = 'random', state = 'open', x = 5, y = 5 })",
        );
        let shown = texts(&log);
        let reports: Vec<&String> = shown.iter().filter(|t| t.contains("drawbridge")).collect();
        assert_eq!(
            reports,
            [
                "bad direction in create_drawbridge",
                "Cannot create drawbridge."
            ]
        );

        // With a wall to the west, the bridge is made there. A level
        // script's x counts from column 1.
        let (mut game, log) = game_with_log();
        game.level
            .cell_mut(nethack_data::support::coord::Coord { x: 5, y: 5 })
            .expect("on the map")
            .terrain = Terrain::VerticalWall;
        run_script(
            &mut game,
            "des.drawbridge({ dir = 'random', state = 'open', x = 5, y = 5 })",
        );
        assert_eq!(texts(&log)[0], "bad direction in create_drawbridge");
        assert!(!texts(&log).iter().any(|t| t == "Cannot create drawbridge."));
        let terrain = |game: &Game, x, y| {
            game.level
                .cell(nethack_data::support::coord::Coord { x, y })
                .expect("on the map")
                .terrain
        };
        assert_eq!(terrain(&game, 6, 5), Terrain::DrawbridgeDown);
        assert_eq!(terrain(&game, 5, 5), Terrain::Door);
    }

    /// C's lspo_region() in sp_lev.c: a region that needs a room when the
    /// level has MAXNROFROOMS (40) already is reported as "Too many rooms on
    /// new level!" and only lights its area.
    #[test]
    fn region_reports_too_many_rooms() {
        let (mut game, log) = game_with_log();
        for _ in 0..crate::dungeon::level::MAX_ROOMS {
            game.level
                .rooms
                .push(crate::dungeon::level::Room::ordinary(30, 31, 10, 11));
        }
        run_script(
            &mut game,
            "des.region({ region = { 2, 2, 4, 4 }, type = 'temple', lit = 1 })",
        );
        assert_eq!(texts(&log)[0], "Too many rooms on new level!");
        assert_eq!(game.level.rooms.len(), crate::dungeon::level::MAX_ROOMS);
        let lit = |x, y| {
            game.level
                .cell(nethack_data::support::coord::Coord { x, y })
                .expect("on the map")
                .lit
        };
        // (3, 2) to (5, 4) on the map, and its walls.
        assert!(lit(2, 1) && lit(6, 5) && !lit(7, 5));
    }
}

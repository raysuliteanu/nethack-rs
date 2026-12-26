// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from sp_lev.c, nhlua.c and dbridge.c. The
// Git history records each change and its date.
//
// Copyright (c) 1989 by Jean-Christophe Collet
// Copyright (c) 2018 by Pasi Kallinen
// NetHack may be freely redistributed.  See license for details.

//! Doors, altars, corridors, stairs, traps and the other features a level
//! script places, and the settings of the whole level.
//! C: sp_lev.c
//! C: nhlua.c
//! C: dbridge.c

use super::rooms_and_maps::{INVALID_TYPE, check_map_char, check_param_table};
use super::{
    ANY_LOC, D_SECRET, DRY, HOT, NO_LOC_WARN, ScriptCoord, W_ANY, W_EAST, W_NORTH, W_RANDOM,
    W_SOUTH, W_WEST, WET, game, get_location, location_coord, optional_table_string, table_align,
    table_boolean, table_boolean_or, table_coord_at, table_int, table_map_char, table_map_char_or,
    table_option, table_position, table_region,
};
use crate::dungeon::level::{
    D_BROKEN, D_CLOSED, D_ISOPEN, D_LOCKED, D_NODOOR, D_TRAPPED, Level, RoomKind, Terrain,
};
use crate::end_of_game::game_panic;
use crate::game::Game;
use crate::level_generation::special_level::LevelRegionKind;
use crate::lua::ffi;
use crate::lua::{LUA_TSTRING, LUA_TTABLE, raise_error};
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use std::ffi::{CStr, c_int};

/// C: sp_lev.c:lspo_door()
/// C: sp_lev.c:rnddoor()
pub(super) unsafe extern "C" fn des_door(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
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
            -1,
            D_ISOPEN as i32,
            D_CLOSED as i32,
            D_LOCKED as i32,
            D_NODOOR as i32,
            D_BROKEN as i32,
            D_SECRET,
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
            const RNDDOOR: [i32; 5] = [
                D_NODOOR as i32,
                D_BROKEN as i32,
                D_ISOPEN as i32,
                D_CLOSED as i32,
                D_LOCKED as i32,
            ];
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
                let room = game
                    .level_generation
                    .current_room
                    .expect("C's scripts omit des.door()'s position only inside a room");
                create_door(game, secret, door_state, position, wall, room);
            } else {
                let room = game.level_generation.current_room;
                let (x, y) = location_coord(game, ANY_LOC, room, ScriptCoord::pack(x, y));
                if !crate::dungeon::level::is_on_map(x, y) {
                    return raise_error(state, "door coord not ok");
                }
                game.level.selection_set_door(x, y, door_flags);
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
    broom: crate::dungeon::level::RoomHandle,
) {
    if mask == -1 {
        // Is it a locked door, closed, or a doorway?
        if !secret {
            if game.rng.below(3) == 0 {
                mask = if game.rng.below(5) == 0 {
                    i32::from(D_ISOPEN)
                } else if game.rng.below(6) == 0 {
                    i32::from(D_LOCKED)
                } else {
                    i32::from(D_CLOSED)
                };
                if mask != i32::from(D_ISOPEN) && game.rng.below(25) == 0 {
                    mask |= i32::from(D_TRAPPED);
                }
            } else {
                mask = i32::from(D_NODOOR);
            }
        } else {
            mask = if game.rng.below(5) == 0 {
                i32::from(D_LOCKED)
            } else {
                i32::from(D_CLOSED)
            };
            if game.rng.below(20) == 0 {
                mask |= i32::from(D_TRAPPED);
            }
        }
    }
    let room = game.level.room(broom).clone();
    let obstructed = |game: &Game, x: i16, y: i16| {
        !crate::dungeon::level::is_on_map(x, y)
            || game
                .level
                .cell(nethack_data::support::coord::Coord { x, y })
                .expect("is_on_map() was checked just before")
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
        if game
            .level
            .door_ok(nethack_data::support::coord::Coord { x, y })
        {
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
        .cell_mut(nethack_data::support::coord::Coord { x, y })
        .expect("set_terrain_if_allowed() succeeded, so the spot is on the map")
        .door_flags = (mask & 0x1f) as u8;
}

/// C: sp_lev.c:lspo_altar()
pub(super) unsafe extern "C" fn des_altar(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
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
            let room = game.level_generation.current_room;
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
    room: Option<crate::dungeon::level::RoomHandle>,
) -> Result<(), &'static str> {
    use crate::display::{AM_SANCTUM, AM_SHRINE};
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
    let altar_mask = game
        .hero
        .script_alignment_mask(&game.topology, &mut game.rng, script_mask)?;
    let position = nethack_data::support::coord::Coord { x, y };
    game.level
        .cell_mut(position)
        .expect("set_terrain_if_allowed() succeeded, so the spot is on the map")
        .door_flags = altar_mask as u8;
    if !room_is_temple || shrine == 0 {
        return Ok(());
    }
    // A shrine or a sanctum.
    game.init_priest(
        index.expect("a temple room has its index, set with room_is_temple above"),
        position,
        shrine > 1,
    );
    let cell = game
        .level
        .cell_mut(position)
        .expect("set_terrain_if_allowed() succeeded, so the spot is on the map");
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
    region_type: LevelRegionKind,
    region_name: Option<String>,
) {
    unsafe {
        let [mut x1, mut y1, mut x2, mut y2] = table_region(state, c"region", false)
            .expect("a required region is never None: table_region() raises a Lua error");
        let excluded = table_region(state, c"exclude", true);
        let [mut d1, mut e1, mut d2, mut e2] = excluded.unwrap_or([-1; 4]);
        let region_is_level = table_boolean_or(state, c"region_islev", 0) != 0;
        let mut exclusion_is_level = table_boolean_or(state, c"exclude_islev", 0) != 0;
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
        game.level_generation.level_regions.push(
            crate::level_generation::special_level::LevelRegion {
                area: [x1, y1, x2, y2],
                excluded_area: [d1, e1, d2, e2],
                kind: region_type,
                destination_name: region_name,
            },
        );
    }
}

/// C: sp_lev.c:lspo_wallify()
pub(super) unsafe extern "C" fn des_wallify(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || unsafe {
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
            game.level_generation.map_origin_x,
            game.level_generation.map_origin_y,
            game.level_generation.map_width,
            game.level_generation.map_height,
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
pub(super) unsafe extern "C" fn des_drawbridge(state: *mut ffi::lua_State) -> c_int {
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
    crate::lua::guard(state, || unsafe {
        game(state).des_coder();
        check_param_table(state);
        let (script_x, script_y) = table_position(state);
        let direction = MWDIRS2I[table_option(state, c"dir", c"random", &MWDIRS) as usize];
        let mut db_open = DBOPENS2I[table_option(state, c"state", c"random", &DBOPENS) as usize];
        let game = game(state);
        let room = game.level_generation.current_room;
        let (x, y) = location_coord(
            game,
            DRY | WET | HOT,
            room,
            ScriptCoord::pack(script_x, script_y),
        );
        // C tests the script's coordinates.
        if !crate::dungeon::level::is_on_map(script_x, script_y) {
            return raise_error(state, "drawbridge coord not ok");
        }
        if db_open == -1 {
            db_open = i32::from(game.rng.below(2) == 0);
        }
        // As C's `create_drawbridge()`; "random" (-1) is reported with
        // impossible() and made west (UB-119: bug-compatible with C).
        if !(0..=3).contains(&direction) {
            game.impossible("bad direction in create_drawbridge");
        }
        let lava = game
            .level
            .cell(nethack_data::support::coord::Coord { x, y })
            .expect("location_coord() without ANY_LOC keeps to the map")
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
            .cell(nethack_data::support::coord::Coord { x: x2, y: y2 })
            .expect("C's level scripts keep drawbridge walls on the map")
            .terrain;
        let created = wall != Terrain::Stone && wall <= Terrain::DrawbridgeWall;
        if created {
            let (a, b) = (
                nethack_data::support::coord::Coord { x, y },
                nethack_data::support::coord::Coord { x: x2, y: y2 },
            );
            if db_open != 0 {
                game.level
                    .cell_mut(a)
                    .expect("location_coord() without ANY_LOC keeps to the map")
                    .terrain = Terrain::DrawbridgeDown;
                let c = game
                    .level
                    .cell_mut(b)
                    .expect("the wall was read above, so it is on the map");
                c.terrain = Terrain::Door;
                c.door_flags = D_NODOOR;
            } else {
                game.level
                    .cell_mut(a)
                    .expect("location_coord() without ANY_LOC keeps to the map")
                    .terrain = Terrain::DrawbridgeUp;
                let c = game
                    .level
                    .cell_mut(b)
                    .expect("the wall was read above, so it is on the map");
                c.terrain = Terrain::DrawbridgeWall;
                // Drawbridges are non-diggable.
                c.door_flags = crate::dungeon::level::W_NONDIGGABLE;
            }
            game.level
                .cell_mut(a)
                .expect("location_coord() without ANY_LOC keeps to the map")
                .horizontal = !horizontal;
            game.level
                .cell_mut(b)
                .expect("the wall was read above, so it is on the map")
                .horizontal = horizontal;
            let cell = game
                .level
                .cell_mut(a)
                .expect("location_coord() without ANY_LOC keeps to the map");
            cell.door_flags = direction as u8;
            if lava {
                // C DB_LAVA
                cell.door_flags |= 4;
            }
        }
        if !created {
            game.impossible("Cannot create drawbridge.");
        }
        game.des_coder().script_set_locations[crate::dungeon::level::cell_index(x, y)] = true;
        0
    })
}

/// C: sp_lev.c:lspo_gold()
pub(super) unsafe extern "C" fn des_gold(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || unsafe {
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
        let room = game.level_generation.current_room;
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
pub(super) unsafe extern "C" fn des_level_region(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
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
            let region_type =
                LevelRegionKind(table_option(state, c"type", c"stair-down", &REGIONTYPES));
            let region_name = optional_table_string(state, c"name")
                .map(|n| String::from_utf8_lossy(&n).into_owned());
            add_level_region(state, region_type, region_name);
        }
        0
    })
}

/// C: sp_lev.c:lspo_teleport_region()
pub(super) unsafe extern "C" fn des_teleport_region(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
        use crate::level_generation::special_level::{
            LEVEL_REGION_DOWN_TELEPORT, LEVEL_REGION_TELEPORT, LEVEL_REGION_UP_TELEPORT,
        };
        const TELEDIRS: [*const std::ffi::c_char; 4] = [
            c"both".as_ptr(),
            c"down".as_ptr(),
            c"up".as_ptr(),
            std::ptr::null(),
        ];
        const TELEDIRS2I: [LevelRegionKind; 3] = [
            LEVEL_REGION_TELEPORT,
            LEVEL_REGION_DOWN_TELEPORT,
            LEVEL_REGION_UP_TELEPORT,
        ];
        unsafe {
            game(state).des_coder();
            check_param_table(state);
            let region_type = TELEDIRS2I[table_option(state, c"dir", c"both", &TELEDIRS) as usize];
            add_level_region(state, region_type, None);
        }
        0
    })
}

/// C: sp_lev.c:set_wallprop_in_selection()
unsafe fn set_wall_property_in_selection(state: *mut ffi::lua_State, prop: u8) -> c_int {
    unsafe {
        let argument_count = ffi::lua_gettop(state);
        game(state).des_coder();
        let chosen = if argument_count == 1 {
            let slot = crate::lua::selection::check(state, -1);
            game(state).level_generation.lua_selection_slots[slot]
                .as_mut()
                .expect("a selection's userdata keeps its slot filled until it is collected")
                .iterate()
        } else if argument_count == 0 {
            let mut chosen = crate::lua::selection::Selection::default();
            chosen.clear(true);
            chosen.iterate()
        } else {
            Vec::new()
        };
        let game = game(state);
        for (x, y) in chosen {
            game.level.selection_set_wall_property(x, y, prop);
        }
    }
    0
}

/// Sets a wall property (undiggable or not passable) in a rectangle,
/// by default the map being placed with a border of one.
/// C: sp_lev.c:lspo_wall_property()
/// C: sp_lev.c:get_table_coords_or_region()
pub(super) unsafe extern "C" fn des_wall_property(state: *mut ffi::lua_State) -> c_int {
    const WPROPS: [*const std::ffi::c_char; 3] = [
        c"nondiggable".as_ptr(),
        c"nonpasswall".as_ptr(),
        std::ptr::null(),
    ];
    const WPROP2I: [u8; 2] = [
        crate::dungeon::level::W_NONDIGGABLE,
        crate::dungeon::level::W_NONPASSWALL,
    ];
    crate::lua::guard(state, || unsafe {
        game(state).des_coder();
        check_param_table(state);
        let (mut dx1, mut dy1, mut dx2, mut dy2) = (
            table_int(state, c"x1", -1),
            table_int(state, c"y1", -1),
            table_int(state, c"x2", -1),
            table_int(state, c"y2", -1),
        );
        if (dx1, dy1, dx2, dy2) == (-1, -1, -1, -1) {
            [dx1, dy1, dx2, dy2] = table_region(state, c"region", false)
                .expect("a required region is never None: table_region() raises a Lua error");
        }
        let wall_property =
            WPROP2I[table_option(state, c"property", c"nondiggable", &WPROPS) as usize];
        let game = game(state);
        if dx1 == -1 {
            dx1 = game.level_generation.map_origin_x - 1;
        }
        if dy1 == -1 {
            dy1 = game.level_generation.map_origin_y - 1;
        }
        if dx2 == -1 {
            dx2 = game.level_generation.map_origin_x + game.level_generation.map_width + 1;
        }
        if dy2 == -1 {
            dy2 = game.level_generation.map_origin_y + game.level_generation.map_height + 1;
        }
        get_location(game, &mut dx1, &mut dy1, ANY_LOC, None);
        get_location(game, &mut dx2, &mut dy2, ANY_LOC, None);
        game.level
            .set_wall_property(dx1, dy1, dx2, dy2, wall_property);
        0
    })
}

/// Joins two rooms' doors by a corridor, or with no source room makes the
/// level's random corridors.
/// C: sp_lev.c:lspo_corridor()
pub(super) unsafe extern "C" fn des_corridor(state: *mut ffi::lua_State) -> c_int {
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
    crate::lua::guard(state, || unsafe {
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
    let Some(mut org) = game
        .level
        .search_door(source.0 as usize, source.2, source.1)
    else {
        return;
    };
    if destination.0 == -1 {
        return;
    }
    let Some(mut corridor_end) =
        game.level
            .search_door(destination.0 as usize, destination.2, destination.1)
    else {
        return;
    };
    // Just outside each door.
    let step = |c: &mut nethack_data::support::coord::Coord, wall: i32| match wall {
        W_NORTH => c.y -= 1,
        W_SOUTH => c.y += 1,
        W_WEST => c.x -= 1,
        W_EAST => c.x += 1,
        _ => {}
    };
    step(&mut org, source.2);
    step(&mut corridor_end, destination.2);
    let mut level = std::mem::take(&mut game.level);
    let mut rng = std::mem::replace(&mut game.rng, nethack_data::rng::GameRng::new(0, 0));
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

/// Makes a grave, with an epitaph if given or a random one.
/// C: sp_lev.c:lspo_grave()
pub(super) unsafe extern "C" fn des_grave(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || unsafe {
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
            text = optional_table_string(state, c"text")
                .map(|t| String::from_utf8_lossy(&t).into_owned());
        }
        let game = game(state);
        let room = game.level_generation.current_room;
        let (x, y) = location_coord(game, DRY, room, ScriptCoord::from_script(x, y));
        if crate::dungeon::level::is_on_map(x, y)
            && game
                .level
                .trap_at(nethack_data::support::coord::Coord { x, y })
                .is_none()
        {
            game.level
                .cell_mut(nethack_data::support::coord::Coord { x, y })
                .expect("is_on_map() was checked just before")
                .terrain = Terrain::Grave;
            game.make_grave_at(Coord { x, y }, text.as_deref());
        }
        0
    })
}

/// Kelp, gold and gems as `mineralize()` places them, with its chances
/// given or C's defaults (-1).
/// C: sp_lev.c:lspo_mineralize()
pub(super) unsafe extern "C" fn des_mineralize(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || unsafe {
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
pub(super) unsafe extern "C" fn des_non_diggable(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || unsafe {
        set_wall_property_in_selection(state, crate::dungeon::level::W_NONDIGGABLE)
    })
}

/// C: sp_lev.c:lspo_non_passwall()
pub(super) unsafe extern "C" fn des_non_passwall(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || unsafe {
        set_wall_property_in_selection(state, crate::dungeon::level::W_NONPASSWALL)
    })
}

/// Adds a line to the message shown on arriving on the level.
/// C: sp_lev.c:lspo_message()
pub(super) unsafe extern "C" fn des_message(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
        unsafe {
            if ffi::lua_gettop(state) < 1 {
                return raise_error(state, "Wrong parameters");
            }
            game(state).des_coder();
            let msg = CStr::from_ptr(ffi::luaL_checklstring(state, 1, std::ptr::null_mut()))
                .to_string_lossy()
                .into_owned();
            let game = game(state);
            match &mut game.level_extras.level_message {
                Some(text) => {
                    text.push('\n');
                    text.push_str(&msg);
                }
                None => game.level_extras.level_message = Some(msg),
            }
        }
        0
    })
}

/// C: sp_lev.c:lspo_mazewalk()
/// C: sp_lev.c:random_wdir()
pub(super) unsafe extern "C" fn des_maze_walk(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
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
                feature_kind = table_map_char_or(state, c"typ", Terrain::Room as i8);
                already_stocked = table_boolean_or(state, c"stocked", 1) != 0;
                direction = MWDIRS2I[table_option(state, c"dir", c"random", &MWDIRS) as usize];
            }
            let game = game(state);
            let room = game.level_generation.current_room;
            let (mut x, mut y) =
                location_coord(game, ANY_LOC, room, ScriptCoord::pack(script_x, script_y));
            if !crate::dungeon::level::is_on_map(x, y) {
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
                .expect("check_map_char() and the defaults give only terrain kinds");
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
                    .cell_mut(nethack_data::support::coord::Coord { x, y })
                    .expect("C's level scripts start mazewalks inside the map's border");
                cell.terrain = feature_kind;
                cell.door_flags = 0;
            };
            if game
                .level
                .cell(nethack_data::support::coord::Coord { x, y })
                .expect("C's level scripts start mazewalks inside the map's border")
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
            game.level.walk_from(
                &game.level_generation,
                &mut game.rng,
                x,
                y,
                Some(feature_kind),
            );
            if already_stocked {
                game.fill_empty_maze();
            }
        }
        0
    })
}

/// C: sp_lev.c:lspo_level_init()
/// C: sp_lev.c:splev_initlev()
pub(super) unsafe extern "C" fn des_level_init(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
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
            let foreground_char = table_map_char_or(state, c"fg", Terrain::Room as i8);
            let mut background_char = table_map_char_or(state, c"bg", INVALID_TYPE);
            let smoothed = table_boolean_or(state, c"smoothed", 0) != 0;
            let joined = table_boolean_or(state, c"joined", 0) != 0;
            let mut lit = table_boolean_or(state, c"lit", BOOL_RANDOM);
            let walled = table_boolean_or(state, c"walled", 0) != 0;
            let filling = table_map_char_or(state, c"filling", foreground_char);
            let corridor_width = i32::from(table_int(state, c"corrwid", -1));
            let wall_thickness = i32::from(table_int(state, c"wallthick", -1));
            let remove_dead_ends = table_boolean_or(state, c"deadends", 1) == 0;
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
                    let (x2, y2) = (
                        game.level_generation.maze_max_x,
                        game.level_generation.maze_max_y,
                    );
                    game.level.fill_maze_grid(
                        2,
                        0,
                        x2,
                        y2,
                        terrain(background_char)
                            .expect("check_map_char() and the defaults give only terrain kinds"),
                    );
                }
                2 => game.level.create_maze(
                    &mut game.level_generation,
                    &mut game.rng,
                    corridor_width,
                    wall_thickness,
                    remove_dead_ends,
                ),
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
                    game.make_cave_map(&crate::level_generation::caves::LevelInit {
                        foreground: terrain(foreground_char)
                            .expect("check_map_char() and the defaults give only terrain kinds"),
                        background: terrain(background_char)
                            .expect("check_map_char() and the defaults give only terrain kinds"),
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
pub(super) unsafe extern "C" fn des_level_flags(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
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
                let is = |w: &[u8]| nethack_data::support::util::compare_ignore_case(s, w) == 0;
                let game = self::game(state);
                let level = &mut game.level;
                let coder = game
                    .level_generation
                    .level_script
                    .as_mut()
                    .expect("des_coder() above made the level script");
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
pub(super) unsafe extern "C" fn des_stair(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || unsafe { create_stairway(state, false) })
}

/// C: sp_lev.c:lspo_ladder()
pub(super) unsafe extern "C" fn des_ladder(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || unsafe { create_stairway(state, true) })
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
        let room = game.level_generation.current_room;
        let (x, y) = location_coord(game, DRY, room, ScriptCoord::from_script(x, y));
        game.des_coder().stair_locations = false;
        if let Some(t) = game
            .level
            .trap_at(nethack_data::support::coord::Coord { x, y })
        {
            game.level.traps.remove(t);
        }
        game.des_coder().script_set_locations[crate::dungeon::level::cell_index(x, y)] = true;
        if using_ladder {
            let hero_level = game.hero.level;
            let destination = crate::dungeon::LevelAddress {
                level: hero_level.level + if up { -1 } else { 1 },
                ..hero_level
            };
            let position = nethack_data::support::coord::Coord { x, y };
            game.level
                .cell_mut(position)
                .expect("location_coord() without ANY_LOC keeps to the map")
                .terrain = crate::dungeon::level::Terrain::Ladder;
            game.level.stairway_add(position, up, true, destination);
            game.level
                .cell_mut(position)
                .expect("location_coord() without ANY_LOC keeps to the map")
                .door_flags = if up {
                crate::dungeon::level::LA_UP
            } else {
                crate::dungeon::level::LA_DOWN
            };
        } else {
            game.place_stairs(Coord { x, y }, up, !random);
        }
    }
    0
}

/// C: sp_lev.c:lspo_random_corridors()
/// C: sp_lev.c:create_corridor()
pub(super) unsafe extern "C" fn des_random_corridors(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
        let game = unsafe { game(state) };
        game.des_coder();
        game.make_level_corridors();
        0
    })
}

/// C: sp_lev.c:lspo_exclusion()
pub(super) unsafe extern "C" fn des_exclusion(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        const EZ_TYPES: [*const std::ffi::c_char; 5] = [
            c"teleport".as_ptr(),
            c"teleport-up".as_ptr(),
            c"teleport-down".as_ptr(),
            c"monster-generation".as_ptr(),
            std::ptr::null(),
        ];
        use crate::level_generation::special_level::{
            LEVEL_REGION_DOWN_TELEPORT, LEVEL_REGION_NO_MONSTERS, LEVEL_REGION_TELEPORT,
            LEVEL_REGION_UP_TELEPORT,
        };
        const EZ_TYPES2I: [LevelRegionKind; 4] = [
            LEVEL_REGION_TELEPORT,
            LEVEL_REGION_UP_TELEPORT,
            LEVEL_REGION_DOWN_TELEPORT,
            LEVEL_REGION_NO_MONSTERS,
        ];
        unsafe {
            check_param_table(state);
            let zone_kind =
                EZ_TYPES2I[table_option(state, c"type", c"teleport", &EZ_TYPES) as usize];
            let [x1, y1, x2, y2] = table_region(state, c"region", false)
                .expect("a required region is never None: table_region() raises a Lua error");
            let game = game(state);
            let room = game.level_generation.current_room;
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
pub(super) unsafe extern "C" fn des_engraving(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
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
            let room = game.level_generation.current_room;
            let (x, y) = location_coord(game, DRY, room, ScriptCoord::from_script(x, y));
            game.make_engraving_at(x, y, &text, None, 0, engraving_type);
            if let Some(engraving) = game.level.engraving_at(x, y) {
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
pub(super) unsafe extern "C" fn des_feature(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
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
            let room = game.level_generation.current_room;
            (x, y) = location_coord(game, humidity, room, coordinate);
            // As C's `sel_set_feature()`, which does not recount fountains.
            if crate::dungeon::level::is_on_map(x, y) {
                let cell = game
                    .level
                    .cell_mut(nethack_data::support::coord::Coord { x, y })
                    .expect("is_on_map() was checked just before");
                if !(Terrain::Stairs..=Terrain::Altar).contains(&cell.terrain) {
                    cell.terrain = kind;
                }
            }
            if game
                .level
                .cell(nethack_data::support::coord::Coord { x, y })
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
                let mut value = table_boolean_or(state, name, -2);
                if value != -2 {
                    let game = self::game(state);
                    if value == -1 {
                        value = game.rng.below(2);
                    }
                    let cell = game
                        .level
                        .cell_mut(nethack_data::support::coord::Coord { x, y })
                        .expect("the cell was read above, so it is on the map");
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
pub(super) unsafe extern "C" fn des_terrain(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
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
                    chosen = Some(crate::lua::selection::check(state, -1));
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
                chosen = Some(crate::lua::selection::check(state, 1));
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
                let points = game.level_generation.lua_selection_slots[slot]
                    .as_mut()
                    .expect("a selection's userdata keeps its slot filled until it is collected")
                    .iterate();
                for (x, y) in points {
                    game.selection_set_terrain(x, y, terrain_name, terrain_lit);
                }
            } else {
                let room = game.level_generation.current_room;
                let (x, y) = location_coord(game, ANY_LOC, room, ScriptCoord::pack(x, y));
                if !crate::dungeon::level::is_on_map(x, y) {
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
    (b"arrow", nethack_data::tables::ids::ARROW_TRAP),
    (b"dart", nethack_data::tables::ids::DART_TRAP),
    (b"falling rock", nethack_data::tables::ids::ROCKTRAP),
    (b"board", nethack_data::tables::ids::SQKY_BOARD),
    (b"bear", nethack_data::tables::ids::BEAR_TRAP),
    (b"land mine", nethack_data::tables::ids::LANDMINE),
    (
        b"rolling boulder",
        nethack_data::tables::ids::ROLLING_BOULDER_TRAP,
    ),
    (b"sleep gas", nethack_data::tables::ids::SLP_GAS_TRAP),
    (b"rust", nethack_data::tables::ids::RUST_TRAP),
    (b"fire", nethack_data::tables::ids::FIRE_TRAP),
    (b"pit", nethack_data::tables::ids::PIT),
    (b"spiked pit", nethack_data::tables::ids::SPIKED_PIT),
    (b"hole", nethack_data::tables::ids::HOLE),
    (b"trap door", nethack_data::tables::ids::TRAPDOOR),
    (b"teleport", nethack_data::tables::ids::TELEP_TRAP),
    (b"level teleport", nethack_data::tables::ids::LEVEL_TELEP),
    (b"magic portal", nethack_data::tables::ids::MAGIC_PORTAL),
    (b"web", nethack_data::tables::ids::WEB),
    (b"statue", nethack_data::tables::ids::STATUE_TRAP),
    (b"magic", nethack_data::tables::ids::MAGIC_TRAP),
    (b"anti magic", nethack_data::tables::ids::ANTI_MAGIC),
    (b"polymorph", nethack_data::tables::ids::POLY_TRAP),
    (
        b"vibrating square",
        nethack_data::tables::ids::VIBRATING_SQUARE,
    ),
    (b"random", -1),
];

/// C: sp_lev.c:get_traptype_byname()
/// C: sp_lev.c:get_table_traptype_opt()
fn trap_type_by_name(name: &[u8]) -> Option<i32> {
    TRAP_TYPES
        .iter()
        .find(|(candidate, _)| {
            nethack_data::support::util::compare_ignore_case(candidate, name) == 0
        })
        .map(|&(_, trap_type)| trap_type)
}

/// C: sp_lev.c:lspo_trap()
pub(super) unsafe extern "C" fn des_trap(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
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
                trap_type = match optional_table_string(state, c"type") {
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
                        game(state).level_generation.launch_place =
                            nethack_data::support::coord::Coord { x: low_x, y: low_y };
                    }
                    ffi::lua_settop(state, -2);
                }
            }
            let Some(trap_type) =
                trap_type.filter(|&trap_type| trap_type != nethack_data::tables::ids::NO_TRAP)
            else {
                return raise_error(state, "Unknown trap type");
            };
            let game = game(state);
            let room = game.level_generation.current_room;
            create_trap(
                game,
                trap_type,
                spider_on_web,
                seen,
                no_victim,
                ScriptCoord::from_script(x, y),
                room,
            );
            game.level_generation.launch_place = nethack_data::support::coord::Coord { x: 0, y: 0 };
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
    room: Option<crate::dungeon::level::RoomHandle>,
) {
    use crate::dungeon::trap::{
        MKTRAP_MAZEFLAG, MKTRAP_NOSPIDERONWEB, MKTRAP_NOVICTIM, MKTRAP_SEEN,
    };
    if trap_type == nethack_data::tables::ids::VIBRATING_SQUARE {
        let position = game.pick_vibrating_square_location();
        game.make_trap(position, nethack_data::tables::ids::VIBRATING_SQUARE);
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
                .cell(nethack_data::support::coord::Coord { x, y })
                .expect("location_coord() without ANY_LOC keeps to the map")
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
        Some(nethack_data::support::coord::Coord { x, y }),
    );
}

/// A room floor spot for a script coordinate, retrying random ones.
/// C: sp_lev.c:get_free_room_loc()
fn free_room_location(
    game: &mut Game,
    room: crate::dungeon::level::RoomHandle,
    coordinate: ScriptCoord,
) -> (i16, i16) {
    let is_room = |game: &Game, x, y| {
        game.level
            .cell(nethack_data::support::coord::Coord { x, y })
            .is_ok_and(|cell| cell.terrain == Terrain::Room)
    };
    let (mut try_x, mut try_y) = location_coord(game, DRY, Some(room), coordinate);
    if !is_room(game, try_x, try_y) {
        // C starts each retry from the caller's x and y, which are -1.
        let mut tries = 0;
        loop {
            (try_x, try_y) = game.level.room_location(&mut game.rng, -1, -1, room);
            if is_room(game, try_x, try_y) {
                break;
            }
            tries += 1;
            if tries > 100 {
                game_panic("get_free_room_loc:  can't find a place!");
            }
        }
    }
    (try_x, try_y)
}

/// Makes a gas cloud, at a place or where a selection says.
/// C: sp_lev.c:lspo_gas_cloud()
pub(super) unsafe extern "C" fn des_gas_cloud(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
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
                chosen = Some(crate::lua::selection::check(state, -1));
                ffi::lua_settop(state, -2);
            }
            let damage = i32::from(table_int(state, c"damage", 0));
            let time_to_live = i64::from(table_int(state, c"ttl", -2));
            let game = game(state);
            let Some(slot) = chosen else {
                game.create_gas_cloud(x, y, 1, damage);
                if time_to_live > -2 {
                    let region = game
                        .level
                        .regions
                        .last_mut()
                        .expect("create_gas_cloud() always adds its cloud last");
                    region.time_to_live = time_to_live;
                }
                return 0;
            };
            let chosen = game.level_generation.lua_selection_slots[slot]
                .as_mut()
                .expect("a selection's userdata keeps its slot filled until it is collected");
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

impl Level {
    /// C: sp_lev.c:sel_set_door()
    fn selection_set_door(&mut self, x: i16, y: i16, mut door_flags: i32) {
        let position = nethack_data::support::coord::Coord { x, y };
        let cell = self
            .cell_mut(position)
            .expect("des.door() checked that the spot is on the map");
        if !matches!(cell.terrain, Terrain::Door | Terrain::SecretDoor) {
            cell.terrain = if door_flags & D_SECRET != 0 {
                Terrain::SecretDoor
            } else {
                Terrain::Door
            };
        }
        if door_flags & D_SECRET != 0 {
            door_flags &= !D_SECRET;
            if door_flags < i32::from(D_CLOSED) {
                door_flags = i32::from(D_CLOSED);
            }
        }
        self.set_door_orientation(x, y);
        self.cell_mut(position)
            .expect("des.door() checked that the spot is on the map")
            .door_flags = door_flags as u8;
    }

    /// Makes a door horizontal if a wall or door is beside it.
    /// C: sp_lev.c:set_door_orientation()
    pub(crate) fn set_door_orientation(&mut self, x: i16, y: i16) {
        let terrain = |x: i16, y: i16| {
            crate::dungeon::level::is_on_map(x, y).then(|| {
                self.cell(nethack_data::support::coord::Coord { x, y })
                    .expect("is_on_map() was checked just before")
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
        self.cell_mut(nethack_data::support::coord::Coord { x, y })
            .expect(
                "callers pass a cell of the level: a door on the map, or link_doors_rooms()'s scan",
            )
            .horizontal = (wall_left || wall_right) && !(wall_up && wall_down);
    }

    /// Sets wall property `prop` at (`x`, `y`) if it is a wall, a tree or
    /// iron bars.
    /// C: sp_lev.c:sel_set_wall_property()
    fn selection_set_wall_property(&mut self, x: i16, y: i16, prop: u8) {
        let cell = self
            .cell_mut(nethack_data::support::coord::Coord { x, y })
            .expect("callers pass only spots on the map (selections, clamped areas)");
        if cell.terrain <= Terrain::DrawbridgeWall
            || cell.terrain == Terrain::Tree
            || cell.terrain == Terrain::IronBars
        {
            cell.door_flags |= prop;
        }
    }

    /// C: sp_lev.c:set_wall_property()
    fn set_wall_property(&mut self, x1: i16, y1: i16, x2: i16, y2: i16, prop: u8) {
        let (x1, x2) = (x1.max(1), x2.min(crate::dungeon::level::COLNO as i16 - 1));
        let (y1, y2) = (y1.max(0), y2.min(crate::dungeon::level::ROWNO as i16 - 1));
        for y in y1..=y2 {
            for x in x1..=x2 {
                self.selection_set_wall_property(x, y, prop);
            }
        }
    }

    /// The `count`th door (from 0) in wall `wall` of room `room`.
    /// C: sp_lev.c:search_door()
    fn search_door(
        &self,
        room: usize,
        wall: i32,
        mut count: i32,
    ) -> Option<nethack_data::support::coord::Coord> {
        let r = &self.rooms[room];
        let (dx, dy, mut xx, mut yy) = match wall {
            W_SOUTH => (1, 0, r.low_x, r.high_y + 1),
            W_NORTH => (1, 0, r.low_x, r.low_y - 1),
            W_EAST => (0, 1, r.high_x + 1, r.low_y),
            W_WEST => (0, 1, r.low_x - 1, r.low_y),
            _ => game_panic("search_door: Bad wall!"),
        };
        while xx <= r.high_x + 1 && yy <= r.high_y + 1 {
            let t = self
                .cell(nethack_data::support::coord::Coord { x: xx, y: yy })
                .expect("a room's walls lie on the map")
                .terrain;
            if t == Terrain::Door || t == Terrain::SecretDoor {
                if count <= 0 {
                    return Some(nethack_data::support::coord::Coord { x: xx, y: yy });
                }
                count -= 1;
            }
            xx += dx;
            yy += dy;
        }
        None
    }

    /// C: sp_lev.c:get_room_loc()
    fn room_location(
        &self,
        rng: &mut GameRng,
        mut x: i16,
        mut y: i16,
        current_room: crate::dungeon::level::RoomHandle,
    ) -> (i16, i16) {
        if x < 0 && y < 0 {
            let (found, c) = self.random_room_spot(current_room, rng);
            if !found {
                game_panic("get_room_loc : can't find a place!");
            }
            (c.x, c.y)
        } else {
            let room = self.room(current_room).clone();
            if x < 0 {
                x = rng.below(i32::from(room.high_x - room.low_x + 1)) as i16;
            }
            if y < 0 {
                y = rng.below(i32::from(room.high_y - room.low_y + 1)) as i16;
            }
            (x + room.low_x, y + room.low_y)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's get_traptype_byname() in sp_lev.c over trap_types[]: the names
    /// ignore case; "random" is -1; an unknown name is none (C's NO_TRAP).
    /// The numbers are C's trap types.
    #[test]
    fn traps_are_named_in_any_case() {
        for (name, trap_type) in [
            ("arrow", Some(1)),
            ("falling rock", Some(3)),
            ("board", Some(4)),
            ("land mine", Some(6)),
            ("Level Teleport", Some(16)),
            ("MAGIC PORTAL", Some(17)),
            ("anti magic", Some(21)),
            ("vibrating square", Some(23)),
            ("random", Some(-1)),
            ("magic", Some(20)),
            ("trap door", Some(14)),
            ("trapdoor", None),
            ("land", None),
            ("", None),
        ] {
            assert_eq!(trap_type_by_name(name.as_bytes()), trap_type, "{name:?}");
        }
    }
}

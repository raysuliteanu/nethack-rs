// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from nhlobj.c, nhlua.c, drawing.c and
// sp_lev.c. The Git history records each change and its date.
//
// Copyright (c) 2019 by Pasi Kallinen
// Copyright (c) 2018 by Pasi Kallinen
// Copyright (c) Michael Allison 2022.
// Copyright (c) NetHack Development Team 1992.
// Copyright (c) 1989 by Jean-Christophe Collet
// NetHack may be freely redistributed.  See license for details.

//! The `obj` Lua API (`nhlobj.c`): level scripts make, inspect and place
//! objects through `obj` userdata.
//!
//! A C userdata holds an object pointer. Here it holds an index into
//! `LevelGeneration::lua_object_slots`, which names the object by id (C changes an
//! object's id (C `o_id`) when a merge hands it over, and that slot follows), or
//! records that the object was freed while the script held it (C's
//! `OBJ_LUAFREE`). As in C, each reference counts in the object's
//! `lua_reference_count`, and collecting the last reference to a free object frees
//! it.

use nethack_data::support::coord::Coord;
use std::ffi::{CStr, c_char, c_int};

use super::des::rooms_and_maps::set_int;
use super::ffi;
use super::{LUA_TSTRING, LUA_TTABLE, raise_error};
use crate::dungeon::level::Level;
use crate::game::{Game, ObjectId};
use crate::level_generation::LevelGeneration;
use crate::object::{OBJ_CONTAINED, OBJ_FLOOR, OBJ_FREE};
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::ids::*;

const LUA_TNUMBER: c_int = 3;
const LUA_TUSERDATA: c_int = 7;
const OBJ_META: &CStr = c"obj";

/// C `materialnm[]` (`decl.c`).
const MATERIALNM: [&str; 22] = [
    "mysterious",
    "liquid",
    "wax",
    "organic",
    "flesh",
    "paper",
    "cloth",
    "leather",
    "wooden",
    "bone",
    "dragonhide",
    "iron",
    "metal",
    "copper",
    "silver",
    "gold",
    "platinum",
    "mithril",
    "plastic",
    "glass",
    "gemstone",
    "stone",
];

/// C `struct _lua_obj`, with a slot index for the object pointer.
#[repr(C)]
struct LuaObject {
    state: c_int,
    slot: usize,
}

unsafe fn game<'a>(state: *mut ffi::lua_State) -> &'a mut Game {
    // SAFETY: every function here is registered with its state's game cell
    // as its first upvalue.
    unsafe { &mut *super::upvalue_game(state) }
}

/// C: nhlobj.c:l_obj_check()
unsafe fn check_lua_object<'a>(state: *mut ffi::lua_State, index: c_int) -> &'a mut LuaObject {
    unsafe { &mut *ffi::luaL_checkudata(state, index, OBJ_META.as_ptr()).cast::<LuaObject>() }
}

impl LevelGeneration {
    /// The object `low` refers to, if it is live (C `lobj_is_ok()`).
    fn lua_object(&self, low: &LuaObject) -> Option<ObjectId> {
        self.lua_object_slots[low.slot].flatten()
    }
}

/// Pushes a new reference to `object` (possibly none).
/// C: nhlobj.c:l_obj_push()
/// C: nhlobj.c:nhl_push_obj()
pub(super) unsafe fn push_lua_object(
    state: *mut ffi::lua_State,
    game: &mut Game,
    object: Option<ObjectId>,
) {
    let slot = match game
        .level_generation
        .lua_object_slots
        .iter()
        .position(Option::is_none)
    {
        Some(free) => {
            game.level_generation.lua_object_slots[free] = Some(object);
            free
        }
        None => {
            game.level_generation.lua_object_slots.push(Some(object));
            game.level_generation.lua_object_slots.len() - 1
        }
    };
    if let Some(object) = object {
        game.objects.get_mut(object).lua_reference_count += 1;
    }
    unsafe {
        let low = ffi::lua_newuserdatauv(state, size_of::<LuaObject>(), 1).cast::<LuaObject>();
        low.write(LuaObject { state: 0, slot });
        ffi::luaL_setmetatable(state, OBJ_META.as_ptr());
    }
}

/// C: nhlobj.c:l_obj_gc()
unsafe extern "C" fn obj_gc(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let low = check_lua_object(state, 1);
            let game = game(state);
            if let Some(object) = game.level_generation.lua_object(low) {
                let o = game.objects.get_mut(object);
                if o.lua_reference_count > 0 {
                    o.lua_reference_count -= 1;
                }
                if o.lua_reference_count == 0 && o.location == OBJ_FREE {
                    while let Some(content) = game.objects.get(object).contents {
                        game.extract_object(content);
                        game.free_object(content);
                    }
                    game.free_object(object);
                }
            }
            game.level_generation.lua_object_slots[low.slot] = None;
        }
        0
    })
}

/// C: nhlobj.c:l_obj_getcontents()
unsafe extern "C" fn obj_contents(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let low = check_lua_object(state, 1);
            let game = game(state);
            let Some(object) = game.level_generation.lua_object(low) else {
                return raise_error(state, "l_obj_getcontents: no obj");
            };
            let contained = game.objects.get(object).contents;
            push_lua_object(state, game, contained);
        }
        1
    })
}

/// C: nhlobj.c:l_obj_add_to_container()
unsafe extern "C" fn obj_add_to_container(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let box_object = check_lua_object(state, 1);
            let low = check_lua_object(state, 2);
            let game = game(state);
            let (Some(boxobj), Some(item)) = (
                game.level_generation.lua_object(box_object),
                game.level_generation.lua_object(low),
            ) else {
                return 0;
            };
            let references = game.objects.get(item).lua_reference_count;
            game.extract_object(item);
            let object = game.add_to_container(boxobj, item);
            if object != item {
                game.level_generation.lua_object_slots[low.slot] = Some(Some(object));
                game.objects.get_mut(object).lua_reference_count += references;
            }
            let weight = game.objects.weight(&game.catalog, boxobj) as u32;
            game.objects.get_mut(boxobj).weight = weight;
        }
        0
    })
}

unsafe fn set_string_field(state: *mut ffi::lua_State, name: &CStr, value: &str) {
    unsafe {
        ffi::lua_pushstring(state, name.as_ptr());
        ffi::lua_pushlstring(state, value.as_ptr().cast(), value.len());
        ffi::lua_rawset(state, -3);
    }
}

/// Sets `name` to the one-character string `value`; a NUL gives "".
/// C: nhlua.c:nhl_add_table_entry_char()
unsafe fn set_char(state: *mut ffi::lua_State, name: &CStr, value: u8) {
    let text = [value];
    unsafe {
        ffi::lua_pushstring(state, name.as_ptr());
        ffi::lua_pushlstring(state, text.as_ptr().cast(), usize::from(value != 0));
        ffi::lua_rawset(state, -3);
    }
}

/// C: nhlobj.c:l_obj_objects_to_table()
unsafe extern "C" fn obj_objects_to_table(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            if ffi::lua_gettop(state) != 1 {
                return raise_error(state, "l_obj_objects_to_table: Wrong args");
            }
            let game = game(state);
            let mut object_type: i64 = -1;
            match ffi::lua_type(state, 1) {
                LUA_TNUMBER => object_type = ffi::luaL_checkinteger(state, 1),
                LUA_TUSERDATA => {
                    let low = check_lua_object(state, 1);
                    if let Some(object) = game.level_generation.lua_object_slots[low.slot].flatten()
                    {
                        object_type = i64::from(game.objects.get(object).kind.0);
                    }
                }
                _ => {}
            }
            ffi::lua_settop(state, -2);
            if object_type == -1 {
                return raise_error(state, "l_obj_objects_to_table: Wrong args");
            }
            let object_type = object_type as usize;
            let o = game.catalog.object_types.types[object_type];
            ffi::lua_createtable(state, 0, 0);
            if let Some(name) = o.name {
                set_string_field(state, c"name", name);
            }
            if let Some(description) = game.catalog.object_types.description(object_type) {
                set_string_field(state, c"descr", description);
            }
            set_int(state, c"name_known", i64::from(o.name_known));
            set_int(state, c"merge", i64::from(o.merge));
            set_int(state, c"uses_known", i64::from(o.uses_known));
            set_int(
                state,
                c"encountered",
                i64::from(game.catalog.object_types.encountered[object_type]),
            );
            set_int(state, c"magic", i64::from(o.magic));
            set_int(state, c"charged", i64::from(o.charged));
            set_int(state, c"unique", i64::from(o.unique));
            set_int(state, c"nowish", i64::from(o.no_wish));
            set_int(state, c"big", i64::from(o.big));
            set_int(state, c"tough", i64::from(o.tough));
            set_int(state, c"dir", i64::from(o.direction));
            set_string_field(state, c"material", MATERIALNM[o.material as usize]);
            set_int(state, c"oprop", i64::from(o.property));
            let class = nethack_data::tables::DEF_OC_SYMS[o.class as usize].symbol as u8;
            set_char(state, c"class", class);
            set_int(state, c"delay", i64::from(o.delay));
            set_int(state, c"color", i64::from(o.color));
            set_int(state, c"prob", i64::from(o.probability));
            set_int(state, c"weight", i64::from(o.weight));
            set_int(state, c"cost", i64::from(o.cost));
            set_int(state, c"damage_small", i64::from(o.small_damage));
            set_int(state, c"damage_large", i64::from(o.large_damage));
            set_int(state, c"nutrition", i64::from(o.nutrition));
        }
        1
    })
}

/// C: nhlobj.c:l_obj_to_table()
unsafe extern "C" fn obj_to_table(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let low = check_lua_object(state, 1);
            let game = game(state);
            ffi::lua_createtable(state, 0, 0);
            let Some(id) = game.level_generation.lua_object(low) else {
                set_int(state, c"NO_OBJ", 1);
                return 1;
            };
            let o = game.objects.get(id).clone();
            let object_type = o.kind.index();
            set_int(state, c"has_contents", i64::from(o.contents.is_some()));
            set_int(
                state,
                c"is_container",
                i64::from((LARGE_BOX..=BAG_OF_TRICKS).contains(&o.kind)),
            );
            set_int(state, c"o_id", i64::from(o.id));
            set_int(state, c"ox", i64::from(o.position.x));
            set_int(state, c"oy", i64::from(o.position.y));
            set_int(state, c"otyp", i64::from(o.kind.0));
            if let Some(name) = game.catalog.object_types.types[object_type].name {
                set_string_field(state, c"otyp_name", name);
            }
            if let Some(description) = game.catalog.object_types.description(object_type) {
                set_string_field(state, c"otyp_descr", description);
            }
            set_int(state, c"owt", i64::from(o.weight));
            set_int(state, c"quan", o.quantity);
            set_int(state, c"spe", i64::from(o.special));
            if o.kind == STATUE {
                set_int(
                    state,
                    c"historic",
                    i64::from(o.special & CORPSTAT_HISTORIC != 0),
                );
            }
            if o.kind == CORPSE || o.kind == STATUE {
                set_int(state, c"male", i64::from(o.special & CORPSTAT_MALE != 0));
                set_int(
                    state,
                    c"female",
                    i64::from(o.special & CORPSTAT_FEMALE != 0),
                );
            }
            let class = nethack_data::tables::DEF_OC_SYMS[o.class as usize].symbol as u8;
            set_char(state, c"oclass", class);
            set_char(state, c"invlet", o.inventory_letter as u8);
            set_int(state, c"where", i64::from(o.location));
            set_int(state, c"cursed", i64::from(o.cursed));
            set_int(state, c"blessed", i64::from(o.blessed));
            set_int(state, c"unpaid", i64::from(o.unpaid));
            set_int(state, c"no_charge", i64::from(o.no_charge));
            set_int(state, c"known", i64::from(o.known));
            set_int(state, c"dknown", i64::from(o.description_known));
            set_int(state, c"bknown", i64::from(o.buc_known));
            set_int(state, c"rknown", i64::from(o.erosion_proof_known));
            set_int(state, c"tknown", i64::from(o.trap_known));
            if o.class == POTION_CLASS {
                set_int(state, c"odiluted", i64::from(o.erosion));
            } else {
                set_int(state, c"oeroded", i64::from(o.erosion));
            }
            set_int(state, c"oeroded2", i64::from(o.corrosion));
            set_int(state, c"oerodeproof", i64::from(o.erosion_proof));
            set_int(state, c"olocked", i64::from(o.locked));
            set_int(state, c"obroken", i64::from(o.lock_broken));
            if game.objects.is_poisonable(&game.catalog, id) {
                set_int(state, c"opoisoned", i64::from(o.trapped));
            } else {
                set_int(state, c"otrapped", i64::from(o.trapped));
            }
            set_int(state, c"recharged", i64::from(o.recharge_count));
            set_int(state, c"lamplit", i64::from(o.lit));
            set_int(state, c"globby", i64::from(o.globby));
            set_int(state, c"greased", i64::from(o.greased));
            set_int(state, c"nomerge", i64::from(o.no_merge));
            set_int(state, c"how_lost", i64::from(o.how_lost));
            set_int(state, c"in_use", i64::from(o.in_use));
            set_int(state, c"bypass", i64::from(o.bypass));
            set_int(state, c"cknown", i64::from(o.contents_known));
            set_int(state, c"lknown", i64::from(o.lock_known));
            set_int(state, c"corpsenm", i64::from(o.corpse_species));
            if o.corpse_species != i32::from(NON_PM.0)
                && matches!(o.kind, TIN | CORPSE | EGG | FIGURINE | STATUE)
            {
                let name = game.catalog.monster_types[o.corpse_species as usize].names[2]
                    .unwrap_or_default();
                set_string_field(state, c"corpsenm_name", name);
            }
            set_int(state, c"usecount", i64::from(o.use_count));
            set_int(state, c"oeaten", i64::from(o.nutrition_left));
            set_int(state, c"age", o.age);
            set_int(state, c"owornmask", o.worn_mask.bits());
            let given_name = o.extensions.as_ref().and_then(|x| x.name.clone());
            set_int(state, c"has_oname", i64::from(given_name.is_some()));
            if let Some(name) = given_name {
                set_string_field(state, c"oname", &name);
            }
        }
        1
    })
}

/// A string field of the table at the top of the stack (C
/// `get_table_str_opt()`).
unsafe fn table_string(state: *mut ffi::lua_State, name: &CStr) -> Option<String> {
    unsafe {
        ffi::lua_getfield(state, -1, name.as_ptr());
        let value = if ffi::lua_type(state, -1) == LUA_TSTRING {
            let text = ffi::lua_tolstring(state, -1, std::ptr::null_mut());
            Some(CStr::from_ptr(text).to_string_lossy().into_owned())
        } else {
            None
        };
        ffi::lua_settop(state, -2);
        value
    }
}

/// The class whose symbol is `ch`, or `MAXOCLASSES`.
/// C: drawing.c:def_char_to_objclass()
pub(crate) fn object_class_from_char(ch: i8) -> i8 {
    (1..MAXOCLASSES)
        .find(|&i| nethack_data::tables::DEF_OC_SYMS[i as usize].symbol == ch)
        .unwrap_or(MAXOCLASSES)
}

/// The object type named `s` (by name, or failing that by its current
/// description), within class `class` (a symbol) if given.
/// C: sp_lev.c:find_objtype()
pub(super) unsafe fn find_object_type(
    state: *mut ffi::lua_State,
    game: &Game,
    s: Option<&str>,
    object_class: i8,
) -> ObjectTypeId {
    let Some(s) = s.filter(|s| !s.is_empty()) else {
        return STRANGE_OBJECT;
    };
    const PREFIXES: [(&str, i8); 5] = [
        ("ring of ", RING_CLASS),
        ("potion of ", POTION_CLASS),
        ("scroll of ", SCROLL_CLASS),
        ("spellbook of ", SPBOOK_CLASS),
        ("wand of ", WAND_CLASS),
    ];
    let mut class = object_class_from_char(object_class);
    if class == MAXOCLASSES {
        class = 0;
    }
    let is_equal = |a: &str, b: &str| {
        nethack_data::support::util::compare_ignore_case_n(a.as_bytes(), b.as_bytes(), -1) == 0
    };
    let mut s = s;
    if nethack_data::support::util::find_substring_ignore_case(s.as_bytes(), b" of ").is_some() {
        for (prefix, pclass) in PREFIXES {
            if nethack_data::support::util::compare_ignore_case_n(
                s.as_bytes(),
                prefix.as_bytes(),
                prefix.len() as i32,
            ) == 0
            {
                class = pclass;
                s = &s[prefix.len()..];
                break;
            }
        }
    }
    let count = NUM_OBJECTS as usize;
    for (i, o) in game.catalog.object_types.types[..count].iter().enumerate() {
        if (class == 0 || class == o.class) && o.name.is_some_and(|n| is_equal(s, n)) {
            return ObjectTypeId(i as i16);
        }
    }
    for i in 0..count {
        if game
            .catalog
            .object_types
            .description(i)
            .is_some_and(|d| is_equal(s, d))
        {
            return ObjectTypeId(i as i16);
        }
    }
    unsafe { raise_error(state, "Unknown object id") };
    STRANGE_OBJECT
}

/// `obj.new({ id = ..., class = ... })`; a name string goes to the
/// wish parser, `read_object_name()`.
/// C: nhlobj.c:l_obj_new_readobjnam()
unsafe extern "C" fn obj_new_from_name(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            let game = game(state);
            if argument_count == 1 && ffi::lua_type(state, 1) == LUA_TSTRING {
                let name = std::ffi::CStr::from_ptr(ffi::luaL_checklstring(
                    state,
                    1,
                    std::ptr::null_mut(),
                ))
                .to_bytes()
                .to_vec();
                ffi::lua_settop(state, -2);
                let object = match game.read_object_name(Some(&name)) {
                    Ok(crate::object::names::wish_parsing::Wish::Object(object)) => Some(object),
                    Ok(_) => None,
                    Err(message) => return raise_error(state, message),
                };
                push_lua_object(state, game, object);
                return 1;
            }
            if argument_count != 1 || ffi::lua_type(state, 1) != LUA_TTABLE {
                return raise_error(state, "l_obj_new_readobjname: Wrong args");
            }
            let id_name = table_string(state, c"id");
            let class_name = table_string(state, c"class");
            // C get_table_objclass(): a one-character class, else -1.
            let object_class = match class_name.as_deref().map(str::as_bytes) {
                Some([c]) => *c as i8,
                _ => -1,
            };
            let id = find_object_type(state, game, id_name.as_deref(), object_class);
            let object = if id >= FIRST_OBJECT {
                game.make_object(id, true, false)
            } else {
                let mut class = object_class_from_char(object_class);
                if class >= MAXOCLASSES {
                    class = crate::object::creation::RANDOM_CLASS;
                }
                game.make_random_object(class, false)
            };
            ffi::lua_settop(state, -2);
            push_lua_object(state, game, Some(object));
        }
        1
    })
}

impl LevelGeneration {
    /// Converts coordinates relative to the room whose contents are being made,
    /// or else to the map being placed, to map ones.
    /// C: sp_lev.c:cvt_to_abscoord()
    pub(super) fn to_absolute_coord(&self, level: &Level, x: i16, y: i16) -> (i16, i16) {
        match self.level_script.as_ref().and(self.current_room) {
            Some(current_room) => {
                let room = level.room(current_room);
                (x + room.low_x, y + room.low_y)
            }
            None => (x + self.map_origin_x, y + self.map_origin_y),
        }
    }
}

/// C: nhlobj.c:l_obj_at()
unsafe extern "C" fn obj_at_location(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            if ffi::lua_gettop(state) != 2 {
                return raise_error(state, "l_obj_at: Wrong args");
            }
            let game = game(state);
            let x = ffi::luaL_checkinteger(state, 1) as i16;
            let y = ffi::luaL_checkinteger(state, 2) as i16;
            let (x, y) = game.level_generation.to_absolute_coord(&game.level, x, y);
            ffi::lua_settop(state, -3);
            let top = game.level.objects_at[x as usize * crate::dungeon::level::ROWNO + y as usize];
            push_lua_object(state, game, top);
        }
        1
    })
}

/// C: nhlobj.c:l_obj_placeobj()
unsafe extern "C" fn obj_place(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            let low = check_lua_object(state, 1);
            if argument_count != 3 {
                return raise_error(state, "l_obj_placeobj: Wrong args");
            }
            let game = game(state);
            let x = ffi::luaL_checkinteger(state, 2) as i16;
            let y = ffi::luaL_checkinteger(state, 3) as i16;
            let (x, y) = game.level_generation.to_absolute_coord(&game.level, x, y);
            ffi::lua_settop(state, -4);
            if let Some(object) = game.level_generation.lua_object(low) {
                game.extract_object(object);
                game.place_object(object, x, y);
            }
        }
        0
    })
}

/// C: nhlobj.c:l_obj_nextobj()
unsafe extern "C" fn obj_next(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            let game = game(state);
            if argument_count == 0 {
                let floor_object = game.level.floor_objects;
                push_lua_object(state, game, floor_object);
            } else {
                let low = check_lua_object(state, 1);
                let use_next_here = argument_count == 2 && ffi::lua_toboolean(state, 2) != 0;
                if let Some(object) = game.level_generation.lua_object(low) {
                    let o = game.objects.get(object);
                    let next = if use_next_here && o.location == OBJ_FLOOR {
                        o.next_here
                    } else {
                        o.next
                    };
                    push_lua_object(state, game, next);
                }
            }
        }
        1
    })
}

/// C: nhlobj.c:l_obj_container()
unsafe extern "C" fn obj_container(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let low = check_lua_object(state, 1);
            let game = game(state);
            let container = game.level_generation.lua_object(low).and_then(|object| {
                let o = game.objects.get(object);
                (o.location == OBJ_CONTAINED)
                    .then_some(o.container)
                    .flatten()
            });
            push_lua_object(state, game, container);
        }
        1
    })
}

/// C: nhlobj.c:l_obj_isnull()
unsafe extern "C" fn obj_is_null(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let low = check_lua_object(state, 1);
            let game = game(state);
            ffi::lua_pushboolean(
                state,
                c_int::from(game.level_generation.lua_object(low).is_none()),
            );
        }
        1
    })
}

/// The timer type named by argument `index`.
/// C: nhlua.c:nhl_get_timertype()
unsafe fn timer_type(state: *mut ffi::lua_State, index: c_int) -> i16 {
    const NAMES: [&CStr; 9] = [
        c"rot-organic",
        c"rot-corpse",
        c"revive-mon",
        c"zombify-mon",
        c"burn-obj",
        c"hatch-egg",
        c"fig-transform",
        c"shrink-glob",
        c"melt-ice",
    ];
    let list: [*const c_char; 10] = [
        NAMES[0].as_ptr(),
        NAMES[1].as_ptr(),
        NAMES[2].as_ptr(),
        NAMES[3].as_ptr(),
        NAMES[4].as_ptr(),
        NAMES[5].as_ptr(),
        NAMES[6].as_ptr(),
        NAMES[7].as_ptr(),
        NAMES[8].as_ptr(),
        std::ptr::null(),
    ];
    unsafe { ffi::luaL_checkoption(state, index, std::ptr::null(), list.as_ptr()) as i16 }
}

/// C `timer_is_obj()` (`timeout.h`).
fn timer_is_object(t: i16) -> bool {
    (crate::timer::ROT_ORGANIC..=crate::timer::SHRINK_GLOB).contains(&t)
}

/// C: nhlobj.c:l_obj_timer_has()
unsafe extern "C" fn obj_timer_has(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            if ffi::lua_gettop(state) != 2 {
                return raise_error(state, "l_obj_timer_has: Wrong args");
            }
            let low = check_lua_object(state, 1);
            let t = timer_type(state, 2);
            let game = game(state);
            let has = match game.level_generation.lua_object(low) {
                Some(object) if timer_is_object(t) => {
                    game.level_extras
                        .peek_timer(t, crate::timer::TimerArg::Object(object))
                        != 0
                }
                _ => false,
            };
            ffi::lua_pushboolean(state, c_int::from(has));
        }
        1
    })
}

/// C: nhlobj.c:l_obj_timer_peek()
unsafe extern "C" fn obj_timer_peek(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            if ffi::lua_gettop(state) != 2 {
                return raise_error(state, "l_obj_timer_peek: Wrong args");
            }
            let low = check_lua_object(state, 1);
            let t = timer_type(state, 2);
            let game = game(state);
            let when = match game.level_generation.lua_object(low) {
                Some(object) if timer_is_object(t) => game
                    .level_extras
                    .peek_timer(t, crate::timer::TimerArg::Object(object)),
                _ => 0,
            };
            ffi::lua_pushinteger(state, when);
        }
        1
    })
}

/// C: nhlobj.c:l_obj_timer_stop()
unsafe extern "C" fn obj_timer_stop(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || unsafe {
        let argument_count = ffi::lua_gettop(state);
        let low = check_lua_object(state, 1);
        let game = game(state);
        match argument_count {
            1 => {
                if let Some(object) = game.level_generation.lua_object(low) {
                    game.object_stop_timers(object);
                }
                0
            }
            2 => {
                let t = timer_type(state, 2);
                let left = match game.level_generation.lua_object(low) {
                    Some(object) if timer_is_object(t) => {
                        game.stop_timer(t, crate::timer::TimerArg::Object(object))
                    }
                    _ => 0,
                };
                ffi::lua_pushinteger(state, left);
                1
            }
            _ => raise_error(state, "l_obj_timer_stop: Wrong args"),
        }
    })
}

/// C: nhlobj.c:l_obj_timer_start()
unsafe extern "C" fn obj_timer_start(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            if ffi::lua_gettop(state) != 3 {
                return raise_error(state, "l_obj_timer_start: Wrong args");
            }
            let low = check_lua_object(state, 1);
            let t = timer_type(state, 2);
            let when = ffi::luaL_checkinteger(state, 3);
            let game = game(state);
            if let Some(object) = game.level_generation.lua_object(low)
                && timer_is_object(t)
                && when > 0
            {
                let arg = crate::timer::TimerArg::Object(object);
                if game.level_extras.peek_timer(t, arg) != 0 {
                    game.stop_timer(t, arg);
                }
                game.start_timer(when, crate::timer::TIMER_OBJECT, t, arg);
            }
        }
        0
    })
}

/// `o:bury([x, y])`: buries the object where it is, or there; whether it is
/// gone.
/// C: nhlobj.c:l_obj_bury()
unsafe extern "C" fn obj_bury(state: *mut ffi::lua_State) -> c_int {
    super::guard(state, || {
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            let low = check_lua_object(state, 1);
            let game = game(state);
            let object = game.level_generation.lua_object(low);
            let at = match argument_count {
                1 => object.map(|o| {
                    (
                        game.objects.get(o).position.x,
                        game.objects.get(o).position.y,
                    )
                }),
                3 => {
                    let x = ffi::lua_tointegerx(state, 2, std::ptr::null_mut()) as i16;
                    let y = ffi::lua_tointegerx(state, 3, std::ptr::null_mut()) as i16;
                    Some(game.level_generation.to_absolute_coord(&game.level, x, y))
                }
                _ => return raise_error(state, "l_obj_bury: Wrong args"),
            };
            let mut gone = false;
            if let (Some(object), Some((x, y))) = (object, at)
                && crate::dungeon::level::is_on_map(x, y)
            {
                let o = game.objects.get_mut(object);
                o.position = Coord { x, y };
                gone = game.bury_an_object(object);
            }
            ffi::lua_pushboolean(state, c_int::from(gone));
        }
        1
    })
}

/// Registers the global `obj` table and the `obj` userdata metatable.
/// C passes no upvalue; the port passes the game.
/// C: nhlobj.c:l_obj_register()
pub(super) unsafe fn register_obj(state: *mut ffi::lua_State, game: *mut super::GameCell) {
    type F = unsafe extern "C" fn(*mut ffi::lua_State) -> c_int;
    let methods: [(&CStr, F); 15] = [
        (c"new", obj_new_from_name),
        (c"isnull", obj_is_null),
        (c"at", obj_at_location),
        (c"next", obj_next),
        (c"totable", obj_to_table),
        (c"class", obj_objects_to_table),
        (c"placeobj", obj_place),
        (c"container", obj_container),
        (c"contents", obj_contents),
        (c"addcontent", obj_add_to_container),
        (c"has_timer", obj_timer_has),
        (c"peek_timer", obj_timer_peek),
        (c"stop_timer", obj_timer_stop),
        (c"start_timer", obj_timer_start),
        (c"bury", obj_bury),
    ];
    let mut functions: Vec<ffi::luaL_Reg> = methods
        .iter()
        .map(|(name, f)| ffi::luaL_Reg {
            name: name.as_ptr(),
            func: Some(*f),
        })
        .collect();
    functions.push(ffi::luaL_Reg {
        name: std::ptr::null(),
        func: None,
    });
    let meta = [
        ffi::luaL_Reg {
            name: c"__gc".as_ptr(),
            func: Some(obj_gc as F),
        },
        ffi::luaL_Reg {
            name: std::ptr::null(),
            func: None,
        },
    ];
    unsafe {
        // The method table (C luaL_newlib()).
        ffi::lua_createtable(state, 0, methods.len() as c_int);
        ffi::lua_pushlightuserdata(state, game.cast());
        ffi::luaL_setfuncs(state, functions.as_ptr(), 1);
        // metatable = { __name = "obj", __gc = l_obj_gc, __index = methods }
        ffi::luaL_newmetatable(state, OBJ_META.as_ptr());
        ffi::lua_pushlightuserdata(state, game.cast());
        ffi::luaL_setfuncs(state, meta.as_ptr(), 1);
        ffi::lua_pushvalue(state, -2);
        ffi::lua_setfield(state, -2, c"__index".as_ptr());
        // A fake metatable holding only __gc for scripts to see.
        ffi::lua_createtable(state, 0, 1);
        ffi::lua_pushlightuserdata(state, game.cast());
        ffi::luaL_setfuncs(state, meta.as_ptr(), 1);
        ffi::lua_setfield(state, -2, c"__metatable".as_ptr());
        ffi::lua_settop(state, -2);
        ffi::lua_setglobal(state, c"obj".as_ptr());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's def_char_to_objclass() in drawing.c over def_oc_syms[]: the
    /// class whose symbol it is, counted from 1, else MAXOCLASSES (18).
    #[test]
    fn object_class_symbols_give_their_class() {
        for (symbol, class) in [
            (b']', 1),
            (b')', 2),
            (b'[', 3),
            (b'"', 5),
            (b'%', 7),
            (b'+', 10),
            (b'$', 12),
            (b'`', 14),
            (b'0', 15),
            (b'.', 17),
            (b'\0', 18),
            (b'a', 18),
        ] {
            assert_eq!(
                object_class_from_char(symbol as i8),
                class,
                "{:?}",
                char::from(symbol)
            );
        }
    }
}

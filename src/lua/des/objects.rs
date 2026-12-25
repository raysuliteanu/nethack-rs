// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from sp_lev.c. The Git history records each
// change and its date.
//
// Copyright (c) 1989 by Jean-Christophe Collet
// NetHack may be freely redistributed.  See license for details.

//! Objects a level script places: `des.object()`.
//! C: sp_lev.c

use super::monsters::monster_class_from_char;
use super::rooms_and_maps::check_param_table;
use super::{
    DRY, LUA_TNUMBER, ScriptCoord, game, location_coord, optional_table_string, table_boolean,
    table_boolean_or, table_coord_at, table_int, table_option, table_position,
};
use crate::end_of_game::game_panic;
use crate::game::Game;
use crate::lua::LUA_TFUNCTION;
use crate::lua::ffi;
use crate::lua::{LUA_TSTRING, LUA_TTABLE, raise_error};
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::ids::{CORPSE, LOW_PM, NUMMONS, STATUE};
use std::ffi::{CStr, c_int};

/// An object a level script asks for.
/// C: object
struct ScriptObject {
    id: ObjectTypeId,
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
            crate::lua::LUA_TNIL => random_value,
            LUA_TNUMBER => ffi::luaL_checkinteger(state, -1) as i32,
            _ => {
                let text = ffi::luaL_checklstring(state, -1, std::ptr::null_mut());
                if nethack_data::support::util::compare_ignore_case(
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
pub(super) unsafe extern "C" fn des_object(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        use nethack_data::tables::ids::{
            CORPSTAT_FEMALE, CORPSTAT_HISTORIC, CORPSTAT_MALE, EGG, FIGURINE, G_IGNORE, G_NOGEN,
            NON_PM, STRANGE_OBJECT, TIN,
        };
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            let mut o = ScriptObject {
                id: ObjectTypeId(0),
                class: 0,
                coord: ScriptCoord::Random(0),
                special: -127,
                curse_state: 0,
                corpse_species: i32::from(NON_PM.0),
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
                    o.id = crate::lua::obj::find_object_type(state, game(state), Some(&name), -1);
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
                o.name = optional_table_string(state, c"name")
                    .map(|name| String::from_utf8_lossy(&name).into_owned());
                o.quantity = i64::from(table_int_or_random(state, c"quantity", -1));
                o.buried = table_boolean(state, c"buried", false);
                o.lit = table_boolean(state, c"lit", false);
                o.eroded = table_int(state, c"eroded", 0);
                o.locked = table_boolean_or(state, c"locked", -1);
                o.trapped = table_boolean_or(state, c"trapped", -1);
                o.trap_known = table_boolean_or(state, c"trap_known", -1);
                o.recharged = table_int(state, c"recharged", 0);
                o.greased = table_boolean(state, c"greased", false);
                o.broken = table_boolean(state, c"broken", false);
                o.achievement = table_boolean(state, c"achievement", false);
                (object_x, object_y) = table_position(state);
                let class = |state| match optional_table_string(state, c"class") {
                    Some(class) if class.len() == 1 => i32::from(class[0]),
                    _ => -1,
                };
                let id = optional_table_string(state, c"id")
                    .map(|id| String::from_utf8_lossy(&id).into_owned());
                o.id = crate::lua::obj::find_object_type(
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
                o.class = i32::from(game.catalog.object_types.types[o.id.index()].class);
            } else if o.class > -1 && o.id == STRANGE_OBJECT {
                o.id = ObjectTypeId(-1);
            }

            if matches!(o.id, STATUE | EGG | CORPSE | TIN | FIGURINE) {
                let mut species = None;
                let mut not_species_object = false;
                let mut level_flags = 0;
                if let Some(wanted_species) = optional_table_string(state, c"montype") {
                    let is = |name: &[u8]| {
                        nethack_data::support::util::compare_ignore_case(&wanted_species, name) == 0
                    };
                    if (o.id == TIN && (is(b"spinach") || is(b"empty")))
                        || (o.id == EGG && is(b"empty"))
                    {
                        o.corpse_species = i32::from(NON_PM.0);
                        o.special = i32::from(is(b"spinach"));
                        not_species_object = true;
                    } else if wanted_species.len() == 1
                        && monster_class_from_char(wanted_species[0])
                            != nethack_data::tables::ids::MAXMCLASSES
                    {
                        species = game.random_species_of_class(
                            monster_class_from_char(wanted_species[0]),
                            G_NOGEN | G_IGNORE,
                        );
                    } else {
                        for i in (LOW_PM.0..NUMMONS).map(Species) {
                            let [male, female, neutral] =
                                game.catalog.monster_types[i.index()].names;
                            let named = |name: Option<&str>| name.is_some_and(|n| is(n.as_bytes()));
                            if named(neutral) {
                                o.special = 0;
                            } else if named(male) {
                                level_flags |= CORPSTAT_MALE;
                            } else if named(female) {
                                level_flags |= CORPSTAT_FEMALE;
                            } else {
                                continue;
                            }
                            species = Some(i);
                            break;
                        }
                    }
                    match species {
                        Some(species) => o.corpse_species = i32::from(species.0),
                        None if !not_species_object => {
                            return raise_error(state, "Unknown montype");
                        }
                        None => {}
                    }
                }
                if o.id == STATUE || o.id == FIGURINE || o.id == CORPSE {
                    if table_boolean(state, c"historic", false) {
                        level_flags |= CORPSTAT_HISTORIC;
                    }
                    if table_boolean(state, c"male", false) {
                        level_flags |= CORPSTAT_MALE;
                    }
                    if table_boolean(state, c"female", false) {
                        level_flags |= CORPSTAT_FEMALE;
                    }
                    if level_flags != 0 {
                        o.special = i32::from(level_flags);
                    }
                } else if o.id == EGG {
                    o.special = i32::from(table_boolean(state, c"laid_by_you", false));
                } else if !not_species_object {
                    o.special = 0;
                }
            }

            let merges =
                |game: &Game, id: ObjectTypeId| game.catalog.object_types.types[id.index()].merge;
            let mut quantity_left = if o.id > STRANGE_OBJECT { o.quantity } else { 0 };
            if !game.level_generation.filling_containers.is_empty() {
                o.containment |= SP_OBJ_CONTENT;
            }
            if maybe_contents {
                ffi::lua_getfield(state, 1, c"contents".as_ptr());
                if ffi::lua_type(state, -1) != crate::lua::LUA_TNIL {
                    o.containment |= SP_OBJ_CONTAINER;
                }
            }
            let mut object;
            loop {
                object = match create_object(game, &o, game.level_generation.current_room) {
                    Ok(object) => object,
                    Err(message) => return raise_error(state, message),
                };
                quantity_left -= 1;
                if !(quantity_left > 0 && o.id > STRANGE_OBJECT && !merges(game, o.id)) {
                    break;
                }
            }
            if ffi::lua_type(state, -1) == LUA_TFUNCTION {
                crate::lua::obj::push_lua_object(state, game, object);
                if crate::lua::protected_call(state, 1, 0) != crate::lua::LUA_OK {
                    return ffi::lua_error(state);
                }
            } else {
                ffi::lua_settop(state, -2);
            }
            let game = self::game(state);
            if o.containment & SP_OBJ_CONTAINER != 0 {
                game.level_generation.filling_containers.pop();
            }
            crate::lua::obj::push_lua_object(state, game, object);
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
    room: Option<crate::dungeon::level::RoomHandle>,
) -> Result<Option<crate::game::ObjectId>, &'static str> {
    use nethack_data::tables::ids::{
        COIN_CLASS, MAXOCLASSES, NON_PM, ONAME_LEVEL_DEF, RANDOM_CLASS,
    };
    let named = o.name.is_some();
    let (x, y) = location_coord(game, DRY, room, o.coord);
    let c = if o.class >= 0 { o.class } else { 0 };
    let mut object = if c == 0 {
        game.make_random_object_at(RANDOM_CLASS, x, y, !named)
    } else if o.id != ObjectTypeId(-1) {
        game.make_object_at(o.id, x, y, true, !named)
    } else {
        // Level scripts use the default object class symbols.
        let class = crate::lua::obj::object_class_from_char(c as i8);
        if class == MAXOCLASSES {
            game_panic(format_args!(
                "create_object:  unexpected object class '{}'",
                c as u8 as char
            ));
        }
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
    if o.corpse_species != i32::from(NON_PM.0) {
        let corpse_species = if o.corpse_species == i32::from(NON_PM.0) - 1 {
            game.random_monster_species()
        } else {
            o.corpse_species
        };
        game.set_corpse_species(object, corpse_species);
    }
    if let Some(name) = &o.name {
        object = game.name_object(object, name, ONAME_LEVEL_DEF);
        if game.objects.get(object).kind == nethack_data::tables::ids::SPE_NOVEL {
            let index = game.objects.get(object).corpse_species;
            if let Some((index, _)) = game.catalog.find_novel(&mut game.program, name, index) {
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
    if o.quantity > 0 && game.catalog.object_types.types[object_type.index()].merge {
        game.objects.get_mut(object).quantity = o.quantity;
        game.objects.get_mut(object).weight = game.objects.weight(&game.catalog, object) as u32;
    }
    if o.containment & SP_OBJ_CONTENT == 0
        && game.level_generation.filling_containers.is_empty()
        && let Some(carrier) = game.level_generation.inventory_carrying_monster
    {
        // A monster's custom inventory.
        game.remove_object(object);
        if game.objects.get(object).kind == nethack_data::tables::ids::SADDLE
            && game.monsters.can_saddle(&game.catalog, carrier)
        {
            game.put_saddle_on_monster(Some(object), carrier);
        } else if game.monster_pick_up(carrier, object) {
            // It merged into a stack the monster has, and is gone.
            return Ok(None);
        }
    } else if o.containment & SP_OBJ_CONTENT != 0
        && let Some(&contained) = game.level_generation.filling_containers.last()
    {
        game.remove_object(object);
        match contained {
            Some(contained) => {
                object = game.add_to_container(contained, object);
                game.objects.get_mut(contained).weight =
                    game.objects.weight(&game.catalog, contained) as u32;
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
                    game.objects.artifact_exists(
                        &mut game.catalog,
                        object,
                        &name,
                        false,
                        nethack_data::tables::ids::ONAME_NO_FLAGS,
                    );
                }
                game.free_object_tree(object);
                return Ok(None);
            }
        }
    }
    if o.containment & SP_OBJ_CONTAINER != 0 {
        game.delete_contents(object);
        // C reports deeper nesting with impossible().
        if game.level_generation.filling_containers.len() < MAX_CONTAINMENT {
            game.level_generation.filling_containers.push(Some(object));
        }
    }
    if o.id == STATUE
        && game.topology.is_named(game.hero.level, "medusa")
        && o.corpse_species == i32::from(NON_PM.0)
    {
        // Medusa's statues are petrified monsters: not stone-resistant, and
        // holding the monster's inventory.
        game.medusa_statue(object);
    }
    if o.achievement {
        let hero_level = game.hero.level;
        let (o_id, object_type) = (game.objects.get(object).id, game.objects.get(object).kind);
        let achievements = &mut game.context.action.achievements;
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
        object = game.stack_object(object);
        if o.lit {
            game.begin_burn(object, false);
        }
        if o.buried && game.bury_an_object(object) {
            if let Some(top) = game.level_generation.filling_containers.last_mut() {
                *top = None;
            }
            return Ok(None);
        }
    }
    Ok(Some(object))
}

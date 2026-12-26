// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from sp_lev.c and drawing.c. The Git history
// records each change and its date.
//
// Copyright (c) 1989 by Jean-Christophe Collet
// Copyright (c) Michael Allison 2022.
// Copyright (c) NetHack Development Team 1992.
// NetHack may be freely redistributed.  See license for details.

//! Monsters a level script places: `des.monster()`.
//! C: sp_lev.c
//! C: drawing.c

use super::rooms_and_maps::check_param_table;
use super::{
    AM_SPLEV_RANDOM, BOOL_RANDOM, DRY, HOT, NO_LOC_WARN, SOLID, ScriptCoord, WET, game,
    location_coord, optional_table_string, table_align, table_boolean, table_boolean_or,
    table_coord_at, table_int, table_position,
};
use crate::dungeon::level::ROWNO;
use crate::end_of_game::game_panic;
use crate::game::{Catalog, Game};
use crate::lua::LUA_TFUNCTION;
use crate::lua::ffi;
use crate::lua::{LUA_TSTRING, LUA_TTABLE, raise_error};
use crate::monster::creation::{APPEARANCE_FURNITURE, APPEARANCE_MONSTER, APPEARANCE_OBJECT};
use nethack_data::rng::GameRng;
use nethack_data::support::coord::Coord;
use nethack_data::tables::MonsterCreationFlags;
use nethack_data::tables::Species;
use nethack_data::tables::ids::{LOW_PM, NO_MM_FLAGS, NUMMONS, STRAT_WAITFORU};
use std::ffi::{CStr, c_int};

/// Flags for what inventory a monster gets.
/// C: has_invent
const NO_INVENT: u8 = 0;
const CUSTOM_INVENT: u8 = 0x01;
const DEFAULT_INVENT: u8 = 0x02;

/// A monster a level script asks for.
/// C: monster
struct ScriptMonster {
    id: Species,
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
    creation_flags: MonsterCreationFlags,
}

/// C: sp_lev.c:lspo_monster()
/// C: sp_lev.c:get_table_monclass()
/// C: sp_lev.c:get_table_montype()
/// C: sp_lev.c:spo_end_moninvent()
pub(super) unsafe extern "C" fn des_monster(state: *mut ffi::lua_State) -> c_int {
    crate::lua::guard(state, || {
        // C create_des_coder()
        unsafe { game(state) }.des_coder();
        const NEUTRAL: i32 = 2;
        unsafe {
            let argument_count = ffi::lua_gettop(state);
            let mut m = ScriptMonster {
                id: nethack_data::tables::ids::NON_PM,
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
                    m.id = nethack_data::tables::ids::NON_PM;
                } else {
                    m.class = -1;
                    let (id, gender) = game
                        .catalog
                        .find_monster_type(&mut game.rng, &String::from_utf8_lossy(given));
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
                m.peaceful = table_boolean_or(state, c"peaceful", BOOL_RANDOM);
                m.asleep = table_boolean_or(state, c"asleep", BOOL_RANDOM);
                m.name = optional_table_string(state, c"name")
                    .map(|name| String::from_utf8_lossy(&name).into_owned());
                m.alignment_mask = table_align(state);
                m.female = table_boolean_or(state, c"female", BOOL_RANDOM);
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
                let keep_default_invent = table_boolean_or(state, c"keep_default_invent", -1);
                use nethack_data::tables::ids::{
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
                if let Some(appear_as) = optional_table_string(state, c"appear_as") {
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
                if let Some(id) = optional_table_string(state, c"id") {
                    let game = self::game(state);
                    (m.id, gender) = game
                        .catalog
                        .find_monster_type(&mut game.rng, &String::from_utf8_lossy(&id));
                    if m.id == nethack_data::tables::ids::NON_PM {
                        return raise_error(state, "Unknown monster id");
                    }
                }
                if gender != NEUTRAL {
                    let data = &self::game(state).catalog.monster_types[m.id.index()];
                    if m.female == BOOL_RANDOM || data.is_female() || data.is_male() {
                        m.female = gender;
                    }
                }
                if m.female == BOOL_RANDOM {
                    m.female = 0;
                }
                m.class = match optional_table_string(state, c"class") {
                    Some(class) if class.len() == 1 => i32::from(class[0]),
                    _ => -1,
                };
                ffi::lua_getfield(state, 1, c"inventory".as_ptr());
                if ffi::lua_type(state, -1) != crate::lua::LUA_TNIL {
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
            if m.id != nethack_data::tables::ids::NON_PM && m.class == -1 {
                let symbol = game.catalog.monster_types[m.id.index()].symbol;
                m.class =
                    i32::from(nethack_data::tables::DEF_MONSYMS[symbol as usize].symbol as u8);
            }
            let room = game.level_generation.current_room;
            if let Err(message) = create_monster(game, &m, room) {
                return raise_error(state, message);
            }
            if m.inventory_flags & CUSTOM_INVENT != 0 && ffi::lua_type(state, -1) == LUA_TFUNCTION {
                if crate::lua::protected_call(state, 0, 0) != crate::lua::LUA_OK {
                    return ffi::lua_error(state);
                }
                let game = self::game(state);
                if let Some(monster) = game.level_generation.inventory_carrying_monster.take() {
                    game.monster_wear(monster, true);
                }
            }
        }
        0
    })
}

/// C: drawing.c:def_char_to_monclass()
pub(crate) fn monster_class_from_char(ch: u8) -> i8 {
    (1..nethack_data::tables::ids::MAXMCLASSES)
        .find(|&i| nethack_data::tables::DEF_MONSYMS[i as usize].symbol as u8 == ch)
        .unwrap_or(nethack_data::tables::ids::MAXMCLASSES)
}

impl Catalog {
    /// C: sp_lev.c:pm_to_humidity()
    pub(crate) fn monster_humidity(&self, monster_type: Option<Species>) -> i32 {
        let Some(monster_type) = monster_type else {
            return DRY;
        };
        let monster_type = &self.monster_types[monster_type.index()];
        let mut humidity = DRY;
        if monster_type.symbol == nethack_data::tables::ids::S_EEL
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

    /// The monster type a script names, with its gender: the species' own, or
    /// the name's, or random.
    /// C: sp_lev.c:find_montype()
    fn find_monster_type(&self, rng: &mut GameRng, s: &str) -> (Species, i32) {
        const MALE: i32 = 0;
        const FEMALE: i32 = 1;
        const NEUTRAL: i32 = 2;
        let mut gender = NEUTRAL;
        let (i, _) = crate::monster::monster_type::name_to_monster_plus(s, Some(&mut gender));
        if (LOW_PM.0..NUMMONS).contains(&i.0) {
            let data = &self.monster_types[i.index()];
            let gender = if data.is_male() || data.is_female() {
                if data.is_female() { FEMALE } else { MALE }
            } else if gender == FEMALE {
                FEMALE
            } else if gender == MALE {
                MALE
            } else {
                rng.below(2)
            };
            return (i, gender);
        }
        (nethack_data::tables::ids::NON_PM, NEUTRAL)
    }
}

/// Makes the monster a level script asked for. Errors name C paths that
/// are not ported yet.
/// C: sp_lev.c:create_monster()
/// C macro: align.h:Amask2align()
/// C macro: monst.h:vampshifted()
fn create_monster(
    game: &mut Game,
    m: &ScriptMonster,
    room: Option<crate::dungeon::level::RoomHandle>,
) -> Result<(), &'static str> {
    use nethack_data::tables::ids::{
        G_EXTINCT, G_GONE, G_NOGEN, G_UNIQ, PM_ARCHEOLOGIST, PM_WIZARD,
    };
    let class = if m.class >= 0 {
        monster_class_from_char(m.class as u8)
    } else {
        0
    };
    if class == nethack_data::tables::ids::MAXMCLASSES {
        game_panic(format_args!(
            "create_monster: unknown monster class '{}'",
            m.class as u8 as char
        ));
    }
    let altar_mask =
        game.hero
            .script_alignment_mask(&game.topology, &mut game.rng, m.alignment_mask)?;
    let mut species = if class == 0 {
        None
    } else if m.id != nethack_data::tables::ids::NON_PM {
        let vitals_flags = game.catalog.monster_vitals[m.id.index()].flags;
        if game.catalog.monster_types[m.id.index()]
            .generation_flags
            .intersects(G_UNIQ)
            && vitals_flags.intersects(G_EXTINCT)
        {
            return Ok(());
        }
        (!vitals_flags.intersects(G_GONE)).then_some(m.id)
    } else {
        // A genocided class settles for a random monster.
        game.random_species_of_class(class, G_NOGEN)
    };
    if game.topology.in_mines(game.hero.level)
        && species.is_some_and(|species| {
            game.catalog.monster_types[species.index()].your_race(game.hero_extras.race.self_mask)
        })
        && matches!(
            game.hero_extras.race.species,
            nethack_data::tables::ids::PM_DWARF | nethack_data::tables::ids::PM_GNOME
        )
        && game.rng.below(3) != 0
    {
        species = None;
    }

    let (mut x, mut y);
    if species.is_some() {
        let mut humidity = game.catalog.monster_humidity(species);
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
        && let Some(spot) = game.nearby_position(
            Coord { x, y },
            species.unwrap_or(nethack_data::tables::ids::NON_PM),
        )
    {
        (x, y) = (spot.x, spot.y);
    }
    if let Some(room) = room
        && !game
            .level
            .is_inside_room(room, nethack_data::support::coord::Coord { x, y })
    {
        return Ok(());
    }
    let made = if m.alignment_mask != AM_SPLEV_RANDOM {
        let alignment = match altar_mask & i32::from(crate::display::AM_MASK) {
            0 => crate::game::A_NONE,
            4 => 1,
            mask => mask as i8 - 2,
        };
        game.make_roamer(species, alignment, Coord { x, y }, m.peaceful != 0)
    } else if (PM_ARCHEOLOGIST..=PM_WIZARD).contains(&m.id) {
        game.make_player_monster(m.id, x, y, false)
    } else {
        game.make_monster(species, Coord { x, y }, m.creation_flags)
    };
    let Some(monster) = made else {
        return Ok(());
    };
    if let Some(name) = &m.name {
        game.monsters.name_monster(monster, name);
    }
    if let Some(appear_as) = &m.appearance
        && !game.hero.protected_from_shape_changers()
    {
        let target_monster = game.monsters.get(monster);
        let is_mimic = game.catalog.monster_types[target_monster.species.index()].symbol
            == nethack_data::tables::ids::S_MIMIC;
        let shapechanger = target_monster.shapeshifter_species != nethack_data::tables::ids::NON_PM;
        if is_mimic || (shapechanger && m.appearance_type == APPEARANCE_MONSTER) {
            match m.appearance_type {
                APPEARANCE_FURNITURE => {
                    let found = nethack_data::tables::DEFSYMS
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
                    let found = (0..nethack_data::tables::ids::NUM_OBJECTS as usize).find(|&i| {
                        game.catalog.object_types.types[i].name == Some(appear_as.as_str())
                    });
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
                game.display.block_point(x, y);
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
            && !game.catalog.monster_types[data.index()].is_vampire();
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
        game.level_generation.inventory_carrying_monster = Some(monster);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's def_char_to_monclass() in drawing.c over def_monsyms[]: the first
    /// class whose symbol it is, counted from 1, else MAXMCLASSES (61).
    #[test]
    fn monster_class_symbols_give_their_first_class() {
        for (symbol, class) in [
            (b'a', 1),
            (b'm', 13),
            (b'z', 26),
            (b'A', 27),
            (b'Z', 52),
            (b'@', 53),
            (b' ', 54),
            (b'&', 56),
            (b'~', 59),
            (b']', 60),
            (b'\0', 61),
            (b'1', 61),
        ] {
            assert_eq!(
                monster_class_from_char(symbol),
                class,
                "{:?}",
                char::from(symbol)
            );
        }
    }
}

//! Compatibility-first building blocks for the NetHack 5.0.0 port.

pub mod action_context;
pub mod apply;
pub mod artifact;
pub mod artifact_hits;
pub mod artifact_powers;
pub mod attack_effects;
pub mod attributes;
pub mod bones;
pub mod c_qsort;
pub mod calendar;
pub mod cave_generation;
pub mod combat_damage;
pub mod command;
pub mod container;
pub mod corridor;
pub mod detect;
pub mod digging;
pub mod display;
pub mod dungeon;
pub mod dungeon_init;
pub mod dungeon_overview;
pub mod eat;
pub mod eat_non_food;
pub mod end_of_game;
pub mod engrave;
pub mod engulfing;
pub mod enlightenment;
pub mod erosion;
pub mod explosions;
pub mod flags;
pub mod fountain;
pub mod game;
pub mod game_loop;
pub mod genocide;
pub mod hero_attack;
pub mod hero_form_attacks;
pub mod hero_movement;
pub mod hero_teleport;
pub mod hero_traps;
pub mod ice;
pub mod inventory;
pub mod item_actions;
pub mod level;
pub mod level_change;
pub mod level_followers;
pub mod level_generation;
pub mod light;
pub mod lock;
pub mod look;
pub mod lua;
pub mod lycanthropy;
pub mod maze_generation;
pub mod message;
pub mod mines_and_boulders;
pub mod minions;
pub mod monster;
pub mod monster_attack;
pub mod monster_creation;
pub mod monster_death;
pub mod monster_eating;
pub mod monster_fight;
pub mod monster_growth;
pub mod monster_items;
pub mod monster_missiles;
pub mod monster_mood;
pub mod monster_movement;
pub mod monster_names;
pub mod monster_positions;
pub mod monster_sounds;
pub mod monster_speech;
pub mod monster_spells;
pub mod monster_traits;
pub mod monster_trap;
pub mod monster_trap_effects;
pub mod monster_turn;
pub mod monster_type;
pub mod monster_weapons;
pub mod naming;
pub mod new_hero;
pub mod object;
pub mod object_creation;
pub mod object_names;
pub mod object_types;
mod option_defaults;
pub mod pet;
pub mod pet_attitude;
pub mod pet_movement;
pub mod petrification;
pub mod pick_position;
pub mod pickup;
pub mod player_monster;
pub mod polymorph;
pub mod potion;
pub mod priest;
pub mod quest;
pub mod quest_text;
pub mod rays;
pub mod read;
pub mod region;
pub mod revival;
pub mod rng;
pub mod rogue_level;
pub mod role;
pub mod room_generation;
pub mod rumors;
pub mod save;
pub mod seduction;
pub mod shapechange;
pub mod shop_dealings;
pub mod shop_goods;
pub mod shopkeeper;
pub mod slime_cures;
pub mod sounds;
pub mod special_level;
pub mod special_rooms;
pub mod spell;
pub mod stairs_and_dropping;
pub mod startup;
pub mod statue_traps;
pub mod status_line;
pub mod string_util;
pub mod symbols;
pub mod tables;
pub mod teleport;
pub mod theft;
pub mod throw;
pub mod thrown_potion;
pub mod timer;
pub mod tools_on_monsters;
pub mod trap;
pub mod unported_monsters;
pub mod util;
pub mod vault;
pub mod vision;
pub mod wand_effects;
pub mod weapon;
pub mod wear;
pub mod wield;
pub mod window;
pub mod window_helpers;
pub mod wizard_of_yendor;
pub mod worm;
pub mod worn;
pub mod write;
pub mod zap;

/// C `coordxy` (`global.h`): a map coordinate or distance, `int16_t`.
pub type Coordxy = i16;
/// C `xint8` (`global.h`): a small signed value, `int8_t`. 5.0.0 replaced
/// the old `xchar` with this and `coordxy`.
pub type XInt8 = i8;
/// C `xint16` (`global.h`): a signed value, `int16_t`.
pub type XInt16 = i16;

/// The pinned upstream `dat/` directory that `just reference` prepares.
pub const REFERENCE_DAT_DIR: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/reference/NetHack-5.0.0/dat");

/// The proptest settings for this crate's property tests. Miri runs them
/// about a thousand times slower and its isolation forbids the file access
/// that saves failing cases, so under Miri they run few cases and save none.
#[cfg(test)]
pub(crate) fn proptest_config() -> proptest::prelude::ProptestConfig {
    let default = proptest::prelude::ProptestConfig::default();
    if cfg!(miri) {
        proptest::prelude::ProptestConfig {
            cases: 2,
            failure_persistence: None,
            ..default
        }
    } else {
        default
    }
}

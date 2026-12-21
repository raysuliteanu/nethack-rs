// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from global.h. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2006.
// NetHack may be freely redistributed.  See license for details.

//! Compatibility-first building blocks for the NetHack 5.0.0 port.

pub mod action_context;
pub mod apply;
pub mod artifact;
pub mod artifact_hits;
pub mod artifact_invocation;
pub mod artifact_powers;
pub mod attack_effects;
pub mod attributes;
pub mod ball_and_chain;
pub mod bones;
pub mod c_qsort;
pub mod calendar;
pub mod cave_generation;
pub mod chronicle;
pub mod colors;
pub mod combat_damage;
pub mod command;
pub mod command_help;
pub mod configuration;
pub mod container;
pub mod context_menus;
pub mod corridor;
pub mod data_library;
pub mod detect;
pub mod detection;
pub mod digging;
pub mod discoveries;
pub mod display;
pub mod drawbridge;
pub mod dump_log;
pub mod dungeon;
pub mod dungeon_init;
pub mod dungeon_overview;
pub mod eat;
pub mod eat_non_food;
pub mod elemental_planes;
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
pub mod glyph_customization;
pub mod hero_attack;
pub mod hero_form_attacks;
pub mod hero_liquids;
pub mod hero_movement;
pub mod hero_selection;
pub mod hero_teleport;
pub mod hero_throwing;
pub mod hero_traps;
pub mod holding_traps;
pub mod hurtling;
pub mod ice;
pub mod inventory;
pub mod invocation;
pub mod item_actions;
pub mod key_bindings;
pub mod kicking;
pub mod level;
pub mod level_change;
pub mod level_followers;
pub mod level_generation;
pub mod light;
pub mod lock;
pub mod look;
pub mod look_lists;
pub mod lua;
pub mod lycanthropy;
pub mod mail;
pub mod maze_generation;
mod menu_styles;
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
pub mod music;
pub mod naming;
pub mod new_hero;
pub mod object;
pub mod object_creation;
pub mod object_names;
pub mod object_types;
mod option_defaults;
pub mod options;
pub mod pet;
pub mod pet_attitude;
pub mod pet_movement;
pub mod petrification;
pub mod pick_position;
pub mod pickup;
pub mod player_monster;
pub mod playground;
pub mod polymorph;
pub mod polymorph_abilities;
pub mod potion;
pub mod prayer;
pub mod priest;
pub mod program_start;
pub mod quest;
pub mod quest_text;
pub mod rays;
pub mod read;
pub mod region;
pub mod regular_expression;
pub mod restore;
pub mod revival;
pub mod rng;
pub mod rogue_level;
pub mod role;
pub mod room_generation;
pub mod rumors;
pub mod save;
pub mod save_header;
pub mod save_layout;
pub mod save_structs;
pub mod score_file;
pub mod seduction;
pub mod shapechange;
pub mod shop_dealings;
pub mod shop_goods;
pub mod shopkeeper;
pub mod sitting;
pub mod slime_cures;
pub mod sounds;
pub mod special_level;
pub mod special_rooms;
pub mod spell;
pub mod stairs_and_dropping;
pub mod startup;
pub mod statue_traps;
pub mod status_line;
pub mod steed;
pub mod string_util;
pub mod symbols;
pub mod system_options;
pub mod tables;
pub mod teleport;
pub mod terminal;
pub mod terrain_wishes;
pub mod theft;
pub mod thrown_potion;
pub mod timer;
pub mod tools_on_monsters;
pub mod trap;
pub mod tributes;
pub mod unix;
pub mod untrap;
pub mod util;
pub mod vault;
pub mod version;
pub mod vision;
pub mod wand_effects;
pub mod weapon;
pub mod wear;
pub mod wield;
pub mod window;
pub mod window_helpers;
pub mod wishing;
pub mod wizard_commands;
pub mod wizard_of_yendor;
pub mod wizard_reports;
pub mod worm;
pub mod worn;
pub mod write;
pub mod zap;

/// A map coordinate or distance, `int16_t`.
/// C: coordxy
pub type Coordxy = i16;
/// A small signed value, `int8_t`. 5.0.0 replaced the old `xchar` with this
/// and `coordxy`.
/// C: xint8
pub type XInt8 = i8;
/// A signed value, `int16_t`.
/// C: xint16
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

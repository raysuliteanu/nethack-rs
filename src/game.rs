// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from decl.c, you.h, context.h, calendar.c,
// monst.c, objects.c, mkobj.c, allmain.c and dungeon.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2009.
// Copyright (c) Robert Patrick Rankin, 2016.
// Copyright (c) Michael Allison, 2006.
// Copyright (c) Michael Allison, 2007.
// Copyright (c) Robert Patrick Rankin, 1991
// Copyright (c) Mike Threepoint, 1989.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! The game context: the engine state that C keeps in globals
//! ([ADR 0004](../docs/adr/0004-game-state-model.md)).
//!
//! Ported functions take `&mut Game` and must not hold a borrow of one field
//! across a call into another subsystem. Leaf helpers that only need a few
//! fields, such as level generation, take those fields directly.
//! C: decl.c
//! C: you.h
//! C: context.h

use std::path::Path;

use crate::dungeon::level::{Coord, Level};
use crate::dungeon::{DungeonError, DungeonTopology, LevelAddress};
use crate::hero::role::{NUM_ROLES, QuestStatus, RoleFilter};
use crate::lua::LuaEngine;
use crate::monster::MonsterStore;
use crate::object::ObjectStore;
use crate::object::types::ObjectTypes;
use crate::rng::{GamePhase, GameRng};
use crate::tables::ObjectTypeId;
use crate::tables::Species;
use crate::tables::ids::G_NOCORPSE;
use crate::tables::{MONSTERS, MonsterType, RACES, ROLES, Race, Role};

/// An object's identity: C `o_id`. Objects refer to each other by id
/// rather than by pointer ([ADR 0004](../docs/adr/0004-game-state-model.md)).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ObjectId(pub u32);

/// A monster's identity: C `m_id` (ADR 0004).
///
/// The `u32` fields that refer to a monster or an object by id, with 0 for
/// none (`leader_id`, `thief_id`, the `ActionContext` ids, ...), stay
/// integers rather than `Option<MonsterId>` or `Option<ObjectId>`: C
/// compares them with ids directly, and a save may hold a monster or an
/// object with id 0, which then matches.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MonsterId(pub u32);

/// The hero. Fields are added as the code that reads them is ported. The
/// default is C's zeroed `u`.
/// C: struct you
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Hero {
    /// The level the hero is on.
    /// C: u.uz
    pub level: LevelAddress,
    /// C: u.ux, u.uy
    pub position: Coord,
    /// The experience level.
    /// C: u.ulevel
    pub experience_level: i32,
    /// C: u.ualign
    pub alignment: HeroAlignment,
    /// C: u.uhave
    pub special_items: HeroSpecialItems,
    /// The hero's current and original alignments,
    /// which `u_init()` sets.
    /// C: u.ualignbase
    pub base_alignments: [i8; 2],
    /// The hero's original monster type, which `u_init()`
    /// sets from the role.
    /// C: u.umonster
    pub original_species: Species,
    /// The hero's maximum magical energy.
    /// C: u.uenmax
    pub max_energy: i32,
    /// The level the hero entered the tutorial from, where
    /// its magic portals lead; zero if none.
    /// C: u.ucamefrom
    pub came_from: LevelAddress,
    /// The hero's current monster type.
    /// C: u.umonnum
    pub current_species: Species,
    /// The base values.
    /// C: u.acurr
    pub attributes: crate::hero::attributes::Attributes,
    /// C: u.aexe
    pub attribute_exercise: crate::hero::attributes::Attributes,
    /// C: u.abon
    pub attribute_bonus: crate::hero::attributes::Attributes,
    /// C: u.amax
    pub attribute_max: crate::hero::attributes::Attributes,
    /// C: u.atemp
    pub attribute_temporary: crate::hero::attributes::Attributes,
    /// C: u.atime
    pub attribute_timeouts: crate::hero::attributes::Attributes,
    /// Hit points.
    /// C: u.uhp
    pub hit_points: i32,
    /// C: u.uhpmax
    pub max_hit_points: i32,
    /// C: u.uhppeak
    pub peak_hit_points: i32,
    /// Magical energy (`max_energy` is above).
    /// C: u.uen
    pub energy: i32,
    /// C: u.uenpeak
    pub peak_energy: i32,
    /// What each level gain added to `max_hit_points` and `max_energy`.
    /// C: u.uhpinc
    pub hit_point_increases: [i16; crate::tables::ids::MAXULEV],
    /// C: u.ueninc
    pub energy_increases: [i16; crate::tables::ids::MAXULEV],
    /// The hero's properties, by `prop_types` index.
    /// C: u.uprops
    pub properties: crate::hero::attributes::Properties,
    /// The options that change how the game starts.
    /// C: u.uroleplay
    pub roleplay: crate::hero::new_hero::RoleplayOptions,
    /// The level of the previous turn, and where a level change takes the
    /// hero.
    /// C: u.uz0
    pub previous_level: LevelAddress,
    /// C: u.utolev
    pub destination_level: LevelAddress,
    /// The hero changed position this move.
    /// C: u.umoved
    pub moved: bool,
    /// How many times the hero has died.
    /// C: u.umortality
    pub deaths: i32,
    /// What the hero rises as after death. An integer, not a
    /// [`crate::tables::Species`]: besides a species it holds three markers
    /// (`NON_PM`, `LEAVES_STATUE`, `LEAVES_NO_CORPSE`) that callers order
    /// against `LOW_PM`.
    /// C: u.ugrave_arise
    pub rises_as: i16,
    /// The lycanthropy the hero has, or `NON_PM`: not an `Option`, as
    /// callers order it against `LOW_PM`.
    /// C: u.ulycn
    pub lycanthropy: Species,
    /// The highest experience level reached.
    /// C: u.ulevelmax
    pub max_experience_level: i32,
    /// C: u.ulevelpeak
    pub peak_experience_level: i32,
    /// Unused skill slots.
    /// C: u.weapon_slots
    pub skill_slots: i32,
    /// The skills advanced, in order.
    /// C: u.skills_advanced, u.skill_record[]
    pub skills_advanced: i32,
    pub skill_record: crate::hero::new_hero::SkillRecord,
    /// Nutrition and hunger state.
    /// C: u.uhunger
    pub nutrition: i32,
    /// C: u.uhs
    pub hunger_state: u32,
    /// Turns until prayer is safe; `u.ublessed`: divine
    /// protection.
    /// C: u.ublesscnt
    pub prayer_timeout: i32,
    /// C: u.ublessed
    pub divine_protection: i32,
    /// C: u.nv_range
    pub night_vision_range: i32,
    pub xray_range: i32,
    /// C: u.unblind_telepat_range
    pub unblind_telepathy_range: i32,
    /// `RIGHT_HANDED` or `LEFT_HANDED`.
    /// C: u.uhandedness
    pub handedness: u8,
    /// Bonuses to hit and to damage.
    /// C: u.uhitinc
    pub to_hit_bonus: i8,
    /// C: u.udaminc
    pub damage_bonus: i8,
    /// Protection from the protection spell.
    /// C: u.uspellprot
    pub spell_protection: u8,
    /// The vampire the hero is when shapeshifted, or `NON_PM`: not an
    /// `Option`, as callers order it against `LOW_PM`.
    /// C: gy.youmonst.cham
    pub shapeshifter_species: Species,
    /// The saved copy of `shapeshifter_species`, so `NON_PM` if none as
    /// that field is.
    /// C: u.mcham
    pub vampire_species: Species,
    /// How long and in what the hero is stuck.
    /// C: u.utrap
    pub trap_turns: u32,
    /// C: u.utraptype
    pub trap_type: crate::dungeon::trap::HeroHold,
    /// The gold the hero started with.
    /// C: u.umoney0
    pub starting_gold: i64,
    /// Fighting with two weapons.
    /// C: u.twoweap
    pub two_weapon: bool,
    /// C: u.weapon_skills
    pub weapon_skills: crate::hero::new_hero::Skills,
    /// Armor class.
    /// C: u.uac
    pub armor_class: i8,
    /// C: u.uconduct
    pub conduct: crate::monster::pet::Conduct,
    /// Luck, and the bonus from a luckstone.
    /// C: u.uluck
    pub luck: i8,
    /// C: u.moreluck
    pub luck_bonus: i8,
    /// Room numbers (plus `ROOMOFFSET`), NUL-terminated.
    /// C: u.urooms
    pub rooms: crate::hero::movement::RoomString,
    /// C: u.urooms0
    pub previous_rooms: crate::hero::movement::RoomString,
    /// C: u.uentered
    pub entered_rooms: crate::hero::movement::RoomString,
    /// C: u.ushops
    pub shops: crate::hero::movement::RoomString,
    /// C: u.ushops0
    pub previous_shops: crate::hero::movement::RoomString,
    /// C: u.ushops_entered
    pub entered_shops: crate::hero::movement::RoomString,
    /// C: u.ushops_left
    pub left_shops: crate::hero::movement::RoomString,
    /// Movement points left this turn.
    /// C: u.umovement
    pub movement: i16,
    /// The speed of the form the hero last took.
    /// C: gy.youmonst.data
    pub form_speed: i32,
    /// The hero's previous position.
    /// C: u.ux0, u.uy0
    pub previous_position: Coord,
    /// Experience points.
    /// C: u.uexp
    pub experience: i64,
    /// The score's experience component.
    /// C: u.urexp
    pub score_experience: i64,
    /// The hero is engulfed by, or stuck to (or holding), a monster.
    /// C: u.uswallow
    pub swallowed: bool,
    /// C: u.ustuck
    pub stuck_to: Option<MonsterId>,
    /// How long until the engulfer lets go, or digests the hero.
    /// C: u.uswldtim
    pub swallow_turns: u32,
    /// The monster the hero rides.
    /// C: u.usteed
    pub steed: Option<MonsterId>,
    /// The ids of both while their level is being saved or restored.
    /// C: u.ustuck_mid
    pub saved_stuck_to: Option<MonsterId>,
    /// C: u.usteed_mid
    pub saved_steed: Option<MonsterId>,
    /// The hero is under water, buried, or hiding.
    /// C: u.uinwater
    pub underwater: bool,
    /// C: u.uburied
    pub buried: bool,
    /// C: u.uundetected
    pub undetected: bool,
    /// The ball and chain the blind hero has felt
    /// (`BC_BALL`, `BC_CHAIN`).
    /// C: u.bc_felt
    pub ball_and_chain_felt: u8,
    /// Which of them is on top, and the glyphs remembered under each, while
    /// the hero is blind.
    /// C: u.bc_order
    pub ball_order: crate::hero::ball_and_chain::BallOrder,
    /// C: u.bglyph
    pub glyph_under_ball: i32,
    /// C: u.cglyph
    pub glyph_under_chain: i32,
    /// The direction of the hero's current command.
    /// C: u.dx, u.dy, u.dz
    pub dx: i32,
    pub dy: i32,
    pub dz: i32,
    /// Events that have happened to the hero.
    /// C: u.uevent
    pub events: HeroEvents,
    /// Praying; nothing can hurt the hero.
    /// C: u.uinvulnerable
    pub invulnerable: bool,
    /// The turn the hero fell asleep, or 0.
    /// C: u.usleep
    pub fell_asleep_at: i64,
    /// How far running has turned the hero
    /// (`look_around()`).
    /// C: u.last_str_turn
    pub running_turn: i32,
    /// A pending level change's `UTOTYPE_*` flags, or 0.
    /// C: u.utotype
    pub level_change_flags: i32,
    /// Turns spent in a vault.
    /// C: u.uinvault
    pub vault_turns: i32,
    /// How often the hero's touch will confuse monsters.
    /// C: u.umconf
    pub confusing_touch: u32,
    /// `SICK_*` bits.
    /// C: u.usick_type
    pub sickness_type: u32,
    /// Blessed food detection smells out bad food.
    /// C: u.uedibility
    pub senses_edibility: bool,
    /// Turns of cream pie on the face.
    /// C: u.ucreamed
    pub creamed: u32,
    /// Turns until the Wizard makes trouble again, after his first death.
    /// C: u.udg_cnt
    pub intervention_countdown: u32,
    /// Turns until the protection spell weakens, and the period it weakens
    /// at.
    /// C: u.usptime
    pub spell_protection_timeout: u32,
    /// C: u.uspmtime
    pub spell_protection_period: u32,
    /// Turns the steed keeps galloping.
    /// C: u.ugallop
    pub gallop_turns: i64,
    /// Turns ridden since riding last trained the skill.
    /// C: u.urideturns
    pub riding_turns: i32,
    /// Turns left in a polymorphed form.
    /// C: u.mtimedone
    pub polymorph_turns_left: i32,
    /// The attributes and sex to go back to when the form ends.
    /// C: u.macurr
    pub own_attributes: crate::hero::attributes::Attributes,
    /// C: u.mamax
    pub own_attribute_max: crate::hero::attributes::Attributes,
    /// C: u.mfemale
    pub own_female: bool,
    /// What the hero poses as (`APPEARANCE_*` and, for that, an index).
    /// C: gy.youmonst.m_ap_type
    pub appearance_type: u8,
    /// C: gy.youmonst.mappearance
    pub appearance: u32,
    /// Hit points in a polymorphed form.
    /// C: u.mh
    pub polymorph_hit_points: i32,
    /// C: u.mhmax
    pub polymorph_max_hit_points: i32,
    /// How angry the hero's god is.
    /// C: u.ugangr
    pub god_anger: i32,
    /// The artifacts and such that the hero's god has given them.
    /// C: u.ugifts
    pub gifts: i32,
    /// Where travel goes.
    /// C: u.tx, u.ty
    pub travel_goal: Coord,
    /// When the hero was last cured of lycanthropy.
    /// C: u.ucleansed
    pub cleansed_at: i64,
    /// The achievements (`ACH_*`) in the order reached;
    /// C ends the list with a zero.
    /// C: u.uachieved[]
    pub achievements: [i8; 32],
}

/// What has happened to the hero, a set of bitfields.
/// C: struct u_event
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HeroEvents {
    pub minor_oracle: bool,
    pub major_oracle: bool,
    pub read_tribute: bool,
    /// C: u.uevent.qcalled
    pub quest_called: bool,
    /// C: u.uevent.qexpelled
    pub quest_expelled: bool,
    /// C: u.uevent.qcompleted
    pub quest_completed: bool,
    /// Two bits.
    /// C: u.uevent.uheard_tune
    pub heard_tune: u8,
    /// C: u.uevent.uopened_dbridge
    pub opened_drawbridge: bool,
    pub invoked: bool,
    pub gehennom_entered: bool,
    /// Two bits.
    /// C: u.uevent.uhand_of_elbereth
    pub hand_of_elbereth: u8,
    /// C: u.uevent.udemigod
    pub demigod: bool,
    /// C: u.uevent.uvibrated
    pub felt_vibration: bool,
    pub ascended: bool,
    pub amulet_wish: bool,
}

/// The hero's alignment.
/// C: struct align
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HeroAlignment {
    /// `A_CHAOTIC` (-1), `A_NEUTRAL` (0) or `A_LAWFUL` (1).
    /// C: type
    pub kind: i8,
    /// The alignment record.
    /// C: record
    pub record: i32,
    /// How often the hero has abused the alignment.
    /// C: abuse
    pub abuse: u32,
}

/// No alignment, as of an altar to Moloch or an artifact (an `aligntyp`).
/// C: A_NONE
pub(crate) const A_NONE: i8 = -128;
/// C: A_CHAOTIC
pub(crate) const A_CHAOTIC: i8 = -1;
/// C: A_NEUTRAL
pub(crate) const A_NEUTRAL: i8 = 0;
/// C: A_LAWFUL
pub(crate) const A_LAWFUL: i8 = 1;

/// The special items the hero carries.
/// C: struct u_have
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HeroSpecialItems {
    pub amulet: bool,
    pub bell: bool,
    pub book: bool,
    pub menorah: bool,
    /// C: u.uhave.questart
    pub quest_artifact: bool,
}

/// The size of `struct tribute_info`, which C saves in the context as
/// `tribute_size` so that later versions can skip the tribute data.
pub const TRIBUTE_INFO_C_SIZE: usize = 16;

bitflags::bitflags! {
    /// What has become of a monster type: the `G_KNOWN`, `G_GENOD`,
    /// `G_EXTINCT` and `G_GONE` constants in [`crate::tables::ids`],
    /// [`STATUS_NO_CORPSE`] and `MV_KNOWS_EGG`. Saved; a save can hold other
    /// bits, which are kept.
    /// C: mvitals.mvflags
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct SpeciesStatus: u8 {
        const _ = !0;
    }
}

/// The type leaves no corpse: its generation flags' `G_NOCORPSE`, which C
/// copies into the status at the start of a game and sets on genocide.
/// C: G_NOCORPSE
pub(crate) const STATUS_NO_CORPSE: SpeciesStatus =
    SpeciesStatus::from_bits_retain(G_NOCORPSE.bits() as u8);

/// What the game has recorded about one monster type.
/// C: struct mvitals
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MonsterVitals {
    /// How many were created and killed (at most 255).
    /// C: born, died
    pub born: u8,
    pub died: u8,
    /// C: mvflags
    pub flags: SpeciesStatus,
    /// C: seen_close
    pub seen_up_close: bool,
    pub photographed: bool,
}

/// Which parts of the screen need updating.
/// C: disp
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct DisplayState {
    /// Redo the status lines, all of them, or only the time.
    /// C: disp.botl
    pub(crate) update_status: bool,
    /// C: disp.botlx
    pub(crate) redraw_status: bool,
    /// C: disp.time_botl
    pub(crate) update_status_time: bool,
}

/// The ids of the game's windows; `WindowId::ERROR` until created.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct GameWindows {
    pub(crate) message: crate::interface::window::WindowId,
    pub(crate) status: crate::interface::window::WindowId,
    pub(crate) map: crate::interface::window::WindowId,
    /// C: WIN_INVEN
    pub(crate) inventory: crate::interface::window::WindowId,
}

impl Default for GameWindows {
    fn default() -> Self {
        use crate::interface::window::WindowId;
        Self {
            message: WindowId::ERROR,
            status: WindowId::ERROR,
            map: WindowId::ERROR,
            inventory: WindowId::ERROR,
        }
    }
}

/// Where the program is in its run.
/// C: program_state
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProgramState {
    /// What the next key is read for.
    /// C: input_state
    pub(crate) input_state: crate::command::InputState,
    /// The game has started its main loop.
    /// C: in_moveloop
    pub in_move_loop: bool,
    /// The screen is being redrawn.
    /// C: in_docrt
    pub(crate) redrawing: bool,
    /// The game has started.
    /// C: something_worth_saving
    pub(crate) something_worth_saving: bool,
    /// A new game is past where a restore would have loaded its save file.
    /// C: beyond_savefile_load
    pub(crate) beyond_savefile_load: bool,
    /// The game has ended.
    /// C: gameover
    pub(crate) game_over: bool,
    /// The player wants no more output now that the game has ended.
    /// C: stopprint
    pub(crate) output_stopped: bool,
    /// The terminal is gone.
    /// C: done_hup
    pub(crate) hung_up: bool,
    /// The player is choosing the hero.
    /// C: in_role_selection
    pub(crate) in_role_selection: bool,
    /// A line of text is being asked for.
    /// C: in_getlin
    pub(crate) in_get_line: bool,
    /// Which part of a saved game is being read, if any.
    /// C: restoring
    pub(crate) restoring: Restoring,
    /// The game is being saved, so the screen is left alone.
    /// C: saving
    pub(crate) saving: bool,
    /// The game is over and being reported, so signals stop the report.
    pub(crate) ending: bool,
    /// The program has failed and is ending.
    /// C: panicking
    pub(crate) failing: bool,
    /// The save file is the one written when the program failed.
    pub(crate) error_save: bool,
}

/// The steps of restoring a saved game.
/// C: enum restore_stages
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Restoring {
    #[default]
    No,
    /// C: REST_GSTATE
    GameState,
    /// The other levels go to their files.
    /// C: REST_LEVELS
    Levels,
    /// C: REST_CURRENT_LEVEL
    CurrentLevel,
}

/// A callback run before each key is read (`Game::input_hook`).
pub type InputHook = Box<dyn FnMut(&mut Game)>;

/// A callback run when the game is over (`Game::end_hook`).
pub type EndHook = Box<dyn FnOnce(&mut Game)>;

/// A callback run when a save or bones file has been written
/// (`Game::saved_file_hook`).
pub type SavedFileHook = Box<dyn FnMut(crate::persistence::save_layout::SaveDescription)>;

/// Why a new game could not start.
#[derive(Debug, thiserror::Error)]
pub enum NewGameError {
    #[error(transparent)]
    Dungeon(#[from] DungeonError),
    #[error(transparent)]
    Lua(#[from] crate::lua::LuaError),
    #[error(transparent)]
    Level(#[from] crate::level_generation::LevelGenerationError),
}

/// Which messages tell of changes on the map.
/// C: struct accessibility_data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Accessibility {
    /// Tell when the hero notices a monster.
    /// C: mon_notices
    pub(crate) monster_notices: bool,
    /// For now, do not, if this is not 0.
    /// C: mon_notices_blocked
    pub(crate) notices_blocked: i32,
    /// C: mon_movement
    pub(crate) monster_movement: bool,
    /// C: glyph_updates
    pub(crate) map_changes: bool,
}

/// All engine state. Fields are added as the C state they hold is ported.
pub struct Game {
    /// The core and display streams of C `rnd.c`.
    pub rng: GameRng,
    /// The dungeons, branches and special levels, and the tune.
    /// C: svd.dungeons, svb.branches, svs.sp_levchn
    pub topology: DungeonTopology,
    /// The active level.
    /// C: svl.level
    pub level: Level,
    /// C: u
    pub hero: Hero,
    /// The options saved with the game.
    /// C: flags
    pub flags: crate::flags::Flags,
    /// The options of this session only.
    /// C: iflags
    pub instance_flags: crate::flags::InstanceFlags,
    /// C: svc.context
    pub action_context: crate::action_context::ActionContext,
    /// The turn counter.
    /// C: svm.moves
    pub moves: i64,
    /// The object types, with each class's first entry and total
    /// probability.
    /// C: objects
    pub object_types: ObjectTypes,
    /// The monster types; `role_init()` changes the quest
    /// monsters for each game.
    /// C: mons[]
    pub monster_types: Vec<MonsterType>,
    /// One per monster type.
    /// C: svm.mvitals
    pub monster_vitals: Vec<MonsterVitals>,
    /// The hero's role and race, which `role_init()` copies from the tables
    /// and adjusts.
    /// C: gu.urole
    pub role: Role,
    /// C: gu.urace
    pub race: Race,
    /// C: svq.quest_status
    pub quest_status: QuestStatus,
    /// The player's name.
    /// C: svp.plname
    pub player_name: String,
    /// The role name, or what the player gave for it.
    /// C: svp.pl_character
    pub role_name: String,
    /// C: gr.rfilter
    pub role_filter: RoleFilter,
    /// Every object and monster, by id; the lists below and in `Level`
    /// link them.
    pub objects: ObjectStore,
    pub monsters: MonsterStore,
    /// The hero's inventory.
    /// C: gi.invent
    pub inventory: Option<ObjectId>,
    /// The hero's worn and wielded objects.
    /// C: uarm
    pub worn: crate::object::worn::HeroWorn,
    /// The spells the hero knows.
    /// C: svs.spl_book
    pub spellbook: Vec<crate::hero::new_hero::KnownSpell>,
    /// The last inventory letter given, as 0..51.
    /// C: gl.lastinvnr
    pub last_inventory_letter: i32,
    /// .`gn.nocreate4`: types `initial_inventory()` must not make.
    /// C: gn.nocreate
    pub(crate) no_create_types: [ObjectTypeId; 4],
    /// The wielded object is not a melee weapon.
    /// C: gu.unweapon
    pub(crate) wielding_non_weapon: bool,
    /// The longest rank title of the role.
    /// C: gm.mrank_sz
    pub max_rank_title_length: i32,
    /// The hero's weight capacity as last computed.
    /// C: gw.wc
    pub(crate) weight_capacity: i32,
    /// C: gl.loot_reset_justpicked
    pub(crate) loot_reset_just_picked: bool,
    /// The `pettype` option: `c`, `d`, `h`, `n` or unset.
    /// C: gp.preferred_pet
    pub preferred_pet: u8,
    /// C: gd.dogname
    pub(crate) dog_name: String,
    /// C: gc.catname
    pub(crate) cat_name: String,
    /// C: gh.horsename
    pub(crate) horse_name: String,
    /// C: gp.petname_used
    pub pet_name_used: i32,
    /// Where a thrown, zapped or kicked thing is now.
    /// C: gb.bhitpos
    pub(crate) projectile_position: crate::dungeon::level::Coord,
    /// An attack hit a long worm's tail, not its head.
    /// C: gn.notonhead
    pub(crate) not_on_head: bool,
    /// The clock, in seconds since the epoch. Whoever sets the game up may
    /// fix it (`StartupOptions::birthday`), so that a new game reads the same
    /// moment throughout; the program refreshes it from its input hook.
    /// C: calendar.c:getnow()
    pub(crate) now: i64,
    /// The hero's load level when last told.
    /// C: go.oldcap
    pub(crate) last_encumbrance: i32,
    /// The starting gear is being put on.
    /// C: gi.initial_don
    pub(crate) donning_initial_gear: bool,
    /// C: gd.defer_see_monsters
    pub(crate) defer_see_monsters: bool,
    /// The hero's trail.
    /// C: utrack
    pub(crate) hero_track: [crate::dungeon::level::Coord; crate::game_loop::UTSZ],
    /// C: utcnt
    pub(crate) hero_track_count: i32,
    /// C: utpnt
    pub(crate) hero_track_index: i32,
    /// The window port, and the ids of the game's windows.
    /// C: WIN_MESSAGE, WIN_STATUS, WIN_MAP, WIN_INVEN
    pub window: Box<dyn crate::interface::window::WindowPort>,
    pub(crate) windows: GameWindows,
    /// Called each time the game is about to read a key, and again while
    /// the window port's input has ended inside a prompt; the hook may give
    /// the port more input or end the process (ADR 0011).
    pub input_hook: Option<InputHook>,
    /// What the hero knows of the levels they have been on, by dungeon and
    /// level.
    /// C: svm.mapseenchn
    pub(crate) seen_levels: std::collections::BTreeMap<
        crate::dungeon::LevelAddress,
        crate::dungeon::overview::SeenLevel,
    >,
    /// `input_hook` is being called because the window port's input ended
    /// inside a prompt.
    pub prompt_waits: bool,
    /// Called when the game is over, after the last of its output; the hook
    /// is to end the process, as C exits there (ADR 0011); if it returns,
    /// the game panics.
    pub end_hook: Option<EndHook>,
    /// The name of the dumplog, with "%" and a letter for what differs from
    /// game to game; none if there is to be no dumplog.
    /// C: sysopt.dumplogfile
    pub(crate) dump_log_format: Option<String>,
    /// The dumplog being written, once the game has ended.
    pub(crate) dump_log: Option<crate::interface::dump_log::DumpLog>,
    /// The message state (`pline.c`).
    pub(crate) message_state: crate::interface::message::MessageState,
    /// The status lines' state (`botl.c`).
    pub(crate) status_lines: Box<crate::interface::status_line::StatusLines>,
    /// What the map window shows. A window port can share it.
    /// C: gg.gbuf
    pub glyph_buffer: std::rc::Rc<std::cell::RefCell<crate::display::GlyphBuffer>>,
    /// `flush_screen()` is running.
    /// C: flushing
    pub(crate) flushing: bool,
    /// The hero's vision (`vision.c`'s state and C `gv.viz_array`).
    pub vision: Box<crate::display::vision::Vision>,
    /// C: disp
    pub(crate) display_state: DisplayState,
    pub program_state: ProgramState,
    /// Objects moving to another level, and used-up objects on a shop bill.
    /// C: gm.migrating_objs
    pub migrating_objects: Option<ObjectId>,
    /// C: gb.billobjs
    pub(crate) bill_objects: Option<ObjectId>,
    /// Monsters moving to another level, and those following the hero
    /// there.
    /// C: gm.migrating_mons
    pub migrating_monsters: Option<MonsterId>,
    /// C: gm.mydogs
    pub(crate) following_pets: Option<MonsterId>,
    /// In timeout order.
    /// C: gt.timer_base
    pub timers: Vec<crate::timer::Timer>,
    /// C: svt.timer_id
    pub next_timer_id: u64,
    /// Each dungeon's themed-room Lua state, kept
    /// from the first level that loads it.
    /// C: gl.luathemes[]
    pub(crate) lua_themes: Vec<Option<crate::lua::LuaThemes>>,
    /// The core Lua state, kept from `new_game()` until
    /// the game ends; `core_callbacks_available` (`nhlua.c`) marks the
    /// `nhcore` callbacks still worth looking up.
    /// C: gl.luacore
    pub(crate) lua_core: Option<crate::lua::core_state::LuaCore>,
    /// C: nhcore_call_available
    pub core_callbacks_available: [bool; crate::lua::core_state::NUM_NHCORE_CALLS],
    /// The start of this game's level file names, if the number of games is
    /// limited: "alock" for the first of them.
    /// C: gl.lock, if gl.locknum
    pub(crate) numbered_lock: Option<String>,
    /// The game that the tutorial interrupts.
    pub(crate) stored_game: Option<Box<crate::lua::core_state::StoredGame>>,
    /// How many callbacks Lua registered for each `NHCB_*` event.
    /// C: nhcb_counts
    pub core_callback_counts: [i32; crate::lua::core_state::NUM_NHCB],
    /// The key bindings.
    /// C: gc.Cmd
    pub(crate) key_bindings: crate::command::KeyBindings,
    /// The artifacts of this game.
    pub artifacts: crate::object::artifact::Artifacts,
    /// A level is being made.
    /// C: gi.in_mklev
    pub making_level: bool,
    /// C: gi.in_mk_themerooms
    pub(crate) making_themed_rooms: bool,
    /// C: gt.themeroom_failed
    pub(crate) themed_room_failed: bool,
    /// Wizard mode.
    /// C: wizard
    pub wizard_mode: bool,
    /// The room whose contents callback is running.
    /// C: gc.coder->croom
    pub(crate) current_room: Option<crate::dungeon::level::RoomRef>,
    /// A corpse being made may rise as a zombie.
    /// C: gz.zombify
    pub(crate) zombify: bool,
    /// What dying monsters keep for the length of a call.
    pub(crate) death_state: crate::monster::death::DeathState,
    /// What C keeps in globals while monsters fight.
    pub(crate) fight_state: crate::combat::monster_attacks_monster::FightState,
    /// Corpses made now never revive.
    /// C: gm.mkcorpstat_norevive
    pub(crate) corpses_never_revive: bool,
    /// The light sources, first first.
    /// C: gl.light_base
    pub lights: Vec<crate::display::light::LightSource>,
    /// The objects Lua scripts refer to: each `obj` userdata holds an index
    /// here. `Some(id)` names a live object; `None` one freed while the
    /// script held it or no object.
    /// C: OBJ_LUAFREE
    pub(crate) lua_object_slots: Vec<Option<Option<ObjectId>>>,
    /// Selection userdata holds an index here, like `object` holds object ids.
    pub(crate) lua_selection_slots: Vec<Option<crate::lua::selection::Selection>>,
    /// The containers that `des.object` contents functions are filling,
    /// innermost last; `None` is one that was freed. The length is C's
    /// `container_idx`.
    /// C: container_obj
    pub(crate) filling_containers: Vec<Option<ObjectId>>,
    /// The monster whose custom inventory `des.object` is filling.
    /// C: invent_carrying_monster
    pub(crate) inventory_carrying_monster: Option<MonsterId>,
    /// The state of the level script that is running, if any.
    /// C: gc.coder
    pub(crate) level_script: Option<crate::level_generation::special_level::LevelScriptState>,
    /// The level regions a level script asked for.
    /// C: gl.lregions
    pub(crate) level_regions: Vec<crate::level_generation::special_level::LevelRegion>,
    /// Shown when the hero arrives on the level.
    /// C: gl.lev_message
    pub(crate) level_message: Option<String>,
    /// This Minetown is Orcish Town.
    /// C: gr.ransacked
    pub(crate) ransacked: bool,
    /// Where arrivals from below and above land on this level.
    /// C: svu.updest
    pub(crate) up_destination: crate::level_generation::special_level::DestinationArea,
    /// C: svd.dndest
    pub(crate) down_destination: crate::level_generation::special_level::DestinationArea,
    /// The names given to slime molds, newest first.
    /// C: gf.ffruit
    pub(crate) fruits: Vec<crate::object::names::Fruit>,
    /// The origin of the map part a level script is placing, which script
    /// coordinates are relative to.
    /// C: gx.xstart
    pub(crate) map_origin_x: i16,
    /// C: gy.ystart
    pub(crate) map_origin_y: i16,
    /// Dimensions of the map part being placed.
    /// C: gx.xsize
    pub(crate) map_width: i16,
    /// C: gy.ysize
    pub(crate) map_height: i16,
    /// When the game started, in seconds since the epoch.
    /// C: ubirthday
    pub birthday: i64,
    /// The types of events that the live log takes, as sysconf's LIVELOG says.
    /// C: sysopt.livelog
    pub(crate) live_log_kinds: i64,
    /// Where the game's data files (`dat/`) are: the current directory, as
    /// C opens them, unless the caller says otherwise.
    pub data_dir: std::path::PathBuf,
    /// Data files built from `data_dir` as C's `makedefs` builds them, by
    /// name, read when first needed.
    pub(crate) data_files: std::collections::HashMap<String, std::rc::Rc<Vec<u8>>>,
    /// The level's branch stairs or portal exist.
    /// C: gm.made_branch
    pub(crate) made_branch: bool,
    /// A teleport trap destination a level script gave,
    /// relative to the map being placed.
    /// C: gl.launchplace
    pub(crate) launch_place: crate::dungeon::level::Coord,
    /// Where the oracles that the hero has not heard are in their file, once
    /// that has been read; the special one comes first.
    /// C: svo.oracle_loc, svo.oracle_cnt, go.oracle_flg
    pub(crate) oracle_offsets: Option<Vec<usize>>,
    /// The maze area's far corner.
    /// C: gx.x_maze_max
    pub(crate) maze_max_x: i16,
    /// C: gy.y_maze_max
    pub(crate) maze_max_y: i16,
    /// The turn `align_shift()` last looked up whether the hero's level is
    /// special, and the special level it found. Like C, it is not refreshed
    /// when the hero changes level within a turn.
    /// C: oldmoves, lev
    pub(crate) align_shift_cache: Option<(i64, Option<LevelAddress>)>,
    /// Commands still to repeat (positive) or turns the hero
    /// cannot move (negative).
    /// C: gm.multi
    pub(crate) multi_turn: i32,
    /// The count typed before the command, the previous one, and its key.
    /// C: gc.command_count, gl.last_command_count, gc.cmd_key
    pub(crate) command_count: i32,
    pub(crate) last_command_count: i32,
    /// C: gc.cmd_key
    pub(crate) command_key: u8,
    /// The `DOMOVE_*` kind of move being tried.
    /// C: gd.domove_attempting
    pub(crate) move_attempt: i64,
    /// Objects are being named from afar, so naming
    /// them does not count as seeing them up close.
    /// C: gd.distantname
    pub(crate) naming_from_afar: i32,
    /// The menu window inventory picks use.
    /// C: gc.cached_pickinv_win
    pub(crate) cached_pick_inventory_window: crate::interface::window::WindowId,
    /// The map symbols in use (`symbols.c`).
    pub symbols: Box<crate::display::symbols::Symbols>,
    /// How each glyph is drawn on this level.
    /// C: glyphmap
    pub glyph_map: Vec<crate::display::GlyphMap>,
    /// C: gg.glyphmap_perlevel_flags
    pub(crate) glyph_map_level_flags: u32,
    /// `display.c`'s function statics.
    pub(crate) display_statics: crate::display::DisplayStatics,
    /// Monsters an artifact like Sting warns of.
    /// C: gw.warn_obj_cnt
    pub(crate) warned_monster_count: i32,
    /// C: mongen_order[]
    pub(crate) monster_generation_order:
        Option<std::sync::Arc<crate::monster::creation::species_choice::MonsterGenerationOrder>>,
    /// Capitalized monster names that take "the", read when first needed.
    /// C: CapMons
    pub(crate) capitalized_monsters: Option<Vec<String>>,
    /// `getpos.c`'s state.
    pub(crate) position_picker: crate::interface::pick_position::PositionPickerState,
    /// The move loop's state outside `struct you` and the context.
    pub(crate) loop_state: crate::game_loop::LoopState,
    /// The files of the game and those it shares with others.
    pub playground: crate::program::playground::Playground,
    /// Whether the hero has been on each level, and whether it has a file
    /// (`playground::VISITED`, `playground::HAS_FILE`), by ledger number.
    /// C: svl.level_info[]
    pub(crate) level_info: Vec<u8>,
    /// In level files, so that a game uses only its own.
    /// C: svh.hackpid
    pub(crate) process_id: i32,
    /// How much of the hero's name is the user's name, which can have hyphens
    /// that start no role.
    /// C: gp.plnamelen
    pub(crate) user_name_length: usize,
    /// The player's mailbox.
    pub(crate) mail: crate::program::mail::MailState,
    /// This game's id, which its bones name as their ancestor. Empty in a
    /// new game, as in the C build the port is compared with (see the
    /// compatibility baseline).
    /// C: svn.nhuuid
    pub(crate) game_id: String,
    /// How long the game has been played, and since when this session is.
    /// C: urealtime
    pub(crate) play_time: crate::persistence::save::PlayTime,
    /// Numbers that C saves but does not use.
    /// C: svw.wreserve, svw.wtreserved
    pub(crate) reserved: (i64, i32),
    /// The player's own fruit.
    /// C: svp.pl_fruit
    pub(crate) player_fruit: String,
    /// The number of pools that bones are kept in.
    /// C: sysopt.bones_pools
    pub(crate) bones_pools: i64,
    /// What `sysconf` says.
    /// C: sysopt
    pub(crate) system_options: crate::program::system_options::SystemOptions,
    /// The system's configuration file, `sysconf`; none in a game set up
    /// without the program.
    /// C: SYSCF_FILE
    pub(crate) system_config_file: Option<std::path::PathBuf>,
    /// What the options modules keep.
    pub(crate) options: crate::options::OptionState,
    /// What reading configuration files keeps.
    pub(crate) config: crate::program::configuration::ConfigState,
    /// Extra messages for players who cannot see the map.
    /// C: a11y
    pub(crate) accessibility: Accessibility,
    /// What the program was started as, without its directory.
    /// C: gh.hname
    pub(crate) program_name: String,
    /// What the program ends with.
    pub(crate) exit_status: i32,
    /// Each glyph's name in lower case, once one is asked for.
    /// C: glyphid_cache
    pub(crate) glyph_names: Option<std::collections::HashMap<String, i32>>,
    /// The symbol set whose file was read last.
    /// C: gs.symset_which_set
    pub(crate) last_symbol_set_read: crate::display::symbols::GraphicsSet,
    /// Customizations without a symbol set that the player was told of.
    pub(crate) customization_complaints: u8,
    /// What killed the hero last, if their life was saved, or will have.
    /// C: svk.killer
    pub(crate) last_killer: crate::persistence::save_structs::SavedKiller,
    /// Called each time the game has written a save file or a bones file,
    /// with the description of what the file holds.
    pub saved_file_hook: Option<SavedFileHook>,
    /// Where the vibrating square is.
    /// C: svi.inv_pos
    pub(crate) invocation_position: crate::dungeon::level::Coord,
    /// The save file was converted by C's `sfctool`.
    /// C: gc.converted_savefile_loaded
    pub(crate) converted_save_loaded: bool,
    /// The turn when the level read last was left.
    /// C: svo.omoves
    pub(crate) level_left_at: i64,
    /// The names of slime molds in bones being read.
    /// C: go.oldfruit
    pub(crate) bones_fruits: Vec<crate::object::names::Fruit>,
    /// New ids of the things and monsters of bones being read.
    /// C: gi.id_map
    pub(crate) bones_ids: std::collections::HashMap<u32, u32>,
    /// The game's seed when C has a strong one, which it reseeds from on
    /// each level change.
    pub strong_seed: Option<u64>,
}

impl Game {
    /// What two arguments of one C call give, drawing in the order in which C
    /// evaluates them on this lane: UB-022 (docs/upstream-bugs.md).
    pub(crate) fn in_call_order<A, B>(
        &mut self,
        left: impl FnOnce(&mut Self) -> A,
        right: impl FnOnce(&mut Self) -> B,
    ) -> (A, B) {
        if crate::rng::C_ARGS_RIGHT_TO_LEFT {
            let b = right(self);
            (left(self), b)
        } else {
            let a = left(self);
            (a, right(self))
        }
    }

    /// Creates the state before `new_game()`: seeded RNG streams, the
    /// built-in option defaults and otherwise empty globals.
    /// C: decl.c:decl_globals_init()
    /// C: decl.c:program_state_init()
    /// C: monst.c:monst_globals_init()
    /// C: objects.c:objects_globals_init()
    pub fn new(core_seed: u64, display_seed: u64) -> Self {
        Self {
            rng: GameRng::new(core_seed, display_seed),
            topology: DungeonTopology::default(),
            level: Level::default(),
            hero: Hero::default(),
            flags: crate::option_defaults::flags(),
            instance_flags: crate::option_defaults::instance_flags(),
            action_context: crate::option_defaults::context(),
            moves: crate::option_defaults::moves(),
            object_types: ObjectTypes::default(),
            monster_types: MONSTERS.to_vec(),
            monster_vitals: vec![MonsterVitals::default(); MONSTERS.len() - 1],
            // C's zeroed globals; the tables' terminators are all zero.
            role: ROLES[NUM_ROLES],
            race: RACES[RACES.len() - 1],
            quest_status: QuestStatus::default(),
            player_name: String::new(),
            role_name: String::new(),
            role_filter: RoleFilter::default(),
            objects: ObjectStore::default(),
            monsters: MonsterStore::default(),
            inventory: None,
            worn: crate::object::worn::HeroWorn::default(),
            spellbook: vec![
                crate::hero::new_hero::KnownSpell::default();
                crate::hero::new_hero::MAXSPELL + 1
            ],
            last_inventory_letter: 51,
            no_create_types: [ObjectTypeId(0); 4],
            wielding_non_weapon: false,
            max_rank_title_length: 0,
            weight_capacity: 0,
            loot_reset_just_picked: false,
            preferred_pet: 0,
            dog_name: String::new(),
            cat_name: String::new(),
            horse_name: String::new(),
            pet_name_used: 0,
            projectile_position: crate::dungeon::level::Coord { x: 0, y: 0 },
            not_on_head: false,
            now: 0,
            last_encumbrance: 0,
            donning_initial_gear: false,
            defer_see_monsters: false,
            hero_track: [crate::dungeon::level::Coord { x: 0, y: 0 }; crate::game_loop::UTSZ],
            hero_track_count: 0,
            hero_track_index: 0,
            window: Box::new(crate::interface::window::HeadlessWindowPort::new()),
            windows: GameWindows::default(),
            input_hook: None,
            seen_levels: Default::default(),
            prompt_waits: false,
            end_hook: None,
            dump_log_format: None,
            dump_log: None,
            message_state: Default::default(),
            status_lines: Box::default(),
            glyph_buffer: Default::default(),
            flushing: false,
            vision: Box::default(),
            display_state: DisplayState::default(),
            program_state: ProgramState::default(),
            migrating_objects: None,
            bill_objects: None,
            migrating_monsters: None,
            following_pets: None,
            timers: Vec::new(),
            next_timer_id: 1,
            lua_themes: Vec::new(),
            lua_core: None,
            core_callbacks_available: [false; crate::lua::core_state::NUM_NHCORE_CALLS],
            stored_game: None,
            numbered_lock: None,
            core_callback_counts: [0; crate::lua::core_state::NUM_NHCB],
            key_bindings: crate::command::KeyBindings::default(),
            artifacts: crate::object::artifact::Artifacts::default(),
            making_level: false,
            making_themed_rooms: false,
            themed_room_failed: false,
            wizard_mode: false,
            current_room: None,
            zombify: false,
            death_state: Default::default(),
            fight_state: Default::default(),
            corpses_never_revive: false,
            lights: Vec::new(),
            lua_object_slots: Vec::new(),
            lua_selection_slots: Vec::new(),
            filling_containers: Vec::new(),
            inventory_carrying_monster: None,
            fruits: Vec::new(),
            level_script: None,
            level_regions: Vec::new(),
            ransacked: false,
            level_message: None,
            up_destination: Default::default(),
            down_destination: Default::default(),
            map_origin_x: 0,
            map_origin_y: 0,
            map_width: 0,
            map_height: 0,
            birthday: 0,
            live_log_kinds: 0,
            data_dir: std::path::PathBuf::from("."),
            data_files: std::collections::HashMap::new(),
            made_branch: false,
            launch_place: crate::dungeon::level::Coord { x: 0, y: 0 },
            oracle_offsets: None,
            maze_max_x: (crate::dungeon::level::COLNO as i16 - 1) & !1,
            maze_max_y: (crate::dungeon::level::ROWNO as i16 - 1) & !1,
            align_shift_cache: None,
            multi_turn: 0,
            command_count: 0,
            last_command_count: 0,
            command_key: 0,
            move_attempt: 0,
            naming_from_afar: 0,
            cached_pick_inventory_window: crate::interface::window::WindowId::ERROR,
            symbols: Box::default(),
            // C's zeroed table until the first reset_glyphmap().
            glyph_map: vec![
                crate::display::GlyphMap::default();
                crate::tables::ids::MAX_GLYPH as usize
            ],
            glyph_map_level_flags: 0,
            display_statics: Default::default(),
            warned_monster_count: 0,
            monster_generation_order: None,
            capitalized_monsters: None,
            position_picker: Default::default(),
            loop_state: Default::default(),
            playground: Default::default(),
            level_info: vec![0; crate::program::playground::MAX_LEVELS],
            process_id: std::process::id() as i32,
            user_name_length: 0,
            mail: Default::default(),
            game_id: String::new(),
            play_time: Default::default(),
            reserved: (0, 100),
            player_fruit: "slime mold".to_owned(),
            bones_pools: 0,
            system_options: Default::default(),
            system_config_file: None,
            options: Default::default(),
            config: Default::default(),
            accessibility: Accessibility::default(),
            program_name: "nethack".to_owned(),
            exit_status: 0,
            glyph_names: None,
            last_symbol_set_read: crate::display::symbols::GraphicsSet::Primary,
            customization_complaints: 0,
            last_killer: Default::default(),
            saved_file_hook: None,
            invocation_position: crate::dungeon::level::Coord { x: 0, y: 0 },
            converted_save_loaded: false,
            level_left_at: 0,
            bones_fruits: Vec::new(),
            bones_ids: Default::default(),
            strong_seed: None,
        }
    }

    /// Returns the next object or monster id and advances the counter by 1
    /// or 2, so that a player cannot predict the low bit of the next id.
    /// Id 1 is reserved, so a counter that wraps to 0 restarts at 2 or 3.
    /// C: mkobj.c:next_ident()
    pub fn next_id(&mut self) -> u32 {
        let id = self.action_context.next_id;
        self.action_context.next_id = id.wrapping_add(self.rng.roll(2) as u32);
        if self.action_context.next_id == 0 {
            self.action_context.next_id = self.rng.roll(2) as u32 + 1;
        }
        id
    }

    /// Starts a new game as C `newgame()` does: the dungeon, level 1, the
    /// hero on its up stairs, the starting pet, inventory and attributes; `strong_seed` is the game seed when C
    /// reseeds around making a level (`has_strong_rngseed`), as the oracle
    /// does. Vision, the display and messages, which C also starts here,
    /// are Phase 5.5.4 to 5.5.6.
    ///
    /// C also turns off monster noticing, redraws the status line and
    /// resets the glyph map (display, not ported yet), and reads the game's
    /// UUID, which the oracle build leaves empty (see the compatibility
    /// baseline).
    /// C: allmain.c:newgame()
    pub fn new_game(
        &mut self,
        data_dir: &Path,
        wizard: bool,
        strong_seed: Option<u64>,
    ) -> Result<(), NewGameError> {
        self.strong_seed = strong_seed;
        self.play_time = crate::persistence::save::PlayTime {
            total: 0,
            counted_until: self.now,
        };
        self.new_game_prelude(data_dir, wizard)?;
        self.init_artifacts();
        self.hero_init_misc();
        self.core_init(data_dir)?;
        self.accessibility.notices_blocked += 1; // Until the hero is welcome.
        self.reset_glyph_map(crate::display::GlyphMapTrigger::NewGame);
        self.make_level(data_dir, strong_seed)?;
        self.hero_on_up_stairs();
        self.vision_reset();
        self.check_special_room(false);
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        if let Some(monster) = self.monster_at_position(hero_x, hero_y) {
            self.move_monster_next_to(monster);
        }
        self.make_starting_pet();
        self.new_game_after_pet(data_dir)
    }

    /// The steps of C `newgame()` before the artifacts: resets the counters
    /// and monster records, shuffles the object descriptions, settles the
    /// hero's role and builds the dungeon. Tests that compare a game with
    /// C at that point start here.
    /// C: allmain.c:newgame()
    pub fn new_game_prelude(&mut self, data_dir: &Path, wizard: bool) -> Result<(), DungeonError> {
        self.rng.report_phase(GamePhase::NewGameBegins);
        self.wizard_mode = wizard;
        self.data_dir = data_dir.to_path_buf();
        self.action_context.next_id = 2; // id 1 is the hero's (C gy.youmonst)
        self.action_context.warning_level = 1;
        self.action_context.next_attribute_check = 600;
        self.action_context.tribute.enabled = true;
        self.action_context.tribute.tribute_size = TRIBUTE_INFO_C_SIZE;

        for (vitals, monster) in self.monster_vitals.iter_mut().zip(&self.monster_types) {
            vitals.flags = if monster.generation_flags.intersects(G_NOCORPSE) {
                STATUS_NO_CORPSE
            } else {
                SpeciesStatus::empty()
            };
        }
        self.object_types.init_objects(&mut self.rng);
        self.flags.pantheon = -1; // role_init() sets it
        self.role_init();

        let file_code = self.role.file_code.expect("role_init() chose a role");
        self.rng.report_phase(GamePhase::DungeonLayoutBegins);
        let result = self.init_dungeons(data_dir, wizard, file_code);
        self.rng.report_phase(GamePhase::DungeonLayoutEnds);
        result
    }

    /// Loads `dungeon.lua` from `data_dir` in a temporary Lua state, as C
    /// does, and builds the dungeon topology from the game RNG.
    /// C: dungeon.c:init_dungeons()
    pub fn init_dungeons(
        &mut self,
        data_dir: &Path,
        wizard: bool,
        role_file_code: &str,
    ) -> Result<(), DungeonError> {
        let topology = {
            let mut engine = LuaEngine::new(self)?;
            engine.load_baseline_data(data_dir)?;
            let game = engine.game_mut();
            if game.instance_flags.window_initialized {
                let map = game.windows.map;
                game.clear_window(map);
            }
            DungeonTopology::from_lua(&mut engine, wizard, role_file_code)?
        };
        self.topology = topology;
        Ok(())
    }

    /// Makes `level` level 1 of the Dungeons of Doom, generates its stairs and
    /// puts the hero on the up stairs, continuing the game RNG stream as
    /// C `newgame()` does after `make_level()` has made the rooms.
    #[cfg(test)]
    fn enter_first_level(&mut self, level: Level) -> Result<(), crate::dungeon::level::LevelError> {
        let address = LevelAddress {
            dungeon: 0,
            level: 1,
        };
        let mut level = level;
        level.generate_stairs(
            address,
            self.topology.dungeons[0].level_count,
            &mut self.rng,
        )?;
        self.hero.level = address;
        self.hero.position = level.place_hero_upstairs(address, &mut self.rng)?;
        self.level = level;
        Ok(())
    }
}

// These tests call into Lua (C), which Miri cannot run.
#[cfg(all(test, not(miri)))]
mod tests {
    use super::*;
    use crate::dungeon::level::{Room, Terrain};

    /// C reads its data files from the directory it runs in, the
    /// playground; a game that nobody points elsewhere never reads them from
    /// the build tree.
    #[test]
    fn data_files_are_read_from_the_current_directory_by_default() {
        assert_eq!(Game::new(0, 0).data_dir, Path::new("."));
    }

    #[test]
    fn first_level_continues_the_rng_stream_after_dungeon_init() {
        let mut game = Game::new(1, 1);
        game.rng
            .set_observer(Box::<crate::rng::tests::EventLog>::default());
        game.init_dungeons(Path::new(crate::REFERENCE_DAT_DIR), false, "Arc")
            .expect("initialize dungeons");
        let mut level = Level::default();
        level.add_room(Room::ordinary(2, 7, 2, 7));
        level.add_room(Room::ordinary(10, 15, 3, 8));
        game.enter_first_level(level).expect("enter level 1");
        let trace = crate::rng::tests::take_logged_draws(&mut game.rng);

        // Seed 1 makes 100 draws during dungeon init (see the oracle
        // comparison); stairs and hero placement draw after them.
        assert!(trace.len() > 100);
        assert!(
            trace[..100]
                .iter()
                .all(|draw| draw.2.file() != "src/dungeon/level.rs")
        );
        assert!(
            trace[100..]
                .iter()
                .all(|draw| draw.2.file() == "src/dungeon/level.rs")
        );

        assert_eq!(
            game.hero.level,
            LevelAddress {
                dungeon: 0,
                level: 1
            }
        );
        assert_eq!(game.level.stairs.len(), 1, "level 1 has no up stairs");
        assert!(!game.level.stairs[0].up);
        let hero_cell = game.level.cell(game.hero.position).expect("hero in bounds");
        assert_eq!(hero_cell.terrain, Terrain::Room);
    }
}

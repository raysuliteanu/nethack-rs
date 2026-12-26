// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from context.h. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2006.
// NetHack may be freely redistributed.  See license for details.

//! The game context: C `svc.context`, saved with the game.

use crate::dungeon::LevelAddress;
use crate::game::{MonsterId, ObjectId};
use nethack_data::support::coord::Coord;
use nethack_data::tables::MonsterFlags2;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;

/// The original C type is `context_info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActionContext {
    /// C: svc.context.ident
    pub next_id: u32,
    /// C: svc.context.no_of_wizards
    pub wizard_count: u32,
    /// C: svc.context.run
    pub run_mode: u32,
    /// C: svc.context.startingpet_mid
    pub starting_pet_id: u32,
    pub current_fruit: i32,
    /// C: svc.context.mysteryforce
    pub mysterious_force: i32,
    /// C: svc.context.rndencode
    pub random_encoding: i32,
    /// `NON_PM` if none: an `int` in the save, wider than a `Species`, so
    /// not an `Option` of one.
    /// C: svc.context.startingpet_typ
    pub starting_pet_species: i32,
    /// C: svc.context.warnlevel
    pub warning_level: i32,
    /// C: svc.context.next_attrib_check
    pub next_attribute_check: i64,
    pub seer_turn: i64,
    pub snickersnee_turn: i64,
    /// C: svc.context.stethoscope_seq
    pub stethoscope_sequence: i64,
    pub travel: bool,
    /// C: svc.context.travel1
    pub travel_first_step: bool,
    /// C: svc.context.forcefight
    pub force_fight: bool,
    /// C: svc.context.nopick
    pub no_pickup: bool,
    pub made_amulet: bool,
    /// C: svc.context.mon_moving
    pub monster_moving: bool,
    /// C: move
    pub hero_moved: bool,
    /// C: svc.context.mv
    pub multi_turn_move: bool,
    pub bypasses: bool,
    pub door_opened: bool,
    pub resume_wish: bool,
    pub tips: u64,
    pub digging: DigInfo,
    /// C: svc.context.victual
    pub meal: MealInfo,
    pub engraving: EngraveInfo,
    pub tin: TinInfo,
    /// C: svc.context.spbook
    pub spellbook: BookInfo,
    pub takeoff: TakeoffInfo,
    /// C: svc.context.warntype
    pub warning_type: WarningTypeInfo,
    pub polearm: PolearmInfo,
    /// C: svc.context.objsplit
    pub object_split: ObjectSplit,
    pub tribute: TributeInfo,
    pub novel: NovelTracking,
    /// C: svc.context.achieveo
    pub achievements: AchievementTracking,
    pub lifelist: Lifelists,
    pub jingle: [i8; 6],
}

/// The original C type is `dig_info`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DigInfo {
    pub effort: i32,
    pub level: LevelAddress,
    /// C: svc.context.digging.pos
    pub position: Coord,
    /// C: svc.context.digging.lastdigtime
    pub last_dig_time: i64,
    pub down: bool,
    pub chew: bool,
    pub warned: bool,
    pub quiet: bool,
}

/// The original C type is `tin_info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TinInfo {
    pub tin: Option<ObjectId>,
    /// Stays when `tin` is cleared because the tin's level or the game is
    /// saved: reading the tin back finds it by this id, so the two are
    /// not one field.
    /// C: svc.context.tin.o_id
    pub tin_id: u32,
    /// C: svc.context.tin.usedtime
    pub used_time: i32,
    /// C: svc.context.tin.reqtime
    pub required_time: i32,
}

/// The original C type is `book_info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BookInfo {
    pub book: Option<ObjectId>,
    /// Stays when `book` is cleared because the book's level or the game
    /// is saved: reading the book back finds it by this id. C also clears
    /// it alone, for a book that has gone blank. The two are not one field.
    /// C: svc.context.spbook.o_id
    pub book_id: u32,
    pub delay: i8,
}

/// The original C type is `takeoff_info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TakeoffInfo {
    /// The slots still to take off, and `SPECIAL` while taking off.
    pub mask: WornSlots,
    /// The slot being taken off.
    pub what: WornSlots,
    pub delay: i32,
    /// C: svc.context.takeoff.cancelled_don
    pub cancelled_donning: bool,
    pub disrobing: [i8; 31],
}

impl TakeoffInfo {
    /// What the hero is doing: "disrobing" or "disarming".
    pub(crate) fn activity(&self) -> String {
        let letters = self.disrobing.iter().take_while(|&&c| c != 0);
        letters.map(|&c| char::from(c as u8)).collect()
    }
}

/// The original C type is `victual_info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MealInfo {
    pub piece: Option<ObjectId>,
    /// Stays when `piece` is cleared because the food's level or the game
    /// is saved: reading the food back finds it by this id, so the two
    /// are not one field.
    /// C: svc.context.victual.o_id
    pub piece_id: u32,
    /// C: svc.context.victual.usedtime
    pub used_time: i32,
    /// C: svc.context.victual.reqtime
    pub required_time: i32,
    /// C: svc.context.victual.nmod
    pub nutrition_modifier: i32,
    /// A C bitfield.
    /// C: svc.context.victual.canchoke
    pub can_choke: bool,
    /// A C bitfield.
    /// C: svc.context.victual.fullwarn
    pub full_warning: bool,
    /// A C bitfield.
    pub eating: bool,
    /// A C bitfield.
    /// C: svc.context.victual.doreset
    pub do_reset: bool,
}

/// The original C type is `engrave_info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EngraveInfo {
    pub text: [i8; 256],
    /// C: svc.context.engraving.nextc
    pub next_char: Option<usize>,
    pub stylus: Option<ObjectId>,
    /// C: type
    pub kind: i8,
    /// C: svc.context.engraving.pos
    pub position: Coord,
    /// C: svc.context.engraving.actionct
    pub action_count: i32,
}

/// The original C type is `warntype_info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WarningTypeInfo {
    /// C: svc.context.warntype.obj
    pub object: MonsterFlags2,
    /// C: svc.context.warntype.polyd
    pub polymorphed: MonsterFlags2,
    pub species: Option<usize>,
    /// `NON_PM` if none: not an `Option`, as it is ordered against 0 and
    /// keeps any value a save holds (`species` is `None` for those).
    /// C: svc.context.warntype.speciesidx
    pub species_index: Species,
}

/// The original C type is `polearm_info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PolearmInfo {
    /// C: svc.context.polearm.hitmon
    pub hit_monster: Option<MonsterId>,
    /// Not `hit_monster`'s id: C sets it only when the monster's level is
    /// saved and never clears it, so a monster that is no longer the
    /// target becomes it again when its level is read back.
    /// C: svc.context.polearm.m_id
    pub monster_id: u32,
}

/// The original C type is `obj_split`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObjectSplit {
    /// C: svc.context.objsplit.parent_oid
    pub parent_id: u32,
    /// C: svc.context.objsplit.child_oid
    pub child_id: u32,
}

/// The original C type is `tribute_info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TributeInfo {
    /// C: svc.context.tribute.tributesz
    pub tribute_size: usize,
    pub enabled: bool,
    /// A C bitfield.
    /// C: svc.context.tribute.bookstock
    pub book_stocked: bool,
    /// C `Deathnotice` (a bitfield).
    pub death_notice: bool,
}

/// The original C type is `novel_tracking`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NovelTracking {
    pub id: u32,
    pub count: i32,
    /// C: svc.context.novel.pasg
    pub passages: [i8; 30],
}

/// The original C type is `achievement_tracking`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AchievementTracking {
    /// C: svc.context.achieveo.mines_prize_oid
    pub mines_prize_id: u32,
    /// C: svc.context.achieveo.soko_prize_oid
    pub sokoban_prize_id: u32,
    /// C: svc.context.achieveo.castle_prize_old
    pub castle_prize_id: u32,
    /// C: svc.context.achieveo.mines_prize_otyp
    pub mines_prize_type: ObjectTypeId,
    /// C: svc.context.achieveo.soko_prize_otyp
    pub sokoban_prize_type: ObjectTypeId,
    /// C: svc.context.achieveo.castle_prize_otyp
    pub castle_prize_type: ObjectTypeId,
    /// C: svc.context.achieveo.minetn_reached
    pub minetown_reached: bool,
}

/// The original C type is `lifelists`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Lifelists {
    pub total_seen_upclose: i64,
    pub total_photographed: i64,
}

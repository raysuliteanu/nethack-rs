//! The game context: C `svc.context`, saved with the game.

use crate::dungeon::LevelAddress;
use crate::game::{MonsterId, ObjectId};
use crate::level::Coord;

/// The original C type is `context_info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActionContext {
    pub ident: u32,
    pub no_of_wizards: u32,
    pub run: u32,
    pub startingpet_mid: u32,
    pub current_fruit: i32,
    pub mysteryforce: i32,
    pub rndencode: i32,
    pub startingpet_typ: i32,
    pub warnlevel: i32,
    pub next_attrib_check: i64,
    pub seer_turn: i64,
    pub snickersnee_turn: i64,
    pub stethoscope_seq: i64,
    pub travel: bool,
    pub travel1: bool,
    pub forcefight: bool,
    pub nopick: bool,
    pub made_amulet: bool,
    pub mon_moving: bool,
    /// C `move`.
    pub move_: bool,
    pub mv: bool,
    pub bypasses: bool,
    pub door_opened: bool,
    pub resume_wish: bool,
    pub tips: u64,
    pub digging: DigInfo,
    pub victual: MealInfo,
    pub engraving: EngraveInfo,
    pub tin: TinInfo,
    pub spbook: BookInfo,
    pub takeoff: TakeoffInfo,
    pub warntype: WarningTypeInfo,
    pub polearm: PolearmInfo,
    pub objsplit: ObjectSplit,
    pub tribute: TributeInfo,
    pub novel: NovelTracking,
    pub achieveo: AchievementTracking,
    pub lifelist: Lifelists,
    pub jingle: [i8; 6],
}

/// The original C type is `dig_info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DigInfo {
    pub effort: i32,
    pub level: LevelAddress,
    pub pos: Coord,
    pub lastdigtime: i64,
    pub down: bool,
    pub chew: bool,
    pub warned: bool,
    pub quiet: bool,
}

/// The original C type is `tin_info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TinInfo {
    pub tin: Option<ObjectId>,
    pub o_id: u32,
    pub usedtime: i32,
    pub reqtime: i32,
}

/// The original C type is `book_info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BookInfo {
    pub book: Option<ObjectId>,
    pub o_id: u32,
    pub delay: i8,
}

/// The original C type is `takeoff_info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TakeoffInfo {
    pub mask: i64,
    pub what: i64,
    pub delay: i32,
    pub cancelled_don: bool,
    pub disrobing: [i8; 31],
}

/// The original C type is `victual_info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MealInfo {
    pub piece: Option<ObjectId>,
    pub o_id: u32,
    pub usedtime: i32,
    pub reqtime: i32,
    pub nmod: i32,
    /// A C bitfield.
    pub canchoke: bool,
    /// A C bitfield.
    pub fullwarn: bool,
    /// A C bitfield.
    pub eating: bool,
    /// A C bitfield.
    pub doreset: bool,
}

/// The original C type is `engrave_info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EngraveInfo {
    pub text: [i8; 256],
    pub nextc: Option<usize>,
    pub stylus: Option<ObjectId>,
    /// C `type`.
    pub type_: i8,
    pub pos: Coord,
    pub actionct: i32,
}

/// The original C type is `warntype_info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WarningTypeInfo {
    pub obj: u64,
    pub polyd: u64,
    pub species: Option<usize>,
    pub speciesidx: i16,
}

/// The original C type is `polearm_info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PolearmInfo {
    pub hitmon: Option<MonsterId>,
    pub m_id: u32,
}

/// The original C type is `obj_split`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObjectSplit {
    pub parent_oid: u32,
    pub child_oid: u32,
}

/// The original C type is `tribute_info`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TributeInfo {
    pub tributesz: usize,
    pub enabled: bool,
    /// A C bitfield.
    pub bookstock: bool,
    /// C `Deathnotice` (a bitfield).
    pub death_notice: bool,
}

/// The original C type is `novel_tracking`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NovelTracking {
    pub id: u32,
    pub count: i32,
    pub pasg: [i8; 30],
}

/// The original C type is `achievement_tracking`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AchievementTracking {
    pub mines_prize_oid: u32,
    pub soko_prize_oid: u32,
    pub castle_prize_old: u32,
    pub mines_prize_otyp: i16,
    pub soko_prize_otyp: i16,
    pub castle_prize_otyp: i16,
    pub minetn_reached: bool,
}

/// The original C type is `lifelists`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Lifelists {
    pub total_seen_upclose: i64,
    pub total_photographed: i64,
}

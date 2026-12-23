// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from u_init.c, botl.c, eat.c, polyself.c,
// mondata.c, mon.c, spell.c, invent.c, shk.c, attrib.c, vault.c, hack.c,
// worn.c, wield.c, weapon.c and do_wear.c. The Git history records each change
// and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2017.
// Copyright (c) Michael Allison, 2006.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (C) 1987, 1988, 1989 by Ken Arromdee
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) M. Stephenson 1988
// Copyright 1988, 1989, 1990, 1992, M. Stephenson
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2009.
// NetHack may be freely redistributed.  See license for details.

//! A new hero (`u_init.c`): the hero's starting state, inventory, skills,
//! spells and the object types the role and race know, with the parts of
//! `invent.c`, `worn.c`, `wield.c`, `weapon.c`, `spell.c`, `do_wear.c` and
//! `polyself.c` that starting a game reaches.
//!
//! Options that change the start (`pauper`, `nudist`, `blind`, `reroll`
//! and explore mode) come from the player's options, as in C.
//!
//! C: u_init.c

use crate::game::{Game, ObjectId};
use crate::game_loop::AfterMove;
use crate::object::{OBJ_FREE, OBJ_INVENT};
use crate::tables::ids::*;

/// One kind of starting object.
/// C: struct trobj
#[derive(Clone, Copy, Debug)]
struct StartingItem {
    /// C: trotyp
    object_type: i16,
    /// C: trspe
    enchantment: i8,
    /// C: trclass
    class: i8,
    /// C: trquan_min
    quantity_min: i8,
    /// C: trquan_max
    quantity_max: i8,
    /// C: trbless
    blessing: i8,
}

const fn starting_item(
    object_type: i16,
    enchantment: i8,
    class: i8,
    quantity_min: i8,
    quantity_max: i8,
    blessing: i8,
) -> StartingItem {
    StartingItem {
        object_type,
        enchantment,
        class,
        quantity_min,
        quantity_max,
        blessing,
    }
}

/// A random type, the type's own enchantment, the object's own blessing.
/// C: UNDEF_TYP, UNDEF_SPE, UNDEF_BLESS
const UNDEF_TYP: i16 = 0;
const UNDEF_SPE: i8 = 0o177;
const UNDEF_BLESS: i8 = 2;

/// C: RIGHT_HANDED, LEFT_HANDED
pub(crate) const RIGHT_HANDED: u8 = 0;
const LEFT_HANDED: u8 = 1;

/// C: A_CHAOTIC
const A_CHAOTIC: i8 = -1;

/// The hero is in a pit.
/// C: TT_PIT
const TT_PIT: u32 = 2;

/// The inventory letter of gold.
/// C: GOLD_SYM
const GOLD_SYM: i8 = b'$' as i8;

/// The letters a-z and A-Z.
/// C: invlet_basic
const INVLET_BASIC: i32 = 52;

/// C: NO_SPELL
pub(crate) const NO_SPELL: i16 = 0;
/// The number of spells a hero can know.
/// C: MAXSPELL
pub(crate) const MAXSPELL: usize = (LAST_SPELL - FIRST_SPELL + 1) as usize;
/// How long a freshly learned spell is remembered.
/// C: KEEN
pub(crate) const KEEN: i32 = 20000;

/// One remembered spell.
/// C: struct spell
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Spell {
    /// C: sp_id
    pub id: i16,
    /// C: sp_lev
    pub level: i16,
    /// C: sp_know
    pub retention: i32,
}

/// The hero's level in one skill.
/// C: struct skills
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Skill {
    /// Holds a `P_*` skill level.
    /// C: skill
    pub skill: i16,
    pub max_skill: i16,
    pub advance: u16,
}

/// By `P_*` skill.
/// C: u.weapon_skills[]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Skills(pub [Skill; P_NUM_SKILLS as usize]);

impl Default for Skills {
    fn default() -> Self {
        Self([Skill::default(); P_NUM_SKILLS as usize])
    }
}

/// The skills advanced, in order.
/// C: u.skill_record[]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SkillRecord(pub [i16; 60]);

impl Default for SkillRecord {
    fn default() -> Self {
        Self([0; 60])
    }
}

impl std::ops::Deref for Skills {
    type Target = [Skill; P_NUM_SKILLS as usize];
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Skills {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// The options that change how a game starts.
/// C: struct u_roleplay
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RoleplayOptions {
    pub blind: bool,
    pub nudist: bool,
    pub deaf: bool,
    pub pauper: bool,
    pub reroll: bool,
    /// C: u.uroleplay.numbones
    pub bones_count: i64,
    /// C: u.uroleplay.numrerolls
    pub reroll_count: i64,
}

/// C: Archeologist[]
static INI_ARCHEOLOGIST: [StartingItem; 8] = [
    starting_item(BULLWHIP, 2, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(LEATHER_JACKET, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(FEDORA, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(FOOD_RATION, 0, FOOD_CLASS, 3, 3, 0),
    starting_item(PICK_AXE, UNDEF_SPE, TOOL_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(TINNING_KIT, UNDEF_SPE, TOOL_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(TOUCHSTONE, 0, GEM_CLASS, 1, 1, 0),
    starting_item(SACK, 0, TOOL_CLASS, 1, 1, 0),
];

/// C: Barbarian_0[]
static INI_BARBARIAN_0: [StartingItem; 4] = [
    starting_item(TWO_HANDED_SWORD, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(AXE, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(RING_MAIL, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(FOOD_RATION, 0, FOOD_CLASS, 1, 1, 0),
];

/// C: Barbarian_1[]
static INI_BARBARIAN_1: [StartingItem; 4] = [
    starting_item(BATTLE_AXE, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(SHORT_SWORD, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(RING_MAIL, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(FOOD_RATION, 0, FOOD_CLASS, 1, 1, 0),
];

/// C: Cave_man[]
static INI_CAVE_MAN: [StartingItem; 5] = [
    starting_item(CLUB, 1, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(SLING, 2, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(FLINT, 0, GEM_CLASS, 10, 20, UNDEF_BLESS),
    starting_item(ROCK, 0, GEM_CLASS, 3, 3, 0),
    starting_item(LEATHER_ARMOR, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
];

/// C: Healer[]
static INI_HEALER: [StartingItem; 10] = [
    starting_item(SCALPEL, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(LEATHER_GLOVES, 1, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(STETHOSCOPE, 0, TOOL_CLASS, 1, 1, 0),
    starting_item(POT_HEALING, 0, POTION_CLASS, 4, 4, UNDEF_BLESS),
    starting_item(POT_EXTRA_HEALING, 0, POTION_CLASS, 4, 4, UNDEF_BLESS),
    starting_item(WAN_SLEEP, UNDEF_SPE, WAND_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(SPE_HEALING, 0, SPBOOK_CLASS, 1, 1, 1),
    starting_item(SPE_EXTRA_HEALING, 0, SPBOOK_CLASS, 1, 1, 1),
    starting_item(SPE_STONE_TO_FLESH, 0, SPBOOK_CLASS, 1, 1, 1),
    starting_item(APPLE, 0, FOOD_CLASS, 5, 5, 0),
];

/// C: Knight[]
static INI_KNIGHT: [StartingItem; 8] = [
    starting_item(LONG_SWORD, 1, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(LANCE, 1, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(RING_MAIL, 1, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(HELMET, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(SMALL_SHIELD, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(LEATHER_GLOVES, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(APPLE, 0, FOOD_CLASS, 10, 10, 0),
    starting_item(CARROT, 0, FOOD_CLASS, 10, 10, 0),
];

/// C: Monk[]
static INI_MONK: [StartingItem; 8] = [
    starting_item(LEATHER_GLOVES, 2, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(ROBE, 1, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(UNDEF_TYP, UNDEF_SPE, SCROLL_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(POT_HEALING, 0, POTION_CLASS, 3, 3, UNDEF_BLESS),
    starting_item(FOOD_RATION, 0, FOOD_CLASS, 3, 3, 0),
    starting_item(APPLE, 0, FOOD_CLASS, 5, 5, UNDEF_BLESS),
    starting_item(ORANGE, 0, FOOD_CLASS, 5, 5, UNDEF_BLESS),
    starting_item(FORTUNE_COOKIE, 0, FOOD_CLASS, 3, 3, UNDEF_BLESS),
];

/// C: Priest[]
static INI_PRIEST: [StartingItem; 7] = [
    starting_item(MACE, 1, WEAPON_CLASS, 1, 1, 1),
    starting_item(ROBE, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(SMALL_SHIELD, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(POT_WATER, 0, POTION_CLASS, 4, 4, 1),
    starting_item(CLOVE_OF_GARLIC, 0, FOOD_CLASS, 1, 1, 0),
    starting_item(SPRIG_OF_WOLFSBANE, 0, FOOD_CLASS, 1, 1, 0),
    starting_item(UNDEF_TYP, UNDEF_SPE, SPBOOK_CLASS, 2, 2, UNDEF_BLESS),
];

/// C: Ranger[]
static INI_RANGER: [StartingItem; 6] = [
    starting_item(DAGGER, 1, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(BOW, 1, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(ARROW, 2, WEAPON_CLASS, 50, 59, UNDEF_BLESS),
    starting_item(ARROW, 0, WEAPON_CLASS, 30, 39, UNDEF_BLESS),
    starting_item(CLOAK_OF_DISPLACEMENT, 2, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(CRAM_RATION, 0, FOOD_CLASS, 4, 4, 0),
];

/// C: Rogue[]
static INI_ROGUE: [StartingItem; 6] = [
    starting_item(SHORT_SWORD, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(DAGGER, 0, WEAPON_CLASS, 6, 15, 0),
    starting_item(LEATHER_ARMOR, 1, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(POT_SICKNESS, 0, POTION_CLASS, 1, 1, 0),
    starting_item(LOCK_PICK, 0, TOOL_CLASS, 1, 1, 0),
    starting_item(SACK, 0, TOOL_CLASS, 1, 1, 0),
];

/// C: Samurai[]
static INI_SAMURAI: [StartingItem; 5] = [
    starting_item(KATANA, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(SHORT_SWORD, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(YUMI, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(YA, 0, WEAPON_CLASS, 26, 45, UNDEF_BLESS),
    starting_item(SPLINT_MAIL, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
];

/// C: Tourist[]
static INI_TOURIST: [StartingItem; 7] = [
    starting_item(DART, 2, WEAPON_CLASS, 21, 40, UNDEF_BLESS),
    starting_item(UNDEF_TYP, UNDEF_SPE, FOOD_CLASS, 10, 10, 0),
    starting_item(POT_EXTRA_HEALING, 0, POTION_CLASS, 2, 2, UNDEF_BLESS),
    starting_item(SCR_MAGIC_MAPPING, 0, SCROLL_CLASS, 4, 4, UNDEF_BLESS),
    starting_item(HAWAIIAN_SHIRT, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(EXPENSIVE_CAMERA, UNDEF_SPE, TOOL_CLASS, 1, 1, 0),
    starting_item(CREDIT_CARD, 0, TOOL_CLASS, 1, 1, 0),
];

/// C: Valkyrie[]
static INI_VALKYRIE: [StartingItem; 4] = [
    starting_item(SPEAR, 1, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(DAGGER, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(SMALL_SHIELD, 3, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(FOOD_RATION, 0, FOOD_CLASS, 1, 1, 0),
];

/// C: Wizard[]
static INI_WIZARD: [StartingItem; 9] = [
    starting_item(QUARTERSTAFF, 1, WEAPON_CLASS, 1, 1, 1),
    starting_item(CLOAK_OF_MAGIC_RESISTANCE, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(UNDEF_TYP, UNDEF_SPE, WAND_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(UNDEF_TYP, UNDEF_SPE, RING_CLASS, 2, 2, UNDEF_BLESS),
    starting_item(UNDEF_TYP, UNDEF_SPE, POTION_CLASS, 3, 3, UNDEF_BLESS),
    starting_item(UNDEF_TYP, UNDEF_SPE, SCROLL_CLASS, 3, 3, UNDEF_BLESS),
    starting_item(SPE_FORCE_BOLT, 0, SPBOOK_CLASS, 1, 1, 1),
    starting_item(UNDEF_TYP, UNDEF_SPE, SPBOOK_CLASS, 1, 1, UNDEF_BLESS),
    starting_item(MAGIC_MARKER, 19, TOOL_CLASS, 1, 1, 0),
];

/// C: Healing_book[]
static INI_HEALING_BOOK: [StartingItem; 1] =
    [starting_item(SPE_HEALING, UNDEF_SPE, SPBOOK_CLASS, 1, 1, 1)];

/// C: Protection_book[]
static INI_PROTECTION_BOOK: [StartingItem; 1] = [starting_item(
    SPE_PROTECTION,
    UNDEF_SPE,
    SPBOOK_CLASS,
    1,
    1,
    1,
)];

/// C: Confuse_monster_book[]
static INI_CONFUSE_MONSTER_BOOK: [StartingItem; 1] = [starting_item(
    SPE_CONFUSE_MONSTER,
    UNDEF_SPE,
    SPBOOK_CLASS,
    1,
    1,
    1,
)];

/// C: Tinopener[]
static INI_TINOPENER: [StartingItem; 1] = [starting_item(TIN_OPENER, 0, TOOL_CLASS, 1, 1, 0)];

/// C: Magicmarker[]
static INI_MAGICMARKER: [StartingItem; 1] = [starting_item(MAGIC_MARKER, 19, TOOL_CLASS, 1, 1, 0)];

/// C: Lamp[]
static INI_LAMP: [StartingItem; 1] = [starting_item(OIL_LAMP, 1, TOOL_CLASS, 1, 1, 0)];

/// C: Blindfold[]
static INI_BLINDFOLD: [StartingItem; 1] = [starting_item(BLINDFOLD, 0, TOOL_CLASS, 1, 1, 0)];

/// C: Xtra_food[]
static INI_XTRA_FOOD: [StartingItem; 1] =
    [starting_item(UNDEF_TYP, UNDEF_SPE, FOOD_CLASS, 2, 2, 0)];

/// C: Leash[]
static INI_LEASH: [StartingItem; 1] = [starting_item(LEASH, 0, TOOL_CLASS, 1, 1, 0)];

/// C: Towel[]
static INI_TOWEL: [StartingItem; 1] = [starting_item(TOWEL, 0, TOOL_CLASS, 1, 1, 0)];

/// C: Wishing[]
static INI_WISHING: [StartingItem; 1] = [starting_item(WAN_WISHING, 3, WAND_CLASS, 1, 1, 0)];

/// C: Money[]
static INI_MONEY: [StartingItem; 1] = [starting_item(GOLD_PIECE, 0, COIN_CLASS, 1, 1, 0)];

/// C: Skill_A[]
static SKILL_A: [(i8, i8); 19] = [
    (P_DAGGER, P_BASIC),
    (P_KNIFE, P_BASIC),
    (P_PICK_AXE, P_EXPERT),
    (P_SHORT_SWORD, P_BASIC),
    (P_SABER, P_EXPERT),
    (P_CLUB, P_SKILLED),
    (P_QUARTERSTAFF, P_SKILLED),
    (P_SLING, P_SKILLED),
    (P_DART, P_BASIC),
    (P_BOOMERANG, P_EXPERT),
    (P_WHIP, P_EXPERT),
    (P_UNICORN_HORN, P_SKILLED),
    (P_ATTACK_SPELL, P_BASIC),
    (P_HEALING_SPELL, P_BASIC),
    (P_DIVINATION_SPELL, P_EXPERT),
    (P_MATTER_SPELL, P_BASIC),
    (P_RIDING, P_BASIC),
    (P_TWO_WEAPON_COMBAT, P_BASIC),
    (P_BARE_HANDED_COMBAT, P_EXPERT),
];

/// C: Skill_B[]
static SKILL_B: [(i8, i8); 22] = [
    (P_DAGGER, P_BASIC),
    (P_AXE, P_EXPERT),
    (P_PICK_AXE, P_SKILLED),
    (P_SHORT_SWORD, P_EXPERT),
    (P_BROAD_SWORD, P_SKILLED),
    (P_LONG_SWORD, P_SKILLED),
    (P_TWO_HANDED_SWORD, P_EXPERT),
    (P_SABER, P_SKILLED),
    (P_CLUB, P_SKILLED),
    (P_MACE, P_SKILLED),
    (P_MORNING_STAR, P_SKILLED),
    (P_FLAIL, P_BASIC),
    (P_HAMMER, P_EXPERT),
    (P_QUARTERSTAFF, P_BASIC),
    (P_SPEAR, P_SKILLED),
    (P_TRIDENT, P_SKILLED),
    (P_BOW, P_BASIC),
    (P_ATTACK_SPELL, P_BASIC),
    (P_ESCAPE_SPELL, P_BASIC),
    (P_RIDING, P_BASIC),
    (P_TWO_WEAPON_COMBAT, P_BASIC),
    (P_BARE_HANDED_COMBAT, P_MASTER),
];

/// C: Skill_C[]
static SKILL_C: [(i8, i8); 20] = [
    (P_DAGGER, P_BASIC),
    (P_KNIFE, P_SKILLED),
    (P_AXE, P_SKILLED),
    (P_PICK_AXE, P_BASIC),
    (P_CLUB, P_EXPERT),
    (P_MACE, P_EXPERT),
    (P_MORNING_STAR, P_BASIC),
    (P_FLAIL, P_SKILLED),
    (P_HAMMER, P_SKILLED),
    (P_QUARTERSTAFF, P_EXPERT),
    (P_POLEARMS, P_SKILLED),
    (P_SPEAR, P_EXPERT),
    (P_TRIDENT, P_SKILLED),
    (P_BOW, P_SKILLED),
    (P_SLING, P_EXPERT),
    (P_ATTACK_SPELL, P_BASIC),
    (P_MATTER_SPELL, P_SKILLED),
    (P_BOOMERANG, P_EXPERT),
    (P_UNICORN_HORN, P_BASIC),
    (P_BARE_HANDED_COMBAT, P_MASTER),
];

/// C: Skill_H[]
static SKILL_H: [(i8, i8); 16] = [
    (P_DAGGER, P_SKILLED),
    (P_KNIFE, P_EXPERT),
    (P_SHORT_SWORD, P_SKILLED),
    (P_SABER, P_BASIC),
    (P_CLUB, P_SKILLED),
    (P_MACE, P_BASIC),
    (P_QUARTERSTAFF, P_EXPERT),
    (P_POLEARMS, P_BASIC),
    (P_SPEAR, P_BASIC),
    (P_TRIDENT, P_BASIC),
    (P_SLING, P_SKILLED),
    (P_DART, P_EXPERT),
    (P_SHURIKEN, P_SKILLED),
    (P_UNICORN_HORN, P_EXPERT),
    (P_HEALING_SPELL, P_EXPERT),
    (P_BARE_HANDED_COMBAT, P_BASIC),
];

/// C: Skill_K[]
static SKILL_K: [(i8, i8); 26] = [
    (P_DAGGER, P_BASIC),
    (P_KNIFE, P_BASIC),
    (P_AXE, P_SKILLED),
    (P_PICK_AXE, P_BASIC),
    (P_SHORT_SWORD, P_SKILLED),
    (P_BROAD_SWORD, P_SKILLED),
    (P_LONG_SWORD, P_EXPERT),
    (P_TWO_HANDED_SWORD, P_SKILLED),
    (P_SABER, P_SKILLED),
    (P_CLUB, P_BASIC),
    (P_MACE, P_SKILLED),
    (P_MORNING_STAR, P_SKILLED),
    (P_FLAIL, P_BASIC),
    (P_HAMMER, P_BASIC),
    (P_POLEARMS, P_SKILLED),
    (P_SPEAR, P_SKILLED),
    (P_TRIDENT, P_BASIC),
    (P_LANCE, P_EXPERT),
    (P_BOW, P_BASIC),
    (P_CROSSBOW, P_SKILLED),
    (P_ATTACK_SPELL, P_SKILLED),
    (P_HEALING_SPELL, P_SKILLED),
    (P_CLERIC_SPELL, P_SKILLED),
    (P_RIDING, P_EXPERT),
    (P_TWO_WEAPON_COMBAT, P_SKILLED),
    (P_BARE_HANDED_COMBAT, P_EXPERT),
];

/// C: Skill_Mon[]
static SKILL_MON: [(i8, i8); 12] = [
    (P_QUARTERSTAFF, P_BASIC),
    (P_SPEAR, P_BASIC),
    (P_CROSSBOW, P_BASIC),
    (P_SHURIKEN, P_BASIC),
    (P_ATTACK_SPELL, P_BASIC),
    (P_HEALING_SPELL, P_EXPERT),
    (P_DIVINATION_SPELL, P_BASIC),
    (P_ENCHANTMENT_SPELL, P_BASIC),
    (P_CLERIC_SPELL, P_SKILLED),
    (P_ESCAPE_SPELL, P_SKILLED),
    (P_MATTER_SPELL, P_BASIC),
    (P_BARE_HANDED_COMBAT, P_GRAND_MASTER),
];

/// C: Skill_P[]
static SKILL_P: [(i8, i8); 21] = [
    (P_CLUB, P_EXPERT),
    (P_MACE, P_EXPERT),
    (P_MORNING_STAR, P_EXPERT),
    (P_FLAIL, P_EXPERT),
    (P_HAMMER, P_EXPERT),
    (P_QUARTERSTAFF, P_EXPERT),
    (P_POLEARMS, P_SKILLED),
    (P_SPEAR, P_SKILLED),
    (P_TRIDENT, P_SKILLED),
    (P_LANCE, P_BASIC),
    (P_BOW, P_BASIC),
    (P_SLING, P_BASIC),
    (P_CROSSBOW, P_BASIC),
    (P_DART, P_BASIC),
    (P_SHURIKEN, P_BASIC),
    (P_BOOMERANG, P_BASIC),
    (P_UNICORN_HORN, P_SKILLED),
    (P_HEALING_SPELL, P_EXPERT),
    (P_DIVINATION_SPELL, P_EXPERT),
    (P_CLERIC_SPELL, P_EXPERT),
    (P_BARE_HANDED_COMBAT, P_BASIC),
];

/// C: Skill_R[]
static SKILL_R: [(i8, i8); 23] = [
    (P_DAGGER, P_EXPERT),
    (P_KNIFE, P_EXPERT),
    (P_SHORT_SWORD, P_EXPERT),
    (P_BROAD_SWORD, P_SKILLED),
    (P_LONG_SWORD, P_SKILLED),
    (P_TWO_HANDED_SWORD, P_BASIC),
    (P_SABER, P_SKILLED),
    (P_CLUB, P_SKILLED),
    (P_MACE, P_SKILLED),
    (P_MORNING_STAR, P_BASIC),
    (P_FLAIL, P_BASIC),
    (P_HAMMER, P_BASIC),
    (P_POLEARMS, P_BASIC),
    (P_SPEAR, P_BASIC),
    (P_CROSSBOW, P_EXPERT),
    (P_DART, P_EXPERT),
    (P_SHURIKEN, P_SKILLED),
    (P_DIVINATION_SPELL, P_SKILLED),
    (P_ESCAPE_SPELL, P_SKILLED),
    (P_MATTER_SPELL, P_SKILLED),
    (P_RIDING, P_BASIC),
    (P_TWO_WEAPON_COMBAT, P_EXPERT),
    (P_BARE_HANDED_COMBAT, P_EXPERT),
];

/// C: Skill_Ran[]
static SKILL_RAN: [(i8, i8); 24] = [
    (P_DAGGER, P_EXPERT),
    (P_KNIFE, P_SKILLED),
    (P_AXE, P_SKILLED),
    (P_PICK_AXE, P_BASIC),
    (P_SHORT_SWORD, P_BASIC),
    (P_MORNING_STAR, P_BASIC),
    (P_FLAIL, P_SKILLED),
    (P_HAMMER, P_BASIC),
    (P_QUARTERSTAFF, P_BASIC),
    (P_POLEARMS, P_SKILLED),
    (P_SPEAR, P_EXPERT),
    (P_TRIDENT, P_BASIC),
    (P_BOW, P_EXPERT),
    (P_SLING, P_EXPERT),
    (P_CROSSBOW, P_EXPERT),
    (P_DART, P_EXPERT),
    (P_SHURIKEN, P_SKILLED),
    (P_BOOMERANG, P_EXPERT),
    (P_WHIP, P_BASIC),
    (P_HEALING_SPELL, P_BASIC),
    (P_DIVINATION_SPELL, P_EXPERT),
    (P_ESCAPE_SPELL, P_BASIC),
    (P_RIDING, P_BASIC),
    (P_BARE_HANDED_COMBAT, P_BASIC),
];

/// C: Skill_S[]
static SKILL_S: [(i8, i8); 20] = [
    (P_DAGGER, P_BASIC),
    (P_KNIFE, P_SKILLED),
    (P_SHORT_SWORD, P_EXPERT),
    (P_BROAD_SWORD, P_SKILLED),
    (P_LONG_SWORD, P_EXPERT),
    (P_TWO_HANDED_SWORD, P_EXPERT),
    (P_SABER, P_BASIC),
    (P_FLAIL, P_SKILLED),
    (P_QUARTERSTAFF, P_BASIC),
    (P_POLEARMS, P_SKILLED),
    (P_SPEAR, P_SKILLED),
    (P_LANCE, P_SKILLED),
    (P_BOW, P_EXPERT),
    (P_SHURIKEN, P_EXPERT),
    (P_ATTACK_SPELL, P_BASIC),
    (P_DIVINATION_SPELL, P_BASIC),
    (P_CLERIC_SPELL, P_SKILLED),
    (P_RIDING, P_SKILLED),
    (P_TWO_WEAPON_COMBAT, P_EXPERT),
    (P_BARE_HANDED_COMBAT, P_MASTER),
];

/// C: Skill_T[]
static SKILL_T: [(i8, i8); 32] = [
    (P_DAGGER, P_EXPERT),
    (P_KNIFE, P_SKILLED),
    (P_AXE, P_BASIC),
    (P_PICK_AXE, P_BASIC),
    (P_SHORT_SWORD, P_EXPERT),
    (P_BROAD_SWORD, P_BASIC),
    (P_LONG_SWORD, P_BASIC),
    (P_TWO_HANDED_SWORD, P_BASIC),
    (P_SABER, P_SKILLED),
    (P_MACE, P_BASIC),
    (P_MORNING_STAR, P_BASIC),
    (P_FLAIL, P_BASIC),
    (P_HAMMER, P_BASIC),
    (P_QUARTERSTAFF, P_BASIC),
    (P_POLEARMS, P_BASIC),
    (P_SPEAR, P_BASIC),
    (P_TRIDENT, P_BASIC),
    (P_LANCE, P_BASIC),
    (P_BOW, P_BASIC),
    (P_SLING, P_BASIC),
    (P_CROSSBOW, P_BASIC),
    (P_DART, P_EXPERT),
    (P_SHURIKEN, P_BASIC),
    (P_BOOMERANG, P_BASIC),
    (P_WHIP, P_BASIC),
    (P_UNICORN_HORN, P_SKILLED),
    (P_DIVINATION_SPELL, P_BASIC),
    (P_ENCHANTMENT_SPELL, P_BASIC),
    (P_ESCAPE_SPELL, P_SKILLED),
    (P_RIDING, P_BASIC),
    (P_TWO_WEAPON_COMBAT, P_SKILLED),
    (P_BARE_HANDED_COMBAT, P_SKILLED),
];

/// C: Skill_V[]
static SKILL_V: [(i8, i8); 20] = [
    (P_DAGGER, P_EXPERT),
    (P_AXE, P_EXPERT),
    (P_PICK_AXE, P_SKILLED),
    (P_SHORT_SWORD, P_SKILLED),
    (P_BROAD_SWORD, P_SKILLED),
    (P_LONG_SWORD, P_EXPERT),
    (P_TWO_HANDED_SWORD, P_EXPERT),
    (P_SABER, P_BASIC),
    (P_HAMMER, P_EXPERT),
    (P_QUARTERSTAFF, P_BASIC),
    (P_POLEARMS, P_SKILLED),
    (P_SPEAR, P_EXPERT),
    (P_TRIDENT, P_BASIC),
    (P_LANCE, P_SKILLED),
    (P_SLING, P_BASIC),
    (P_ATTACK_SPELL, P_BASIC),
    (P_ESCAPE_SPELL, P_BASIC),
    (P_RIDING, P_SKILLED),
    (P_TWO_WEAPON_COMBAT, P_SKILLED),
    (P_BARE_HANDED_COMBAT, P_EXPERT),
];

/// C: Skill_W[]
static SKILL_W: [(i8, i8); 22] = [
    (P_DAGGER, P_EXPERT),
    (P_KNIFE, P_SKILLED),
    (P_AXE, P_SKILLED),
    (P_SHORT_SWORD, P_BASIC),
    (P_CLUB, P_SKILLED),
    (P_MACE, P_BASIC),
    (P_QUARTERSTAFF, P_EXPERT),
    (P_POLEARMS, P_SKILLED),
    (P_SPEAR, P_BASIC),
    (P_TRIDENT, P_BASIC),
    (P_SLING, P_SKILLED),
    (P_DART, P_EXPERT),
    (P_SHURIKEN, P_BASIC),
    (P_ATTACK_SPELL, P_EXPERT),
    (P_HEALING_SPELL, P_SKILLED),
    (P_DIVINATION_SPELL, P_EXPERT),
    (P_ENCHANTMENT_SPELL, P_SKILLED),
    (P_CLERIC_SPELL, P_SKILLED),
    (P_ESCAPE_SPELL, P_EXPERT),
    (P_MATTER_SPELL, P_EXPERT),
    (P_RIDING, P_BASIC),
    (P_BARE_HANDED_COMBAT, P_BASIC),
];

/// The objects that each race gets instead of another.
/// C: inv_subs[]
static INV_SUBS: [(i16, i16, i16); 25] = [
    (PM_ELF, DAGGER, ELVEN_DAGGER),
    (PM_ELF, SPEAR, ELVEN_SPEAR),
    (PM_ELF, SHORT_SWORD, ELVEN_SHORT_SWORD),
    (PM_ELF, BOW, ELVEN_BOW),
    (PM_ELF, ARROW, ELVEN_ARROW),
    (PM_ELF, HELMET, ELVEN_LEATHER_HELM),
    (PM_ELF, CLOAK_OF_DISPLACEMENT, ELVEN_CLOAK),
    (PM_ELF, CRAM_RATION, LEMBAS_WAFER),
    (PM_ORC, DAGGER, ORCISH_DAGGER),
    (PM_ORC, SPEAR, ORCISH_SPEAR),
    (PM_ORC, SHORT_SWORD, ORCISH_SHORT_SWORD),
    (PM_ORC, BOW, ORCISH_BOW),
    (PM_ORC, ARROW, ORCISH_ARROW),
    (PM_ORC, HELMET, ORCISH_HELM),
    (PM_ORC, SMALL_SHIELD, ORCISH_SHIELD),
    (PM_ORC, RING_MAIL, ORCISH_RING_MAIL),
    (PM_ORC, CHAIN_MAIL, ORCISH_CHAIN_MAIL),
    (PM_ORC, CRAM_RATION, TRIPE_RATION),
    (PM_ORC, LEMBAS_WAFER, TRIPE_RATION),
    (PM_DWARF, SPEAR, DWARVISH_SPEAR),
    (PM_DWARF, SHORT_SWORD, DWARVISH_SHORT_SWORD),
    (PM_DWARF, HELMET, DWARVISH_IRON_HELM),
    (PM_DWARF, LEMBAS_WAFER, CRAM_RATION),
    (PM_GNOME, BOW, CROSSBOW),
    (PM_GNOME, ARROW, CROSSBOW_BOLT),
];

/// The hero's equipment slots, in C's order.
/// C: worn[]
const WORN_MASKS: [i64; 16] = [
    W_ARM, W_ARMC, W_ARMH, W_ARMS, W_ARMG, W_ARMF, W_ARMU, W_RINGL, W_RINGR, W_WEP, W_SWAPWEP,
    W_QUIVER, W_AMUL, W_TOOL, W_BALL, W_CHAIN,
];

impl Game {
    /// The hero's slot for equipment mask `mask` (one `W_*` bit).
    fn worn_slot(&mut self, mask: i64) -> &mut Option<ObjectId> {
        let w = &mut self.worn;
        match mask {
            W_ARM => &mut w.body_armor,
            W_ARMC => &mut w.cloak,
            W_ARMH => &mut w.helmet,
            W_ARMS => &mut w.shield,
            W_ARMG => &mut w.gloves,
            W_ARMF => &mut w.boots,
            W_ARMU => &mut w.shirt,
            W_RINGL => &mut w.left_ring,
            W_RINGR => &mut w.right_ring,
            W_WEP => &mut w.weapon,
            W_SWAPWEP => &mut w.swap_weapon,
            W_QUIVER => &mut w.quiver,
            W_AMUL => &mut w.amulet,
            W_TOOL => &mut w.blindfold,
            W_BALL => &mut w.ball,
            W_CHAIN => &mut w.chain,
            _ => unreachable!("not one equipment slot: {mask:#x}"),
        }
    }

    /// Records that the hero knows object type `object`, unless a pauper
    /// (without `override_pauper`).
    /// C: u_init.c:knows_object()
    fn knows_object(&mut self, object: i16, override_pauper: bool) {
        if self.hero.roleplay.pauper && !override_pauper {
            return;
        }
        self.discover_object(object, true, false, false);
    }

    /// Learns the ordinary (non-magical) object types of class `symbol`.
    /// C: u_init.c:knows_class()
    fn knows_class(&mut self, symbol: i8) {
        if self.hero.roleplay.pauper {
            return;
        }
        let first = self.object_types.bases[symbol as usize];
        let last = self.object_types.bases[symbol as usize + 1];
        for kind in first..last {
            let kind = kind as i16;
            if kind == CORNUTHAUM || kind == DUNCE_CAP || kind == SMALL_SHIELD {
                continue;
            }
            let skill = self.object_types.types[kind as usize].subtype;
            if symbol == WEAPON_CLASS {
                // odummy is a weapon of type ct and no artifact.
                let is_pole = skill == P_POLEARMS || skill == P_LANCE;
                if !self.role_if(PM_KNIGHT) && !self.role_if(PM_SAMURAI) && is_pole {
                    continue;
                }
                let is_launcher = (P_BOW..=P_CROSSBOW).contains(&skill);
                let is_ammo = (-P_CROSSBOW..=-P_BOW).contains(&skill);
                let is_spear = skill == P_SPEAR;
                if self.role_if(PM_RANGER) && !is_launcher && !is_ammo && !is_spear {
                    continue;
                }
                if self.role_if(PM_ROGUE) && skill != P_DAGGER {
                    continue;
                }
            }
            let class = &self.object_types.types[kind as usize];
            if class.class == symbol && !class.magic {
                self.knows_object(kind, false);
            }
        }
    }

    /// C macro: you.h:Role_if()
    fn role_if(&self, species: i16) -> bool {
        self.role.species == species
    }

    /// The role's starting inventory and the object types it knows. C
    /// starts the turn counter here.
    /// C: u_init.c:u_init_role()
    fn hero_init_role(&mut self) {
        self.moves = 1;
        match self.role.species {
            PM_ARCHEOLOGIST => {
                self.initial_inventory(&INI_ARCHEOLOGIST);
                if self.rng.below(10) == 0 {
                    self.initial_inventory(&INI_TINOPENER);
                } else if self.rng.below(4) == 0 {
                    self.initial_inventory(&INI_LAMP);
                } else if self.rng.below(5) == 0 {
                    self.initial_inventory(&INI_MAGICMARKER);
                }
                self.knows_object(SACK, false);
                self.knows_object(TOUCHSTONE, false);
            }
            PM_BARBARIAN => {
                if self.rng.below(100) >= 50 {
                    self.initial_inventory(&INI_BARBARIAN_0);
                } else {
                    self.initial_inventory(&INI_BARBARIAN_1);
                }
                if self.rng.below(6) == 0 {
                    self.initial_inventory(&INI_LAMP);
                }
                self.knows_class(WEAPON_CLASS);
                self.knows_class(ARMOR_CLASS);
            }
            PM_CAVE_DWELLER => self.initial_inventory(&INI_CAVE_MAN),
            PM_HEALER => {
                self.hero.starting_gold = i64::from(self.rng.range(1000, 1001));
                self.initial_inventory(&INI_HEALER);
                if self.rng.below(25) == 0 {
                    self.initial_inventory(&INI_LAMP);
                }
                self.knows_object(POT_FULL_HEALING, false);
            }
            PM_KNIGHT => {
                self.initial_inventory(&INI_KNIGHT);
                self.knows_class(WEAPON_CLASS);
                self.knows_class(ARMOR_CLASS);
                self.hero.properties[JUMPING].intrinsic |= FROMOUTSIDE;
            }
            PM_MONK => {
                let m_spell: [&[StartingItem]; 3] = [
                    &INI_HEALING_BOOK,
                    &INI_PROTECTION_BOOK,
                    &INI_CONFUSE_MONSTER_BOOK,
                ];
                self.initial_inventory(&INI_MONK);
                let book = m_spell[(self.rng.below(90) / 30) as usize];
                self.initial_inventory(book);
                if self.rng.below(4) == 0 {
                    self.initial_inventory(&INI_MAGICMARKER);
                } else if self.rng.below(10) == 0 {
                    self.initial_inventory(&INI_LAMP);
                }
                self.knows_class(ARMOR_CLASS);
                self.knows_object(SHURIKEN, false);
            }
            PM_CLERIC => {
                self.initial_inventory(&INI_PRIEST);
                if self.rng.below(5) == 0 {
                    self.initial_inventory(&INI_MAGICMARKER);
                } else if self.rng.below(10) == 0 {
                    self.initial_inventory(&INI_LAMP);
                }
                self.knows_object(POT_WATER, true);
            }
            PM_RANGER => {
                self.initial_inventory(&INI_RANGER);
                self.knows_class(WEAPON_CLASS);
            }
            PM_ROGUE => {
                self.hero.starting_gold = 0;
                self.initial_inventory(&INI_ROGUE);
                if self.rng.below(5) == 0 {
                    self.initial_inventory(&INI_BLINDFOLD);
                }
                self.knows_object(SACK, false);
                self.knows_class(WEAPON_CLASS);
            }
            PM_SAMURAI => {
                self.initial_inventory(&INI_SAMURAI);
                if self.rng.below(5) == 0 {
                    self.initial_inventory(&INI_BLINDFOLD);
                }
                self.knows_class(WEAPON_CLASS);
                self.knows_class(ARMOR_CLASS);
                for i in MAXOCLASSES as i16..NUM_OBJECTS {
                    if self.object_types.types[i as usize].magic {
                        continue;
                    }
                    if crate::object::types::JAPANESE_ITEMS.contains(&i) {
                        self.knows_object(i, false);
                    }
                }
            }
            PM_TOURIST => {
                self.hero.starting_gold = i64::from(self.rng.roll(1000));
                self.initial_inventory(&INI_TOURIST);
                if self.rng.below(25) == 0 {
                    self.initial_inventory(&INI_TINOPENER);
                } else if self.rng.below(25) == 0 {
                    self.initial_inventory(&INI_LEASH);
                } else if self.rng.below(25) == 0 {
                    self.initial_inventory(&INI_TOWEL);
                } else if self.rng.below(20) == 0 {
                    self.initial_inventory(&INI_MAGICMARKER);
                }
            }
            PM_VALKYRIE => {
                self.initial_inventory(&INI_VALKYRIE);
                if self.rng.below(6) == 0 {
                    self.initial_inventory(&INI_LAMP);
                }
                self.knows_class(WEAPON_CLASS);
                self.knows_class(ARMOR_CLASS);
            }
            PM_WIZARD => {
                self.initial_inventory(&INI_WIZARD);
                if self.rng.below(5) == 0 {
                    self.initial_inventory(&INI_BLINDFOLD);
                }
            }
            _ => {}
        }
        self.no_create_types = [STRANGE_OBJECT; 4];
    }

    /// The race's extra starting objects and the object types it knows.
    /// C: u_init.c:u_init_race()
    fn hero_init_race(&mut self) {
        match self.race.species {
            PM_ELF => {
                if self.role_if(PM_CLERIC) || self.role_if(PM_WIZARD) {
                    const TROTYP: [i16; 6] = [
                        WOODEN_FLUTE,
                        TOOLED_HORN,
                        WOODEN_HARP,
                        BELL,
                        BUGLE,
                        LEATHER_DRUM,
                    ];
                    let object_type = TROTYP[self.rng.below(TROTYP.len() as i32) as usize];
                    self.initial_inventory(&[starting_item(object_type, 0, TOOL_CLASS, 1, 1, 0)]);
                }
                for object_type in [
                    ELVEN_SHORT_SWORD,
                    ELVEN_ARROW,
                    ELVEN_BOW,
                    ELVEN_SPEAR,
                    ELVEN_DAGGER,
                    ELVEN_BROADSWORD,
                    ELVEN_MITHRIL_COAT,
                    ELVEN_LEATHER_HELM,
                    ELVEN_SHIELD,
                    ELVEN_BOOTS,
                    ELVEN_CLOAK,
                ] {
                    self.knows_object(object_type, false);
                }
            }
            PM_DWARF => {
                for object_type in [
                    DWARVISH_SPEAR,
                    DWARVISH_SHORT_SWORD,
                    DWARVISH_MATTOCK,
                    DWARVISH_IRON_HELM,
                    DWARVISH_MITHRIL_COAT,
                    DWARVISH_CLOAK,
                    DWARVISH_ROUNDSHIELD,
                ] {
                    self.knows_object(object_type, false);
                }
            }
            PM_ORC => {
                if !self.role_if(PM_WIZARD) {
                    self.initial_inventory(&INI_XTRA_FOOD);
                }
                for object_type in [
                    ORCISH_SHORT_SWORD,
                    ORCISH_ARROW,
                    ORCISH_BOW,
                    ORCISH_SPEAR,
                    ORCISH_DAGGER,
                    ORCISH_CHAIN_MAIL,
                    ORCISH_RING_MAIL,
                    ORCISH_HELM,
                    ORCISH_SHIELD,
                    URUK_HAI_SHIELD,
                    ORCISH_CLOAK,
                ] {
                    self.knows_object(object_type, false);
                }
            }
            _ => {}
        }
    }

    /// Raises strength, then constitution, until the hero can carry the
    /// starting inventory.
    /// C: u_init.c:u_init_carry_attr_boost()
    fn hero_init_carry_attribute_boost(&mut self) {
        while self.inventory_weight() > 0 {
            if self.adjust_attribute(A_STR, 1, 1) {
                continue;
            }
            if self.adjust_attribute(A_CON, 1, 1) {
                continue;
            }
            break;
        }
    }

    /// Initializes the hero, except inventory, attributes, skills and
    /// discoveries.
    /// C: u_init.c:u_init_misc()
    pub fn hero_init_misc(&mut self) {
        let roleplay = self.hero.roleplay;
        self.flags.female = self.flags.initial_gender != 0;
        self.flags.beginner = true;
        // C zeroes u, then sets the game's birthday from the clock, which
        // may be fixed (StartupOptions::birthday).
        self.hero = crate::game::Hero::default();
        self.hero.roleplay = roleplay;

        self.hero.level.level = 1;
        self.hero.previous_level.level = 0;
        self.hero.destination_level = self.hero.level;
        self.hero.moved = false;
        self.hero.deaths = 0;
        self.hero.rises_as = NON_PM;
        self.hero.current_species = self.role.species;
        self.hero.original_species = self.role.species;
        self.hero.lycanthropy = NON_PM;
        self.set_hero_as_monster();

        self.hero.experience_level = 0;
        let hit_points = self.new_hit_points();
        self.hero.hit_points = hit_points;
        self.hero.max_hit_points = hit_points;
        self.hero.peak_hit_points = hit_points;
        let energy = self.new_energy();
        self.hero.energy = energy;
        self.hero.max_energy = energy;
        self.hero.peak_energy = energy;
        self.hero.spell_protection = 0;
        self.adjust_abilities(0, 1);
        self.hero.experience_level = 1;
        self.hero.max_experience_level = 1;

        self.init_hero_hunger();
        for spell in &mut self.spellbook {
            spell.id = NO_SPELL;
        }
        self.hero.prayer_timeout = 300;
        let align = crate::tables::ALIGNS[self.flags.initial_alignment as usize].value;
        self.hero.base_alignments = [align, align];
        self.hero.alignment.kind = align;

        self.hero.night_vision_range = 1;
        self.hero.xray_range = -1;
        self.hero.unblind_telepathy_range = -1;
        if self.hero.roleplay.blind {
            self.hero.properties[BLINDED].intrinsic |= FROMOUTSIDE;
        }
        self.hero.handedness = if self.rng.below(10) != 0 {
            RIGHT_HANDED
        } else {
            LEFT_HANDED
        };
        self.max_rank_title_length();
    }

    /// The longest rank title of the role, for the status line.
    /// C: botl.c:max_rank_sz()
    pub(crate) fn max_rank_title_length(&mut self) {
        let mut max_roll = 0;
        for rank in &self.role.rank {
            for title in [rank.male, rank.female].into_iter().flatten() {
                max_roll = max_roll.max(title.len());
            }
        }
        self.max_rank_title_length = max_roll as i32;
    }

    /// The hero starts out not hungry.
    /// C: eat.c:init_uhunger()
    pub(crate) fn init_hero_hunger(&mut self) {
        self.display_state.update_status =
            self.hero.hunger_state != NOT_HUNGRY || self.hero.attribute_temporary.values[A_STR] < 0;
        self.hero.nutrition = 900;
        self.hero.hunger_state = NOT_HUNGRY;
        if self.hero.attribute_temporary.values[A_STR] < 0 {
            self.hero.attribute_temporary.values[A_STR] = 0;
            self.encumbrance_message();
        }
    }

    /// Sets the hero's form-given properties from `u.umonnum`.
    /// C: polyself.c:set_uasmon()
    /// C: mondata.c:set_mon_data()
    /// C: mon.c:valid_vampshiftform()
    pub(crate) fn set_hero_as_monster(&mut self) {
        let monster_type = self.monster_types[self.hero.current_species as usize];
        // Prorate unused movement if the new form is slower.
        let old_speed = std::mem::replace(&mut self.hero.form_speed, i32::from(monster_type.speed));
        if self.hero.form_speed < old_speed {
            self.hero.movement =
                (i32::from(self.hero.movement) * self.hero.form_speed / old_speed) as i16;
        }
        let shifter_species = self.hero.shapeshifter_species;
        let was_shifted_vampire = shifter_species >= LOW_PM
            && self.monster_types[shifter_species as usize].is_vampire()
            && (self.hero.current_species == PM_VAMPIRE_BAT
                || self.hero.current_species == PM_FOG_CLOUD
                || (self.hero.current_species == PM_WOLF && shifter_species != PM_VAMPIRE));
        if self.hero.properties[PROT_FROM_SHAPE_CHANGERS].extrinsic != 0
            || self.hero.properties[PROT_FROM_SHAPE_CHANGERS].intrinsic != 0
        {
            self.hero.shapeshifter_species = NON_PM;
        } else if monster_type.is_vampire() {
            self.hero.shapeshifter_species = self.hero.current_species;
        } else if !was_shifted_vampire {
            self.hero.shapeshifter_species = NON_PM;
        }
        self.hero.vampire_species = self.hero.shapeshifter_species;

        let resistances = monster_type.resists;
        // What the wielded weapon does is not due to the form.
        let weapon = self.worn.weapon.take();
        let resists_drain = self.resists_level_drain(crate::monster::traits::Creature::Hero);
        self.worn.weapon = weapon;
        let props = [
            (FIRE_RES, resistances & MR_FIRE != 0),
            (COLD_RES, resistances & MR_COLD != 0),
            (SLEEP_RES, resistances & MR_SLEEP != 0),
            (DISINT_RES, resistances & MR_DISINT != 0),
            (SHOCK_RES, resistances & MR_ELEC != 0),
            (POISON_RES, resistances & MR_POISON != 0),
            (ACID_RES, resistances & MR_ACID != 0),
            (STONE_RES, resistances & MR_STONE != 0),
            (DRAIN_RES, resists_drain),
            (
                ANTIMAGIC,
                monster_type.has_damage_type(AD_MAGM)
                    || self.hero.current_species == PM_BABY_GRAY_DRAGON
                    || monster_type.has_damage_type(AD_RBRE),
            ),
            (
                SICK_RES,
                monster_type.symbol == S_FUNGUS || self.hero.current_species == PM_GHOUL,
            ),
            (
                STUNNED,
                self.hero.current_species == PM_STALKER || monster_type.is_bat(),
            ),
            (HALLUC_RES, monster_type.has_damage_type(AD_HALU)),
            (SEE_INVIS, monster_type.perceives()),
            (TELEPAT, monster_type.telepathic()),
            (INFRAVISION, {
                let form = if self.hero_polymorphed() {
                    monster_type
                } else {
                    self.monster_types[self.race.species as usize]
                };
                form.infravision()
            }),
            (INVIS, monster_type.species_invisible()),
            (TELEPORT, monster_type.can_teleport()),
            (TELEPORT_CONTROL, monster_type.control_teleport()),
            (LEVITATION, monster_type.is_floater()),
            (
                FLYING,
                monster_type.is_flyer() && !monster_type.is_floater(),
            ),
            (SWIMMING, monster_type.is_swimmer()),
            (PASSES_WALLS, monster_type.passes_walls()),
            (REGENERATION, monster_type.regenerates()),
            (REFLECTING, self.hero.current_species == PM_SILVER_DRAGON),
            (BLINDED, !monster_type.has_eyes()),
            (
                BLND_RES,
                monster_type
                    .damage_type_from_attack(AD_BLND, AT_EXPL)
                    .is_some()
                    || monster_type
                        .damage_type_from_attack(AD_BLND, AT_GAZE)
                        .is_some(),
            ),
        ];
        for (prop, on) in props {
            let p = &mut self.hero.properties[prop];
            if on {
                p.intrinsic |= FROMFORM;
            } else {
                p.intrinsic &= !FROMFORM;
            }
        }
        // Whether the hero flies depends on their steed, which is not known yet
        // in a game that is being restored; what it blocks is saved.
        if self.program_state.restoring == crate::game::Restoring::No {
            self.float_vs_flight();
        }
        self.polymorph_senses();
        if self.status_lines.initialized {
            self.status_initialize(true);
        } else {
            self.display_state.redraw_status = true;
        }
        // This has just done what that is meant to trigger.
        self.loop_state.lycanthropy_changes = 0;
    }

    /// C macro: you.h:Upolyd
    pub fn hero_polymorphed(&self) -> bool {
        self.hero.current_species != self.hero.original_species
    }

    /// Whether levitation blocks flying, and being stuck in the floor
    /// blocks levitation.
    /// C: polyself.c:float_vs_flight()
    pub(crate) fn float_vs_flight(&mut self) {
        let stuck_in_floor = self.hero.trap_turns != 0 && self.hero.trap_type != TT_PIT;
        let level = self.hero.properties[LEVITATION];
        let flying_property = self.hero.properties[FLYING];
        let levitating = level.intrinsic != 0 || level.extrinsic != 0;
        if levitating
            || ((flying_property.intrinsic != 0 || flying_property.extrinsic != 0)
                && stuck_in_floor)
        {
            self.hero.properties[FLYING].blocked |= I_SPECIAL;
        } else {
            self.hero.properties[FLYING].blocked &= !I_SPECIAL;
        }
        if levitating && stuck_in_floor {
            self.hero.properties[LEVITATION].blocked |= I_SPECIAL;
        } else {
            self.hero.properties[LEVITATION].blocked &= !I_SPECIAL;
        }
        self.steed_vs_stealth();
        self.display_state.update_status = true;
    }

    /// Riding blocks stealth unless hero and steed fly.
    /// C: polyself.c:steed_vs_stealth()
    pub(crate) fn steed_vs_stealth(&mut self) {
        if self.hero.steed.is_some() && !self.flying() && !self.levitation() {
            self.hero.properties[STEALTH].blocked |= FROMOUTSIDE;
        } else {
            self.hero.properties[STEALTH].blocked &= !FROMOUTSIDE;
        }
    }

    /// The monster types the hero's form senses.
    /// C: polyself.c:polysense()
    fn polymorph_senses(&mut self) {
        let mut warned_species = NON_PM;
        let warning_type = &mut self.action_context.warning_type;
        warning_type.species_index = NON_PM;
        warning_type.species = None;
        warning_type.polymorphed = 0;
        self.hero.properties[WARN_OF_MON].intrinsic &= !FROMRACE;
        match self.hero.current_species {
            PM_PURPLE_WORM | PM_BABY_PURPLE_WORM => warned_species = PM_SHRIEKER,
            PM_VAMPIRE | PM_VAMPIRE_LEADER => {
                self.action_context.warning_type.polymorphed = M2_HUMAN | M2_ELF;
                self.hero.properties[WARN_OF_MON].intrinsic |= FROMRACE;
                return;
            }
            _ => {}
        }
        if warned_species >= LOW_PM {
            self.action_context.warning_type.species_index = warned_species;
            self.action_context.warning_type.species = Some(warned_species as usize);
            self.hero.properties[WARN_OF_MON].intrinsic |= FROMRACE;
        }
    }

    /// The quantity of a starting object.
    /// C: u_init.c:trquan()
    fn starting_quantity(&mut self, item: &StartingItem) -> i64 {
        if item.quantity_min == 0 {
            return 1;
        }
        i64::from(item.quantity_min)
            + i64::from(
                self.rng
                    .below(i32::from(item.quantity_max) - i32::from(item.quantity_min) + 1),
            )
    }

    /// The skills the role can learn.
    /// C: u_init.c:skills_for_role()
    fn skills_for_role(&self) -> &'static [(i8, i8)] {
        match self.role.species {
            PM_ARCHEOLOGIST => &SKILL_A,
            PM_BARBARIAN => &SKILL_B,
            PM_CAVE_DWELLER => &SKILL_C,
            PM_HEALER => &SKILL_H,
            PM_KNIGHT => &SKILL_K,
            PM_MONK => &SKILL_MON,
            PM_CLERIC => &SKILL_P,
            PM_RANGER => &SKILL_RAN,
            PM_ROGUE => &SKILL_R,
            PM_SAMURAI => &SKILL_S,
            PM_TOURIST => &SKILL_T,
            PM_VALKYRIE => &SKILL_V,
            PM_WIZARD => &SKILL_W,
            _ => panic!("No skills found for role"),
        }
    }

    /// Whether the role cannot learn the school of spellbook `object_type`.
    /// C: u_init.c:restricted_spell_discipline()
    fn restricted_spell_discipline(&self, object_type: i16) -> bool {
        let this_skill = self.spell_skill_type(object_type);
        !self
            .skills_for_role()
            .iter()
            .any(|&(skill, _)| skill == this_skill)
    }

    /// C: spell.c:spell_skilltype()
    pub(crate) fn spell_skill_type(&self, book_type: i16) -> i8 {
        self.object_types.types[book_type as usize].subtype
    }

    /// A random object of class `class` that is neither too powerful nor
    /// useless for a new hero.
    /// C: u_init.c:ini_inv_mkobj_filter()
    fn initial_inventory_make_object_filter(
        &mut self,
        class: i8,
        got_level1_spellbook: bool,
    ) -> ObjectId {
        let mut object = self.make_random_object(class, false);
        let mut object_type = self.objects.get(object).kind;
        let mut tries = 0;
        while object_type == WAN_WISHING
            || self.no_create_types.contains(&object_type)
            || object_type == RIN_LEVITATION
            || object_type == POT_HALLUCINATION
            || object_type == POT_ACID
            || object_type == SCR_AMNESIA
            || object_type == SCR_FIRE
            || object_type == SCR_BLANK_PAPER
            || object_type == SPE_BLANK_PAPER
            || object_type == RIN_AGGRAVATE_MONSTER
            || object_type == RIN_HUNGER
            || object_type == WAN_NOTHING
            || (object_type == RIN_POISON_RESISTANCE && self.race.species == PM_ORC)
            || (object_type == SCR_ENCHANT_WEAPON && self.role_if(PM_MONK))
            || (object_type == SPE_FORCE_BOLT && self.role_if(PM_WIZARD))
            || (self.objects.get(object).class == SPBOOK_CLASS
                && (i32::from(self.object_types.types[object_type as usize].spell_level())
                    > if got_level1_spellbook { 3 } else { 1 }
                    || self.restricted_spell_discipline(object_type)))
            || object_type == SPE_NOVEL
        {
            self.free_object(object);
            tries += 1;
            if tries > 1000 {
                object = self.make_object(PANCAKE, true, false);
                break;
            }
            object = self.make_random_object(class, false);
            object_type = self.objects.get(object).kind;
        }
        object
    }

    /// Substitutes the race's version of a starting object.
    /// C: u_init.c:ini_inv_obj_substitution()
    fn initial_inventory_substitution(&mut self, object: ObjectId) -> i16 {
        if self.race.species != PM_HUMAN {
            let object_type = self.objects.get(object).kind;
            if let Some(&(_, _, substitute)) = INV_SUBS
                .iter()
                .find(|&&(race, item, _)| race == self.race.species && item == object_type)
            {
                self.objects.get_mut(object).kind = substitute;
            }
        }
        self.objects.get(object).kind
    }

    /// Makes a starting object known and sets its quantity, enchantment
    /// and blessing; true to stop making more like it.
    /// C: u_init.c:ini_inv_adjust_obj()
    fn initial_inventory_adjust_object(&mut self, item: &StartingItem, object: ObjectId) -> bool {
        let mut stop = false;
        if item.class == COIN_CLASS {
            self.objects.get_mut(object).quantity = self.hero.starting_gold;
        } else {
            let object_type = self.objects.get(object).kind;
            let class = self.object_types.types[object_type as usize];
            let chaotic = self.hero.alignment.kind == A_CHAOTIC;
            let o = self.objects.get_mut(object);
            if class.uses_known {
                o.known = true;
            }
            o.description_known = true;
            o.buc_known = true;
            o.erosion_proof_known = true;
            if Self::is_container(object_type) || object_type == STATUE {
                o.contents_known = true;
                o.lock_known = true;
                o.trapped = false;
            }
            o.cursed = false;
            if o.poisoned() && !chaotic {
                o.trapped = false; // C opoisoned
            }
            if o.class == WEAPON_CLASS || o.class == TOOL_CLASS {
                let quantity = self.starting_quantity(item);
                self.objects.get_mut(object).quantity = quantity;
                stop = true;
            } else if o.class == GEM_CLASS
                && matches!(object_type, LUCKSTONE | LOADSTONE | FLINT | TOUCHSTONE)
                && object_type != FLINT
            {
                o.quantity = 1;
            }
            if item.enchantment != UNDEF_SPE {
                self.objects.get_mut(object).special = item.enchantment;
                if item.object_type == MAGIC_MARKER && self.objects.get(object).special < 96 {
                    let extra = self.rng.below(4) as i8;
                    self.objects.get_mut(object).special += extra;
                }
            } else if class.class == RING_CLASS
                && class.charged
                && self.objects.get(object).special <= 0
            {
                let special = self.rng.exponential(3, self.hero.experience_level) as i8;
                self.objects.get_mut(object).special = special;
            }
            if item.blessing != UNDEF_BLESS {
                self.objects.get_mut(object).blessed = item.blessing != 0;
            }
        }
        let weight = self.weight(object) as u32;
        self.objects.get_mut(object).weight = weight;
        stop
    }

    /// Wears, wields or learns a starting object, and discovers its type.
    /// C: u_init.c:ini_inv_use_obj()
    fn initial_inventory_use_object(&mut self, object: ObjectId) {
        let o = self.objects.get(object).clone();
        let class = self.object_types.types[o.kind as usize];
        if self.object_types.description(o.kind as usize).is_some() && o.known {
            self.discover_object(o.kind, true, true, false);
        }
        if o.kind == OIL_LAMP {
            self.discover_object(POT_OIL, true, true, false);
        }
        let armor_category = class.subtype;
        if o.class == ARMOR_CLASS {
            let w = self.worn;
            let weapon_bimanual = w.weapon.is_some_and(|u| self.bimanual(u));
            if armor_category == ARM_SHIELD && w.shield.is_none() && !weapon_bimanual {
                self.set_two_weapon(false);
                self.set_worn(Some(object), W_ARMS);
            } else if armor_category == ARM_HELM && w.helmet.is_none() {
                self.set_worn(Some(object), W_ARMH);
            } else if armor_category == ARM_GLOVES && w.gloves.is_none() {
                self.set_worn(Some(object), W_ARMG);
            } else if armor_category == ARM_SHIRT && w.shirt.is_none() {
                self.set_worn(Some(object), W_ARMU);
            } else if armor_category == ARM_CLOAK && w.cloak.is_none() {
                self.set_worn(Some(object), W_ARMC);
            } else if armor_category == ARM_BOOTS && w.boots.is_none() {
                self.set_worn(Some(object), W_ARMF);
            } else if armor_category == ARM_SUIT && w.body_armor.is_none() {
                self.set_worn(Some(object), W_ARM);
            }
        }
        if o.class == WEAPON_CLASS
            || self.is_weapon_tool(object)
            || o.kind == TIN_OPENER
            || o.kind == FLINT
            || o.kind == ROCK
        {
            if self.is_ammo(object) || self.is_missile(object) {
                if self.worn.quiver.is_none() {
                    self.set_quiver(Some(object));
                }
            } else if self.worn.weapon.is_none()
                && (self.worn.shield.is_none() || !self.bimanual(object))
            {
                self.set_weapon(Some(object));
            } else if self.worn.swap_weapon.is_none() {
                self.set_swap_weapon(Some(object));
            }
        }
        if o.class == SPBOOK_CLASS && o.kind != SPE_BLANK_PAPER {
            self.initial_spell(object);
        }
    }

    /// Gives the hero the objects `items` describe.
    /// C: u_init.c:ini_inv()
    fn initial_inventory(&mut self, items: &[StartingItem]) {
        if self.hero.roleplay.pauper {
            return;
        }
        let mut got_level1_spell = false;
        let mut i = 0;
        let mut quantity = items.first().map_or(1, |t| self.starting_quantity(t));
        while let Some(item) = items.get(i) {
            let object = if item.object_type != UNDEF_TYP {
                self.make_object(item.object_type, true, false)
            } else {
                let object =
                    self.initial_inventory_make_object_filter(item.class, got_level1_spell);
                let object_type = self.objects.get(object).kind;
                match object_type {
                    WAN_POLYMORPH | RIN_POLYMORPH | POT_POLYMORPH => {
                        self.no_create_types[0] = RIN_POLYMORPH_CONTROL;
                    }
                    RIN_POLYMORPH_CONTROL => {
                        self.no_create_types[0] = RIN_POLYMORPH;
                        self.no_create_types[1] = SPE_POLYMORPH;
                        self.no_create_types[2] = POT_POLYMORPH;
                    }
                    _ => {}
                }
                let class = self.objects.get(object).class;
                if class == RING_CLASS || class == SPBOOK_CLASS {
                    self.no_create_types[3] = object_type;
                }
                object
            };
            self.initial_inventory_substitution(object);
            if self.hero.roleplay.nudist && self.objects.get(object).class == ARMOR_CLASS {
                self.free_object(object);
                i += 1;
                // C goes on without drawing a new quantity.
                continue;
            }
            if self.initial_inventory_adjust_object(item, object) {
                quantity = 1;
            }
            let object = self.add_to_inventory(object);
            let o = self.objects.get(object);
            if o.class == SPBOOK_CLASS
                && self.object_types.types[o.kind as usize].spell_level() == 1
            {
                got_level1_spell = true;
            }
            quantity -= 1;
            if quantity != 0 {
                continue;
            }
            i += 1;
            quantity = items.get(i).map_or(1, |t| self.starting_quantity(t));
        }
    }

    /// Gives the hero the starting inventory and attributes.
    /// C: u_init.c:u_init_inventory_attrs()
    pub fn hero_init_inventory_attributes(&mut self) {
        self.last_inventory_letter = 51;
        // What an earlier roll gave.
        while let Some(object) = self.inventory {
            self.use_up_all(object);
        }
        self.hero.starting_gold = 0;
        self.hero_init_role();
        self.hero_init_race();
        if self.flags.explore {
            self.initial_inventory(&INI_WISHING);
        }
        if self.hero.starting_gold != 0 {
            self.initial_inventory(&INI_MONEY);
        }
        self.hero.starting_gold += self.hidden_gold(true);
        self.init_attributes(75);
        self.vary_initial_attributes();
        self.hero_init_carry_attribute_boost();
    }

    /// Takes the skills that a pauper should not have, for two to choose, and
    /// has them know one thing that matters to their role.
    /// C: u_init.c:pauper_reinit()
    fn reset_pauper(&mut self) {
        if !self.hero.roleplay.pauper {
            return;
        }
        for skill in &mut self.hero.weapon_skills.0 {
            if skill.skill > P_UNSKILLED.into() {
                skill.skill = P_UNSKILLED.into();
                skill.advance = 0;
            }
        }
        self.hero.skill_slots = 2;
        let known = match self.role.species {
            PM_HEALER => SPE_HEALING,
            PM_CLERIC | PM_KNIGHT | PM_MONK => SPE_PROTECTION,
            PM_WIZARD => SPE_FORCE_BOLT,
            PM_ARCHEOLOGIST => TOUCHSTONE,
            PM_CAVE_DWELLER => FLINT,
            PM_ROGUE | PM_TOURIST => SACK,
            // Not worth much, but it has another name for them.
            PM_SAMURAI => FOOD_RATION,
            _ => return,
        };
        self.knows_object(known, true);
    }

    /// Shows the hero's attributes and inventory, and asks if the player wants
    /// others.
    /// C: invent.c:reroll_menu()
    pub(crate) fn asks_for_reroll(&mut self) -> bool {
        use crate::display::NO_GLYPH;
        use crate::interface::window::{TextAttribute, WindowKind};
        use crate::interface::window_helpers::{
            MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, NO_COLOR, PICK_ONE,
        };
        let window = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(window, MENU_BEHAVE_STANDARD);
        let add = |game: &mut Self, key, glyph, text: &str, selectable| {
            game.add_menu(
                window,
                glyph,
                key,
                0,
                TextAttribute::NONE.0,
                NO_COLOR,
                text,
                MENU_ITEMFLAGS_NONE,
                selectable,
            );
        };
        let (play, reroll) = if self.flags.lootabc {
            (0, 0)
        } else {
            (b'p', b'r')
        };
        let no = NO_GLYPH;
        add(self, play, no, "start the game with this character", true);
        add(self, reroll, no, "reroll another character", true);
        add(self, 0, no, "", false);
        // Identify what there is, without discovering it.
        self.instance_flags.override_id += 1;
        for object in self.objects.object_chain(self.inventory) {
            let glyph = self.object_to_glyph(object);
            let name = self.distant_name(object, Self::full_object_name);
            add(self, 0, glyph, &name, false);
        }
        self.instance_flags.override_id -= 1;
        add(self, 0, no, "", false);
        let attributes = self.attribute_summary();
        add(self, 0, no, &attributes, false);
        self.window.end_menu(window, Some("Reroll this character?"));
        let picks = self.select_menu(window, PICK_ONE);
        let rerolls = match picks.as_deref().and_then(<[_]>::first) {
            Some(pick) => pick.line == 1,
            None => self.y_n("Reroll this character?") == b'y',
        };
        self.destroy_window(window);
        if rerolls {
            self.hero.roleplay.reroll_count += 1;
        }
        rerolls
    }

    /// Uses the starting inventory, then sets up skills, spell energy and
    /// armor class.
    /// C: u_init.c:u_init_skills_discoveries()
    pub fn hero_init_skills_discoveries(&mut self) {
        let mut object = self.inventory;
        while let Some(item) = object {
            self.initial_inventory_use_object(item);
            object = self.objects.get(item).next;
        }
        self.skill_init(self.skills_for_role());
        self.reset_pauper();
        if self.spell_count() != 0 && self.hero.max_energy < 5 {
            let energy = 5; // C SPELL_LEV_PW(1)
            self.hero.energy = energy;
            self.hero.max_energy = energy;
            self.hero.peak_energy = energy;
            let hero_level = self.hero.experience_level as usize;
            self.hero.energy_increases[hero_level] = energy as i16;
        }
        self.find_armor_class();
    }

    // invent.c

    /// Adds free object `object` to the inventory, merging it into a stack if
    /// it can; returns what it became.
    /// C: invent.c:addinv()
    /// C: invent.c:addinv_core0()
    pub(crate) fn add_to_inventory(&mut self, object: ObjectId) -> ObjectId {
        self.add_to_inventory_before(object, None)
    }

    /// Puts free object `object` back in the inventory, as it is, before
    /// object `before`; as [`Game::add_to_inventory`] does if that is not there.
    /// C: invent.c:addinv_before()
    pub(crate) fn add_to_inventory_before(
        &mut self,
        object: ObjectId,
        before: Option<ObjectId>,
    ) -> ObjectId {
        let object = self.add_to_inventory_at(object, before);
        self.update_inventory();
        object
    }

    /// [`Game::add_to_inventory`] without showing the inventory, as C's
    /// `update_perm_invent` asks.
    /// C: invent.c:addinv_core0()
    pub(crate) fn add_to_inventory_core0(&mut self, item: ObjectId) -> ObjectId {
        self.add_to_inventory_at(item, None)
    }

    /// C: invent.c:addinv_core0()
    fn add_to_inventory_at(&mut self, item: ObjectId, before: Option<ObjectId>) -> ObjectId {
        let o = self.objects.get_mut(item);
        assert!(o.location == OBJ_FREE, "addinv: obj not free");
        assert!(
            o.how_lost != LOST_EXPLODING,
            "an exploding object can't be carried"
        );
        o.no_charge = false;
        if o.contents.is_some() {
            self.picked_container(item);
        }
        let o = self.objects.get_mut(item);
        let was_thrown = o.how_lost == LOST_THROWN;
        o.how_lost = LOST_NONE;
        if std::mem::take(&mut self.loot_reset_just_picked) {
            self.reset_just_picked();
        }
        self.add_to_inventory_core1(item);

        let mut item = item;
        let added = 'added: {
            // For addinv_before(); if something has been removed and is now
            // being reinserted, try to put it in the same place instead of
            // merging or placing at end; for thrown-and-return weapon.
            if before.is_some()
                && let Some(previous) = self
                    .objects
                    .object_chain(self.inventory)
                    .into_iter()
                    .find(|&o| self.objects.get(o).next == before)
            {
                self.objects.get_mut(item).next = before;
                self.objects.get_mut(previous).next = Some(item);
                self.objects.get_mut(item).location = OBJ_INVENT;
                break 'added item;
            }
            if let Some(q) = self.worn.quiver
                && let Some(merged) = self.merged(q, item)
            {
                break 'added merged;
            }
            let mut previous = None;
            let mut object = self.inventory;
            while let Some(o) = object {
                if let Some(merged) = self.merged(o, item) {
                    break 'added merged;
                }
                previous = Some(o);
                object = self.objects.get(o).next;
            }
            self.assign_inventory_letter(item);
            match previous {
                Some(p) if !self.flags.invlet_constant => {
                    self.objects.get_mut(p).next = Some(item);
                    self.objects.get_mut(item).next = None;
                }
                _ => {
                    self.objects.get_mut(item).next = self.inventory;
                    self.inventory = Some(item);
                    if self.flags.invlet_constant {
                        self.reorder_inventory();
                    }
                }
            }
            self.objects.get_mut(item).location = OBJ_INVENT;
            // Fill empty quiver if it was thrown; Mjollnir that failed to
            // return is not to go there.
            if was_thrown
                && self.flags.pickup_thrown
                && self.worn.quiver.is_none()
                && i16::from(self.objects.get(item).artifact) != ART_MJOLLNIR
                && self.objects.get(item).kind != AKLYS
                && (self.is_throwing_weapon(item) || self.is_ammo(item))
            {
                self.set_quiver(Some(item));
            }
            item
        };
        item = added;
        self.objects.get_mut(item).previously_picked_up = true;
        self.add_to_inventory_core2(item);
        self.carry_object_effects(item);
        item
    }

    /// Clears the no-charge marks of what container `object` holds.
    /// C: shk.c:picked_container()
    pub(crate) fn picked_container(&mut self, item: ObjectId) {
        let mut object = self.objects.get(item).contents;
        while let Some(o) = object {
            if self.objects.get(o).class != COIN_CLASS {
                self.objects.get_mut(o).no_charge = false;
                if self.objects.get(o).contents.is_some() {
                    self.picked_container(o);
                }
            }
            object = self.objects.get(o).next;
        }
    }

    /// The side effects of carrying `object`: special items and achievements.
    /// C: invent.c:addinv_core1()
    pub(crate) fn add_to_inventory_core1(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        if o.class == COIN_CLASS {
            self.display_state.update_status = true;
        }
        const ACH_BELL: i8 = 1;
        const ACH_CNDL: i8 = 3;
        const ACH_BOOK: i8 = 4;
        const ACH_AMUL: i8 = 6;
        const ACH_MINE_PRIZE: i8 = 10;
        const ACH_SOKO_PRIZE: i8 = 11;
        let (id, is_artifact) = (o.id, o.artifact != 0);
        let held = &mut self.hero.special_items;
        match o.kind {
            AMULET_OF_YENDOR => {
                held.amulet = true;
                self.record_achievement(ACH_AMUL);
            }
            CANDELABRUM_OF_INVOCATION => {
                held.menorah = true;
                self.record_achievement(ACH_CNDL);
            }
            BELL_OF_OPENING => {
                held.bell = true;
                self.record_achievement(ACH_BELL);
            }
            SPE_BOOK_OF_THE_DEAD => {
                held.book = true;
                self.record_achievement(ACH_BOOK);
            }
            _ if is_artifact => {
                if self.is_quest_artifact(object) {
                    self.hero.special_items.quest_artifact = true;
                    self.quest_artifact_is_touched(object);
                }
                self.set_artifact_powers(object, true, W_ART);
            }
            _ => {}
        }
        // "Special achievements".
        let prizes = &mut self.action_context.achievements;
        let achievement = if id == prizes.mines_prize_id {
            prizes.mines_prize_id = 0;
            Some(ACH_MINE_PRIZE)
        } else if id == prizes.sokoban_prize_id {
            prizes.sokoban_prize_id = 0;
            Some(ACH_SOKO_PRIZE)
        } else {
            None
        };
        if let Some(achievement) = achievement {
            self.record_achievement(achievement);
            self.objects.get_mut(object).no_merge = false;
        }
    }

    /// The side effects of carrying `object` once it is in the inventory.
    /// C: invent.c:addinv_core2()
    pub(crate) fn add_to_inventory_core2(&mut self, object: ObjectId) {
        if self.confers_luck(object) {
            self.set_luck_bonus();
        }
        let o = self.objects.get(object);
        let object_type = o.kind;
        if self.role_if(PM_ARCHEOLOGIST)
            && o.class == SCROLL_CLASS
            && object_type != SCR_BLANK_PAPER
            && !self.blind()
            && !self.object_types.types[object_type as usize].name_known
        {
            // Archeologists can read a scroll's label.
            self.observe_object(object);
            let name = self.your_object_name(object);
            self.print_message(&format!("You decipher the label on {name}."));
            self.make_known(object_type);
            self.becomes_literate("deciphering a scroll label");
        }
    }

    /// Works out the hero's luck bonus from what they carry.
    /// C: attrib.c:set_moreluck()
    pub(crate) fn set_luck_bonus(&mut self) {
        const LUCKADD: i8 = 3;
        let luck_bonus = self.stone_luck(true);
        self.hero.luck_bonus = if luck_bonus == 0 && self.carrying(LUCKSTONE).is_none() {
            0
        } else if luck_bonus >= 0 {
            LUCKADD
        } else {
            -LUCKADD
        };
    }

    /// Which way the hero's luck stones go: -1, 0 or 1.
    /// C: attrib.c:stone_luck()
    pub(crate) fn stone_luck(&self, include_uncursed: bool) -> i64 {
        let mut bonus_chance = 0;
        for object in self.objects.object_chain(self.inventory) {
            if self.confers_luck(object) {
                let o = self.objects.get(object);
                if o.cursed {
                    bonus_chance -= o.quantity;
                } else if o.blessed || include_uncursed {
                    bonus_chance += o.quantity;
                }
            }
        }
        bonus_chance.signum()
    }

    /// C: invent.c:carry_obj_effects()
    pub(crate) fn carry_object_effects(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        if o.kind == FIGURINE
            && o.cursed
            && o.corpse_species != i32::from(NON_PM)
            && !self.dead_species(o.corpse_species, true)
        {
            self.attach_figurine_transform_timeout(object);
        }
    }

    /// Gives `otmp` an inventory letter, keeping its own if that is free.
    /// C: invent.c:assigninvlet()
    pub(crate) fn assign_inventory_letter(&mut self, object: ObjectId) {
        if self.objects.get(object).class == COIN_CLASS {
            self.objects.get_mut(object).inventory_letter = GOLD_SYM;
            return;
        }
        let mut in_use = [false; INVLET_BASIC as usize];
        let mut item = self.inventory;
        while let Some(o) = item {
            if o != object {
                let i = i32::from(self.objects.get(o).inventory_letter);
                if (i32::from(b'a')..=i32::from(b'z')).contains(&i) {
                    in_use[(i - i32::from(b'a')) as usize] = true;
                } else if (i32::from(b'A')..=i32::from(b'Z')).contains(&i) {
                    in_use[(i - i32::from(b'A') + 26) as usize] = true;
                }
                if i == i32::from(self.objects.get(object).inventory_letter) {
                    self.objects.get_mut(object).inventory_letter = 0;
                }
            }
            item = self.objects.get(o).next;
        }
        let i = self.objects.get(object).inventory_letter as u8;
        if i != 0 && i.is_ascii_alphabetic() {
            return;
        }
        let mut i = self.last_inventory_letter + 1;
        while i != self.last_inventory_letter {
            if i == INVLET_BASIC {
                i = -1;
                i += 1;
                continue;
            }
            if !in_use[i as usize] {
                break;
            }
            i += 1;
        }
        self.objects.get_mut(object).inventory_letter = if in_use[i as usize] {
            NOINVSYM as i8
        } else if i < 26 {
            (b'a' + i as u8) as i8
        } else {
            (b'A' + (i - 26) as u8) as i8
        };
        self.last_inventory_letter = i;
    }

    /// Sorts the inventory by letter (C `inv_rank()`: the letter with
    /// case swapped).
    /// C: invent.c:reorder_invent()
    pub(crate) fn reorder_inventory(&mut self) {
        let rank = |g: &Game, o: ObjectId| g.objects.get(o).inventory_letter ^ 0o40;
        loop {
            let mut need_more_sorting = false;
            let mut previous: Option<ObjectId> = None;
            let mut object = self.inventory;
            while let Some(o) = object {
                let next = self.objects.get(o).next;
                if let Some(n) = next
                    && rank(self, n) < rank(self, o)
                {
                    need_more_sorting = true;
                    match previous {
                        Some(p) => self.objects.get_mut(p).next = Some(n),
                        None => self.inventory = Some(n),
                    }
                    self.objects.get_mut(o).next = self.objects.get(n).next;
                    self.objects.get_mut(n).next = Some(o);
                    previous = Some(n);
                } else {
                    previous = Some(o);
                    object = next;
                }
            }
            if !need_more_sorting {
                break;
            }
        }
    }

    /// The gold inside the containers the hero carries.
    /// C: vault.c:hidden_gold()
    pub(crate) fn hidden_gold(&self, even_if_unknown: bool) -> i64 {
        let mut value = 0;
        let mut object = self.inventory;
        while let Some(o) = object {
            let item = self.objects.get(o);
            if item.contents.is_some() && (item.contents_known || even_if_unknown) {
                value += self.contained_gold(o, even_if_unknown);
            }
            object = item.next;
        }
        value
    }

    /// The gold in container `object` and the containers inside it.
    /// C: shk.c:contained_gold()
    pub(crate) fn contained_gold(&self, item: ObjectId, even_if_unknown: bool) -> i64 {
        let mut value = 0;
        let mut object = self.objects.get(item).contents;
        while let Some(o) = object {
            let object_info = self.objects.get(o);
            if object_info.class == COIN_CLASS {
                value += object_info.quantity;
            } else if object_info.contents.is_some()
                && (object_info.contents_known || even_if_unknown)
            {
                value += self.contained_gold(o, even_if_unknown);
            }
            object = object_info.next;
        }
        value
    }

    // hack.c

    /// How much more the hero carries than they can.
    /// C: hack.c:inv_weight()
    pub(crate) fn inventory_weight(&mut self) -> i32 {
        let mut weight = 0;
        let mut object = self.inventory;
        let throws_rocks = self.monster_types[self.hero.current_species as usize].throws_rocks();
        while let Some(o) = object {
            let item = self.objects.get(o);
            if item.class == COIN_CLASS {
                weight += ((item.quantity + 50) / 100) as i32;
            } else if item.kind != BOULDER || !throws_rocks {
                weight += item.weight as i32;
            }
            object = item.next;
        }
        self.weight_capacity = self.weight_cap();
        weight - self.weight_capacity
    }

    /// How much the hero can carry.
    /// C: hack.c:weight_cap()
    pub(crate) fn weight_cap(&mut self) -> i32 {
        const WT_WEIGHTCAP_STRCON: i64 = 25;
        const WT_WEIGHTCAP_SPARE: i64 = 50;
        const MAX_CARR_CAP: i64 = 1000;
        const WT_HUMAN: i64 = 1450;
        const WT_WOUNDEDLEG_REDUCT: i64 = 100;
        // Boots of levitation do not help until they are fully on.
        let saved_extrinsic = self.hero.properties[LEVITATION].extrinsic;
        let boots_on = AfterMove::ArmorOn(crate::action::wear::ArmorSlot::Boots);
        if self.loop_state.after_move == Some(boots_on) && saved_extrinsic & W_ARMF != 0 {
            self.hero.properties[LEVITATION].extrinsic &= !W_ARMF;
            self.float_vs_flight();
        }
        let saved_blocked = self.hero.properties[LEVITATION].blocked;
        self.hero.properties[LEVITATION].blocked &= !I_SPECIAL;
        let mut carrying_capacity = WT_WEIGHTCAP_STRCON
            * (i64::from(self.condensed_strength()) + i64::from(self.current_attribute(A_CON)))
            + WT_WEIGHTCAP_SPARE;
        if self.hero_polymorphed() {
            // Consistent with what monsters can carry.
            let t = &self.monster_types[self.hero.current_species as usize];
            let weight = i64::from(t.corpse_weight);
            if t.symbol == S_NYMPH {
                carrying_capacity = MAX_CARR_CAP;
            } else if weight == 0 {
                carrying_capacity = carrying_capacity * i64::from(t.size) / i64::from(MZ_HUMAN);
            } else if !t.is_strong() || weight > WT_HUMAN {
                carrying_capacity = carrying_capacity * weight / WT_HUMAN;
            }
        }
        let level = self.hero.properties[LEVITATION];
        let levitation = (level.intrinsic != 0 || level.extrinsic != 0) && level.blocked == 0;
        let on_air = self
            .topology
            .is_special(self.hero.level)
            .is_some_and(|l| l.definition.name == "air");
        let steed_carries = self
            .hero
            .steed
            .is_some_and(|steed| self.monster_type_of(steed).is_strong());
        if levitation || on_air || steed_carries {
            carrying_capacity = MAX_CARR_CAP;
        } else {
            carrying_capacity = carrying_capacity.min(MAX_CARR_CAP);
            let flying_property = self.hero.properties[FLYING];
            let flying = (flying_property.intrinsic != 0 || flying_property.extrinsic != 0)
                && flying_property.blocked == 0;
            if !flying {
                let legs = self.hero.properties[WOUNDED_LEGS].extrinsic;
                if legs & W_RINGL != 0 {
                    carrying_capacity -= WT_WOUNDEDLEG_REDUCT;
                }
                if legs & W_RINGR != 0 {
                    carrying_capacity -= WT_WOUNDEDLEG_REDUCT;
                }
            }
        }
        let now = self.hero.properties[LEVITATION];
        if now.extrinsic != saved_extrinsic || now.blocked != saved_blocked {
            self.hero.properties[LEVITATION].extrinsic = saved_extrinsic;
            self.hero.properties[LEVITATION].blocked = saved_blocked;
            self.float_vs_flight();
        }
        carrying_capacity.max(1) as i32
    }

    // worn.c and wield.c

    /// Puts `object` (or nothing) in the hero's equipment slots `mask`.
    /// C: worn.c:setworn()
    pub(crate) fn set_worn(&mut self, object: Option<ObjectId>, mask: i64) {
        if mask & (W_ARM | I_SPECIAL) == (W_ARM | I_SPECIAL) {
            // Restoring saved game; no properties are conferred via skin.
            self.worn.skin = object;
            return;
        }
        for slot_mask in WORN_MASKS {
            if slot_mask & mask == 0 {
                continue;
            }
            if let Some(old_object) = *self.worn_slot(slot_mask) {
                let o = self.objects.get(old_object);
                let (worn_mask, artifact, object_type) = (o.worn_mask, o.artifact, o.kind);
                assert!(
                    worn_mask & slot_mask != 0,
                    "Setworn: mask={slot_mask:#010x}."
                );
                if self.hero.two_weapon && worn_mask & (W_WEP | W_SWAPWEP) != 0 {
                    self.set_two_weapon(false);
                }
                self.objects.get_mut(old_object).worn_mask &= !slot_mask;
                if slot_mask & !(W_SWAPWEP | W_QUIVER) != 0 {
                    let p = self.object_types.types[object_type as usize].property;
                    self.hero.properties[p].extrinsic &= !slot_mask;
                    // If the hero removed an extrinsic-granting item, nearby
                    // monsters will notice and attempt attacks of that type
                    // again.
                    self.monsters_forget_resistance(
                        crate::monster::monster_type::property_seen_resistance(p),
                    );
                    let p = self.worn_blocks(old_object, mask);
                    if p != 0 {
                        self.hero.properties[p].blocked &= !slot_mask;
                    }
                    if artifact != 0 {
                        self.set_artifact_powers(old_object, false, mask);
                    }
                }
                self.cancel_doff(old_object, slot_mask);
            }
            *self.worn_slot(slot_mask) = object;
            if let Some(o) = object {
                self.objects.get_mut(o).worn_mask |= slot_mask;
                if slot_mask & !(W_SWAPWEP | W_QUIVER) != 0 {
                    let item = self.objects.get(o);
                    if item.class == WEAPON_CLASS || self.is_weapon_tool(o) || mask != W_WEP {
                        let p = self.object_types.types[item.kind as usize].property;
                        self.hero.properties[p].extrinsic |= slot_mask;
                        let p = self.worn_blocks(o, mask);
                        if p != 0 {
                            self.hero.properties[p].blocked |= slot_mask;
                        }
                    }
                    if self.objects.get(o).artifact != 0 {
                        self.set_artifact_powers(o, true, mask);
                    }
                }
            }
        }
        if let Some(o) = object
            && self.objects.get(o).worn_mask & W_ARMOR != 0
        {
            self.hero.roleplay.nudist = false;
        }
        self.instance_flags.tux_penalty =
            self.worn.body_armor.is_some() && self.role_if(PM_MONK) && self.role.spell_armor != 0;
        if (self.flags.weaponstatus && mask & W_WEP != 0)
            || (self.flags.armorstatus && mask & W_ARMOR != 0)
        {
            self.display_state.update_status = true;
        }
        self.update_inventory();
        self.recalculate_telepathy_range();
    }

    /// Takes `object` out of whatever equipment slots it is in.
    /// C: worn.c:setnotworn()
    pub(crate) fn set_not_worn(&mut self, object: Option<ObjectId>) {
        let Some(o) = object else { return };
        if self.hero.two_weapon && (object == self.worn.weapon || object == self.worn.swap_weapon) {
            self.set_two_weapon(false);
        }
        let mut unworn = 0;
        for worn_mask in WORN_MASKS {
            if *self.worn_slot(worn_mask) != object {
                continue;
            }
            self.cancel_doff(o, worn_mask);
            *self.worn_slot(worn_mask) = None;
            unworn |= worn_mask;
            let item = self.objects.get_mut(o);
            item.worn_mask &= !worn_mask;
            let (object_type, artifact) = (item.kind, item.artifact);
            let p = self.object_types.types[object_type as usize].property;
            self.hero.properties[p].extrinsic &= !worn_mask;
            // Remove this extrinsic from what monsters have seen.
            self.monsters_forget_resistance(
                crate::monster::monster_type::property_seen_resistance(p),
            );
            if artifact != 0 {
                self.set_artifact_powers(o, false, worn_mask);
            }
            let p = self.worn_blocks(o, worn_mask);
            if p != 0 {
                self.hero.properties[p].blocked &= !worn_mask;
            }
        }
        if self.worn.body_armor.is_none() {
            self.instance_flags.tux_penalty = false;
        }
        if (self.flags.weaponstatus && unworn & W_WEP != 0)
            || (self.flags.armorstatus && unworn & W_ARMOR != 0)
        {
            self.display_state.update_status = true;
        }
        self.update_inventory();
        self.recalculate_telepathy_range();
    }

    /// Whether `object` is welded to the hero's hand, which the hero learns
    /// is a curse.
    /// C: wield.c:welded()
    pub(crate) fn welded(&mut self, object: ObjectId) -> bool {
        if Some(object) != self.worn.weapon {
            return false;
        }
        let welded = self.will_weld(object);
        if welded {
            self.set_buc_known(object, true);
        }
        welded
    }

    /// Whether `object` welds itself to a hand that wields it.
    /// C macro: wield.c:will_weld()
    pub(crate) fn will_weld(&self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        o.cursed
            && (o.class == WEAPON_CLASS
                || self.is_weapon_tool(object)
                || matches!(o.kind, HEAVY_IRON_BALL | IRON_CHAIN | TIN_OPENER))
    }

    /// Says that welded `object` cannot be let go.
    /// What the hero's hand is called in their present form, or `both`.
    pub(crate) fn hands(&mut self, both: bool) -> String {
        let hand = self.body_part(crate::object::names::body_parts::HAND);
        if both {
            crate::command::item_actions::plural(hand)
        } else {
            hand.to_owned()
        }
    }

    /// C: wield.c:weldmsg()
    pub(crate) fn weld_message(&mut self, object: ObjectId) {
        let hand = self.hands(self.bimanual(object));
        let saved_worn_mask = std::mem::take(&mut self.objects.get_mut(object).worn_mask);
        let name = self.your_object_with_verb_capitalized(object, Some("are"));
        self.print_message(&format!("{name} welded to your {hand}!"));
        self.objects.get_mut(object).worn_mask = saved_worn_mask;
    }

    /// C: worn.c:recalc_telepat_range()
    pub(crate) fn recalculate_telepathy_range(&mut self) {
        let mut object_count = 0;
        for worn_mask in WORN_MASKS {
            if let Some(o) = *self.worn_slot(worn_mask)
                && self.object_types.types[self.objects.get(o).kind as usize].property == TELEPAT
            {
                object_count += 1;
            }
        }
        if self.hero.properties[TELEPAT].extrinsic & W_ART != 0 {
            object_count += 1;
        }
        self.hero.unblind_telepathy_range = if object_count != 0 {
            BOLT_LIM * BOLT_LIM * object_count
        } else {
            -1
        };
    }

    /// C: wield.c:setuwep()
    pub(crate) fn set_weapon(&mut self, object: Option<ObjectId>) {
        if object == self.worn.weapon {
            return;
        }
        let old_weapon = self.worn.weapon;
        self.set_worn(object, W_WEP);
        let is_ogre = |g: &Game, o: Option<ObjectId>| {
            o.is_some_and(|o| i16::from(g.objects.get(o).artifact) == ART_OGRESMASHER)
        };
        if self.worn.weapon == object
            && (is_ogre(self, self.worn.weapon) || is_ogre(self, old_weapon))
        {
            self.display_state.update_status = true;
        }
        // Not said by the caller because it happens whenever Sunsword is
        // unwielded, from whatever cause.
        if self.worn.weapon == object
            && let Some(old) = old_weapon
        {
            self.artifact_stops_shining(old);
        }
        self.wielding_non_weapon = match object {
            Some(o) => {
                let item = self.objects.get(o);
                if item.class == WEAPON_CLASS {
                    let skill = self.object_types.types[item.kind as usize].subtype;
                    self.is_launcher(o)
                        || self.is_ammo(o)
                        || self.is_missile(o)
                        || ((skill == P_POLEARMS || skill == P_LANCE)
                            && self.hero.steed.is_none()
                            && self.hero.saved_steed.is_none()
                            && i16::from(item.artifact) != ART_SNICKERSNEE)
                } else {
                    !self.is_weapon_tool(o) && !(item.kind == TOWEL && item.special > 0)
                }
            }
            None => true,
        };
    }

    /// C: wield.c:setuqwep()
    pub(crate) fn set_quiver(&mut self, object: Option<ObjectId>) {
        self.set_worn(object, W_QUIVER);
    }

    /// C: wield.c:setuswapwep()
    pub(crate) fn set_swap_weapon(&mut self, object: Option<ObjectId>) {
        self.set_worn(object, W_SWAPWEP);
    }

    /// C: wield.c:set_twoweap()
    pub(crate) fn set_two_weapon(&mut self, on_off: bool) {
        if on_off != self.hero.two_weapon {
            self.hero.two_weapon = on_off;
            if self.flags.weaponstatus {
                self.display_state.update_status = true;
            }
        }
    }

    // obj.h predicates

    pub(crate) fn object_skill(&self, object: ObjectId) -> i8 {
        self.object_types.types[self.objects.get(object).kind as usize].subtype
    }

    /// C macro: obj.h:is_weptool()
    pub(crate) fn is_weapon_tool(&self, object: ObjectId) -> bool {
        self.objects.get(object).class == TOOL_CLASS && self.object_skill(object) != P_NONE
    }

    /// C macro: obj.h:is_ammo()
    pub(crate) fn is_ammo(&self, object: ObjectId) -> bool {
        let c = self.objects.get(object).class;
        (c == WEAPON_CLASS || c == GEM_CLASS)
            && (-P_CROSSBOW..=-P_BOW).contains(&self.object_skill(object))
    }

    /// C macro: obj.h:is_missile()
    pub(crate) fn is_missile(&self, object: ObjectId) -> bool {
        let c = self.objects.get(object).class;
        (c == WEAPON_CLASS || c == TOOL_CLASS)
            && (-P_BOOMERANG..=-P_DART).contains(&self.object_skill(object))
    }

    /// C macro: obj.h:is_launcher()
    pub(crate) fn is_launcher(&self, object: ObjectId) -> bool {
        self.objects.get(object).class == WEAPON_CLASS
            && (P_BOW..=P_CROSSBOW).contains(&self.object_skill(object))
    }

    /// C macro: obj.h:bimanual()
    pub(crate) fn bimanual(&self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        (o.class == WEAPON_CLASS || o.class == TOOL_CLASS)
            && self.object_types.types[o.kind as usize].big
    }

    // weapon.c

    /// The skill object `object` is used with.
    /// C: weapon.c:weapon_type()
    pub(crate) fn weapon_type(&self, object: Option<ObjectId>) -> i8 {
        let Some(object) = object else {
            return P_BARE_HANDED_COMBAT;
        };
        let c = self.objects.get(object).class;
        if c != WEAPON_CLASS && c != TOOL_CLASS && c != GEM_CLASS {
            return P_NONE;
        }
        self.object_skill(object).abs()
    }

    /// Sets the hero's skills from the role's table and the starting
    /// inventory.
    /// C: weapon.c:skill_init()
    fn skill_init(&mut self, class_skill: &[(i8, i8)]) {
        for s in self.hero.weapon_skills.iter_mut() {
            s.skill = P_ISRESTRICTED.into();
            s.max_skill = P_ISRESTRICTED.into();
            s.advance = 0;
        }
        let mut object = self.inventory;
        while let Some(o) = object {
            if !self.is_ammo(o) {
                let skill = self.weapon_type(Some(o));
                if skill != P_NONE {
                    self.hero.weapon_skills[skill as usize].skill = P_BASIC.into();
                }
            }
            object = self.objects.get(o).next;
        }
        let skills = &mut self.hero.weapon_skills;
        if self.role.species == PM_HEALER || self.role.species == PM_MONK {
            skills[P_HEALING_SPELL as usize].skill = P_BASIC.into();
        } else if self.role.species == PM_CLERIC {
            skills[P_CLERIC_SPELL as usize].skill = P_BASIC.into();
        } else if self.role.species == PM_WIZARD {
            skills[P_ATTACK_SPELL as usize].skill = P_BASIC.into();
            skills[P_ENCHANTMENT_SPELL as usize].skill = P_BASIC.into();
        }
        for &(skill, max_skill) in class_skill {
            let s = &mut skills[skill as usize];
            s.max_skill = max_skill.into();
            if s.skill == i16::from(P_ISRESTRICTED) {
                s.skill = P_UNSKILLED.into();
            }
        }
        let bare = &mut skills[P_BARE_HANDED_COMBAT as usize];
        if bare.max_skill > i16::from(P_EXPERT) {
            bare.skill = P_BASIC.into();
        }
        if self.role.pet_species == PM_PONY {
            skills[P_RIDING as usize].skill = P_BASIC.into();
        }
        for s in skills.iter_mut() {
            if s.skill != i16::from(P_ISRESTRICTED) {
                assert!(s.max_skill >= s.skill, "skill_init: curr > max");
                // C practice_needed_to_advance(skill - 1)
                let level = i32::from(s.skill) - 1;
                s.advance = (level * level * 20) as u16;
            }
        }
        let special = self.spell_skill_type(self.role.special_spell as i16);
        self.unrestrict_weapon_skill(special);
        if !self.hero.roleplay.pauper {
            self.skill_based_spellbook_id();
        }
    }

    /// C: weapon.c:unrestrict_weapon_skill()
    pub(super) fn unrestrict_weapon_skill(&mut self, skill: i8) {
        if skill < P_NUM_SKILLS {
            let s = &mut self.hero.weapon_skills[skill as usize];
            if s.skill == i16::from(P_ISRESTRICTED) {
                s.skill = P_UNSKILLED.into();
                s.max_skill = P_BASIC.into();
                s.advance = 0;
            }
        }
    }

    // spell.c

    /// A Wizard knows the spellbooks of the levels their skills reach.
    /// C: spell.c:skill_based_spellbook_id()
    pub(crate) fn skill_based_spellbook_id(&mut self) {
        if !self.role_if(PM_WIZARD) {
            return;
        }
        let first = self.object_types.bases[SPBOOK_CLASS as usize];
        let last = self.object_types.bases[SPBOOK_CLASS as usize + 1];
        for book_type in first..last {
            let book_type = book_type as i16;
            let skill = self.spell_skill_type(book_type);
            if skill == P_NONE {
                continue;
            }
            let known_up_to_level = match self.hero.weapon_skills[skill as usize].skill as i8 {
                P_BASIC => 3,
                P_SKILLED => 5,
                P_EXPERT | P_MASTER | P_GRAND_MASTER => 7,
                _ => {
                    if self.hero.roleplay.pauper {
                        0
                    } else {
                        1
                    }
                }
            };
            if self.object_types.types[book_type as usize].spell_level() <= known_up_to_level {
                self.discover_object(book_type, true, false, false);
            }
        }
    }

    /// Learns the spell of a starting spellbook.
    /// C: spell.c:initialspell()
    fn initial_spell(&mut self, object: ObjectId) {
        let object_type = self.objects.get(object).kind;
        let i = (0..MAXSPELL)
            .find(|&i| self.spellbook[i].id == NO_SPELL || self.spellbook[i].id == object_type);
        match i {
            None => panic!("Too many spells memorized!"),
            Some(i) if self.spellbook[i].id != NO_SPELL => {
                panic!("Spell {object_type} already known.")
            }
            Some(i) => {
                self.spellbook[i] = Spell {
                    id: object_type,
                    level: self.object_types.types[object_type as usize]
                        .spell_level()
                        .into(),
                    retention: KEEN,
                };
            }
        }
    }

    /// How many spells the hero knows.
    /// C: spell.c:num_spells()
    pub(crate) fn spell_count(&self) -> usize {
        (0..MAXSPELL)
            .find(|&i| self.spellbook[i].id == NO_SPELL)
            .unwrap_or(MAXSPELL)
    }

    // do_wear.c

    /// Recomputes the hero's armor class.
    /// C: do_wear.c:find_ac()
    pub(crate) fn find_armor_class(&mut self) {
        let mut armor_class =
            i32::from(self.monster_types[self.hero.current_species as usize].armor_class);
        let w = self.worn;
        for o in [
            w.body_armor,
            w.cloak,
            w.helmet,
            w.boots,
            w.shield,
            w.gloves,
            w.shirt,
        ]
        .into_iter()
        .flatten()
        {
            armor_class -= self.arm_bonus_of(o);
        }
        for ring in [w.left_ring, w.right_ring].into_iter().flatten() {
            let r = self.objects.get(ring);
            if r.kind == RIN_PROTECTION {
                armor_class -= i32::from(r.special);
            }
        }
        if w.amulet
            .is_some_and(|a| self.objects.get(a).kind == AMULET_OF_GUARDING)
        {
            armor_class -= 2;
        }
        if self.hero.properties[PROTECTION].intrinsic & INTRINSIC != 0 {
            armor_class -= self.hero.divine_protection;
        }
        armor_class -= i32::from(self.hero.spell_protection);
        if armor_class.abs() > AC_MAX {
            armor_class = armor_class.signum() * AC_MAX;
        }
        if armor_class != i32::from(self.hero.armor_class) {
            self.hero.armor_class = armor_class as i8;
            self.display_state.update_status = true;
        }
    }
}

//! A new hero (`u_init.c`): the hero's starting state, inventory, skills,
//! spells and the object types the role and race know, with the parts of
//! `invent.c`, `worn.c`, `wield.c`, `weapon.c`, `spell.c`, `do_wear.c` and
//! `polyself.c` that starting a game reaches.
//!
//! Options that change the start (`pauper`, `nudist`, `blind`, `reroll`
//! and explore mode) are read in Phase 11; until then they are always off,
//! as they are in the oracle, and the paths that only they reach panic.
//!
//! C: u_init.c

use crate::game::{Game, ObjectId};
use crate::game_loop::AfterMove;
use crate::object::{OBJ_FREE, OBJ_INVENT};
use crate::tables::ids::*;

/// One kind of starting object; the original C type is `struct trobj`.
#[derive(Clone, Copy, Debug)]
struct StartingItem {
    trotyp: i16,
    trspe: i8,
    trclass: i8,
    trquan_min: i8,
    trquan_max: i8,
    trbless: i8,
}

const fn trobj(
    trotyp: i16,
    trspe: i8,
    trclass: i8,
    trquan_min: i8,
    trquan_max: i8,
    trbless: i8,
) -> StartingItem {
    StartingItem {
        trotyp,
        trspe,
        trclass,
        trquan_min,
        trquan_max,
        trbless,
    }
}

/// C `UNDEF_TYP`, `UNDEF_SPE`, `UNDEF_BLESS`: a random type, the type's own
/// enchantment, the object's own blessing.
const UNDEF_TYP: i16 = 0;
const UNDEF_SPE: i8 = 0o177;
const UNDEF_BLESS: i8 = 2;

/// C `RIGHT_HANDED`, `LEFT_HANDED`.
pub const RIGHT_HANDED: u8 = 0;
pub const LEFT_HANDED: u8 = 1;

/// C `A_CHAOTIC`.
const A_CHAOTIC: i8 = -1;

/// C `TT_PIT` (`you.h`): the hero is in a pit.
const TT_PIT: u32 = 2;

/// C `GOLD_SYM`: the inventory letter of gold.
const GOLD_SYM: i8 = b'$' as i8;

/// C `invlet_basic`: the letters a-z and A-Z.
const INVLET_BASIC: i32 = 52;

/// C `NO_SPELL`.
pub const NO_SPELL: i16 = 0;
/// C `MAXSPELL`: the number of spells a hero can know.
pub const MAXSPELL: usize = (LAST_SPELL - FIRST_SPELL + 1) as usize;
/// C `KEEN` (`spell.c`): how long a freshly learned spell is remembered.
pub const KEEN: i32 = 20000;

/// One remembered spell; the original C type is `struct spell`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Spell {
    pub sp_id: i16,
    pub sp_lev: i16,
    pub sp_know: i32,
}

/// The hero's level in one skill; the original C type is `struct skills`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Skill {
    /// C `xint16`, holding a `P_*` skill level.
    pub skill: i16,
    pub max_skill: i16,
    pub advance: u16,
}

/// C `u.weapon_skills[]`, by `P_*` skill.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Skills(pub [Skill; P_NUM_SKILLS as usize]);

impl Default for Skills {
    fn default() -> Self {
        Self([Skill::default(); P_NUM_SKILLS as usize])
    }
}

/// C `u.skill_record[]`: the skills advanced, in order.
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

/// The options that change how a game starts; the original C type is
/// `struct u_roleplay`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RoleplayOptions {
    pub blind: bool,
    pub nudist: bool,
    pub deaf: bool,
    pub pauper: bool,
    pub reroll: bool,
    pub numbones: i64,
    pub numrerolls: i64,
}

/// C `Archeologist[]`.
static INI_ARCHEOLOGIST: [StartingItem; 8] = [
    trobj(BULLWHIP, 2, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    trobj(LEATHER_JACKET, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    trobj(FEDORA, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    trobj(FOOD_RATION, 0, FOOD_CLASS, 3, 3, 0),
    trobj(PICK_AXE, UNDEF_SPE, TOOL_CLASS, 1, 1, UNDEF_BLESS),
    trobj(TINNING_KIT, UNDEF_SPE, TOOL_CLASS, 1, 1, UNDEF_BLESS),
    trobj(TOUCHSTONE, 0, GEM_CLASS, 1, 1, 0),
    trobj(SACK, 0, TOOL_CLASS, 1, 1, 0),
];

/// C `Barbarian_0[]`.
static INI_BARBARIAN_0: [StartingItem; 4] = [
    trobj(TWO_HANDED_SWORD, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    trobj(AXE, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    trobj(RING_MAIL, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    trobj(FOOD_RATION, 0, FOOD_CLASS, 1, 1, 0),
];

/// C `Barbarian_1[]`.
static INI_BARBARIAN_1: [StartingItem; 4] = [
    trobj(BATTLE_AXE, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    trobj(SHORT_SWORD, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    trobj(RING_MAIL, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    trobj(FOOD_RATION, 0, FOOD_CLASS, 1, 1, 0),
];

/// C `Cave_man[]`.
static INI_CAVE_MAN: [StartingItem; 5] = [
    trobj(CLUB, 1, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    trobj(SLING, 2, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    trobj(FLINT, 0, GEM_CLASS, 10, 20, UNDEF_BLESS),
    trobj(ROCK, 0, GEM_CLASS, 3, 3, 0),
    trobj(LEATHER_ARMOR, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
];

/// C `Healer[]`.
static INI_HEALER: [StartingItem; 10] = [
    trobj(SCALPEL, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    trobj(LEATHER_GLOVES, 1, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    trobj(STETHOSCOPE, 0, TOOL_CLASS, 1, 1, 0),
    trobj(POT_HEALING, 0, POTION_CLASS, 4, 4, UNDEF_BLESS),
    trobj(POT_EXTRA_HEALING, 0, POTION_CLASS, 4, 4, UNDEF_BLESS),
    trobj(WAN_SLEEP, UNDEF_SPE, WAND_CLASS, 1, 1, UNDEF_BLESS),
    trobj(SPE_HEALING, 0, SPBOOK_CLASS, 1, 1, 1),
    trobj(SPE_EXTRA_HEALING, 0, SPBOOK_CLASS, 1, 1, 1),
    trobj(SPE_STONE_TO_FLESH, 0, SPBOOK_CLASS, 1, 1, 1),
    trobj(APPLE, 0, FOOD_CLASS, 5, 5, 0),
];

/// C `Knight[]`.
static INI_KNIGHT: [StartingItem; 8] = [
    trobj(LONG_SWORD, 1, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    trobj(LANCE, 1, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    trobj(RING_MAIL, 1, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    trobj(HELMET, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    trobj(SMALL_SHIELD, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    trobj(LEATHER_GLOVES, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    trobj(APPLE, 0, FOOD_CLASS, 10, 10, 0),
    trobj(CARROT, 0, FOOD_CLASS, 10, 10, 0),
];

/// C `Monk[]`.
static INI_MONK: [StartingItem; 8] = [
    trobj(LEATHER_GLOVES, 2, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    trobj(ROBE, 1, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    trobj(UNDEF_TYP, UNDEF_SPE, SCROLL_CLASS, 1, 1, UNDEF_BLESS),
    trobj(POT_HEALING, 0, POTION_CLASS, 3, 3, UNDEF_BLESS),
    trobj(FOOD_RATION, 0, FOOD_CLASS, 3, 3, 0),
    trobj(APPLE, 0, FOOD_CLASS, 5, 5, UNDEF_BLESS),
    trobj(ORANGE, 0, FOOD_CLASS, 5, 5, UNDEF_BLESS),
    trobj(FORTUNE_COOKIE, 0, FOOD_CLASS, 3, 3, UNDEF_BLESS),
];

/// C `Priest[]`.
static INI_PRIEST: [StartingItem; 7] = [
    trobj(MACE, 1, WEAPON_CLASS, 1, 1, 1),
    trobj(ROBE, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    trobj(SMALL_SHIELD, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    trobj(POT_WATER, 0, POTION_CLASS, 4, 4, 1),
    trobj(CLOVE_OF_GARLIC, 0, FOOD_CLASS, 1, 1, 0),
    trobj(SPRIG_OF_WOLFSBANE, 0, FOOD_CLASS, 1, 1, 0),
    trobj(UNDEF_TYP, UNDEF_SPE, SPBOOK_CLASS, 2, 2, UNDEF_BLESS),
];

/// C `Ranger[]`.
static INI_RANGER: [StartingItem; 6] = [
    trobj(DAGGER, 1, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    trobj(BOW, 1, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    trobj(ARROW, 2, WEAPON_CLASS, 50, 59, UNDEF_BLESS),
    trobj(ARROW, 0, WEAPON_CLASS, 30, 39, UNDEF_BLESS),
    trobj(CLOAK_OF_DISPLACEMENT, 2, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    trobj(CRAM_RATION, 0, FOOD_CLASS, 4, 4, 0),
];

/// C `Rogue[]`.
static INI_ROGUE: [StartingItem; 6] = [
    trobj(SHORT_SWORD, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    trobj(DAGGER, 0, WEAPON_CLASS, 6, 15, 0),
    trobj(LEATHER_ARMOR, 1, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    trobj(POT_SICKNESS, 0, POTION_CLASS, 1, 1, 0),
    trobj(LOCK_PICK, 0, TOOL_CLASS, 1, 1, 0),
    trobj(SACK, 0, TOOL_CLASS, 1, 1, 0),
];

/// C `Samurai[]`.
static INI_SAMURAI: [StartingItem; 5] = [
    trobj(KATANA, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    trobj(SHORT_SWORD, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    trobj(YUMI, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    trobj(YA, 0, WEAPON_CLASS, 26, 45, UNDEF_BLESS),
    trobj(SPLINT_MAIL, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
];

/// C `Tourist[]`.
static INI_TOURIST: [StartingItem; 7] = [
    trobj(DART, 2, WEAPON_CLASS, 21, 40, UNDEF_BLESS),
    trobj(UNDEF_TYP, UNDEF_SPE, FOOD_CLASS, 10, 10, 0),
    trobj(POT_EXTRA_HEALING, 0, POTION_CLASS, 2, 2, UNDEF_BLESS),
    trobj(SCR_MAGIC_MAPPING, 0, SCROLL_CLASS, 4, 4, UNDEF_BLESS),
    trobj(HAWAIIAN_SHIRT, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    trobj(EXPENSIVE_CAMERA, UNDEF_SPE, TOOL_CLASS, 1, 1, 0),
    trobj(CREDIT_CARD, 0, TOOL_CLASS, 1, 1, 0),
];

/// C `Valkyrie[]`.
static INI_VALKYRIE: [StartingItem; 4] = [
    trobj(SPEAR, 1, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    trobj(DAGGER, 0, WEAPON_CLASS, 1, 1, UNDEF_BLESS),
    trobj(SMALL_SHIELD, 3, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    trobj(FOOD_RATION, 0, FOOD_CLASS, 1, 1, 0),
];

/// C `Wizard[]`.
static INI_WIZARD: [StartingItem; 9] = [
    trobj(QUARTERSTAFF, 1, WEAPON_CLASS, 1, 1, 1),
    trobj(CLOAK_OF_MAGIC_RESISTANCE, 0, ARMOR_CLASS, 1, 1, UNDEF_BLESS),
    trobj(UNDEF_TYP, UNDEF_SPE, WAND_CLASS, 1, 1, UNDEF_BLESS),
    trobj(UNDEF_TYP, UNDEF_SPE, RING_CLASS, 2, 2, UNDEF_BLESS),
    trobj(UNDEF_TYP, UNDEF_SPE, POTION_CLASS, 3, 3, UNDEF_BLESS),
    trobj(UNDEF_TYP, UNDEF_SPE, SCROLL_CLASS, 3, 3, UNDEF_BLESS),
    trobj(SPE_FORCE_BOLT, 0, SPBOOK_CLASS, 1, 1, 1),
    trobj(UNDEF_TYP, UNDEF_SPE, SPBOOK_CLASS, 1, 1, UNDEF_BLESS),
    trobj(MAGIC_MARKER, 19, TOOL_CLASS, 1, 1, 0),
];

/// C `Healing_book[]`.
static INI_HEALING_BOOK: [StartingItem; 1] = [trobj(SPE_HEALING, UNDEF_SPE, SPBOOK_CLASS, 1, 1, 1)];

/// C `Protection_book[]`.
static INI_PROTECTION_BOOK: [StartingItem; 1] =
    [trobj(SPE_PROTECTION, UNDEF_SPE, SPBOOK_CLASS, 1, 1, 1)];

/// C `Confuse_monster_book[]`.
static INI_CONFUSE_MONSTER_BOOK: [StartingItem; 1] =
    [trobj(SPE_CONFUSE_MONSTER, UNDEF_SPE, SPBOOK_CLASS, 1, 1, 1)];

/// C `Tinopener[]`.
static INI_TINOPENER: [StartingItem; 1] = [trobj(TIN_OPENER, 0, TOOL_CLASS, 1, 1, 0)];

/// C `Magicmarker[]`.
static INI_MAGICMARKER: [StartingItem; 1] = [trobj(MAGIC_MARKER, 19, TOOL_CLASS, 1, 1, 0)];

/// C `Lamp[]`.
static INI_LAMP: [StartingItem; 1] = [trobj(OIL_LAMP, 1, TOOL_CLASS, 1, 1, 0)];

/// C `Blindfold[]`.
static INI_BLINDFOLD: [StartingItem; 1] = [trobj(BLINDFOLD, 0, TOOL_CLASS, 1, 1, 0)];

/// C `Xtra_food[]`.
static INI_XTRA_FOOD: [StartingItem; 1] = [trobj(UNDEF_TYP, UNDEF_SPE, FOOD_CLASS, 2, 2, 0)];

/// C `Leash[]`.
static INI_LEASH: [StartingItem; 1] = [trobj(LEASH, 0, TOOL_CLASS, 1, 1, 0)];

/// C `Towel[]`.
static INI_TOWEL: [StartingItem; 1] = [trobj(TOWEL, 0, TOOL_CLASS, 1, 1, 0)];

/// C `Wishing[]`.
static INI_WISHING: [StartingItem; 1] = [trobj(WAN_WISHING, 3, WAND_CLASS, 1, 1, 0)];

/// C `Money[]`.
static INI_MONEY: [StartingItem; 1] = [trobj(GOLD_PIECE, 0, COIN_CLASS, 1, 1, 0)];

/// C `Skill_A[]`.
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

/// C `Skill_B[]`.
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

/// C `Skill_C[]`.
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

/// C `Skill_H[]`.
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

/// C `Skill_K[]`.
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

/// C `Skill_Mon[]`.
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

/// C `Skill_P[]`.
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

/// C `Skill_R[]`.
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

/// C `Skill_Ran[]`.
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

/// C `Skill_S[]`.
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

/// C `Skill_T[]`.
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

/// C `Skill_V[]`.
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

/// C `Skill_W[]`.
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

/// C `inv_subs[]`: the objects that each race gets instead of another.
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

/// C `worn[]` (`worn.c`): the hero's equipment slots, in C's order.
const WORN_MASKS: [i64; 16] = [
    W_ARM, W_ARMC, W_ARMH, W_ARMS, W_ARMG, W_ARMF, W_ARMU, W_RINGL, W_RINGR, W_WEP, W_SWAPWEP,
    W_QUIVER, W_AMUL, W_TOOL, W_BALL, W_CHAIN,
];

impl Game {
    /// The hero's slot for equipment mask `mask` (one `W_*` bit).
    fn worn_slot(&mut self, mask: i64) -> &mut Option<ObjectId> {
        let w = &mut self.uworn;
        match mask {
            W_ARM => &mut w.uarm,
            W_ARMC => &mut w.uarmc,
            W_ARMH => &mut w.uarmh,
            W_ARMS => &mut w.uarms,
            W_ARMG => &mut w.uarmg,
            W_ARMF => &mut w.uarmf,
            W_ARMU => &mut w.uarmu,
            W_RINGL => &mut w.uleft,
            W_RINGR => &mut w.uright,
            W_WEP => &mut w.uwep,
            W_SWAPWEP => &mut w.uswapwep,
            W_QUIVER => &mut w.uquiver,
            W_AMUL => &mut w.uamul,
            W_TOOL => &mut w.ublindf,
            W_BALL => &mut w.uball,
            W_CHAIN => &mut w.uchain,
            _ => unreachable!("not one equipment slot: {mask:#x}"),
        }
    }

    /// Records that the hero knows object type `obj`, unless a pauper
    /// (without `override_pauper`).
    /// C: u_init.c:knows_object()
    fn knows_object(&mut self, obj: i16, override_pauper: bool) {
        if self.hero.uroleplay.pauper && !override_pauper {
            return;
        }
        self.discover_object(obj, true, false, false);
    }

    /// Learns the ordinary (non-magical) object types of class `sym`.
    /// C: u_init.c:knows_class()
    fn knows_class(&mut self, sym: i8) {
        if self.hero.uroleplay.pauper {
            return;
        }
        let first = self.objects.bases[sym as usize];
        let last = self.objects.bases[sym as usize + 1];
        for ct in first..last {
            let ct = ct as i16;
            if ct == CORNUTHAUM || ct == DUNCE_CAP || ct == SMALL_SHIELD {
                continue;
            }
            let skill = self.objects.classes[ct as usize].subtyp;
            if sym == WEAPON_CLASS {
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
            let class = &self.objects.classes[ct as usize];
            if class.class == sym && !class.magic {
                self.knows_object(ct, false);
            }
        }
    }

    /// C `Role_if()`.
    fn role_if(&self, pm: i16) -> bool {
        self.urole.mnum == pm
    }

    /// The role's starting inventory and the object types it knows. C
    /// starts the turn counter here.
    /// C: u_init.c:u_init_role()
    fn u_init_role(&mut self) {
        self.moves = 1;
        match self.urole.mnum {
            PM_ARCHEOLOGIST => {
                self.ini_inv(&INI_ARCHEOLOGIST);
                if self.rng.rn2(10) == 0 {
                    self.ini_inv(&INI_TINOPENER);
                } else if self.rng.rn2(4) == 0 {
                    self.ini_inv(&INI_LAMP);
                } else if self.rng.rn2(5) == 0 {
                    self.ini_inv(&INI_MAGICMARKER);
                }
                self.knows_object(SACK, false);
                self.knows_object(TOUCHSTONE, false);
            }
            PM_BARBARIAN => {
                if self.rng.rn2(100) >= 50 {
                    self.ini_inv(&INI_BARBARIAN_0);
                } else {
                    self.ini_inv(&INI_BARBARIAN_1);
                }
                if self.rng.rn2(6) == 0 {
                    self.ini_inv(&INI_LAMP);
                }
                self.knows_class(WEAPON_CLASS);
                self.knows_class(ARMOR_CLASS);
            }
            PM_CAVE_DWELLER => self.ini_inv(&INI_CAVE_MAN),
            PM_HEALER => {
                self.hero.umoney0 = i64::from(self.rng.rn1(1000, 1001));
                self.ini_inv(&INI_HEALER);
                if self.rng.rn2(25) == 0 {
                    self.ini_inv(&INI_LAMP);
                }
                self.knows_object(POT_FULL_HEALING, false);
            }
            PM_KNIGHT => {
                self.ini_inv(&INI_KNIGHT);
                self.knows_class(WEAPON_CLASS);
                self.knows_class(ARMOR_CLASS);
                self.hero.uprops[JUMPING].intrinsic |= FROMOUTSIDE;
            }
            PM_MONK => {
                let m_spell: [&[StartingItem]; 3] = [
                    &INI_HEALING_BOOK,
                    &INI_PROTECTION_BOOK,
                    &INI_CONFUSE_MONSTER_BOOK,
                ];
                self.ini_inv(&INI_MONK);
                let book = m_spell[(self.rng.rn2(90) / 30) as usize];
                self.ini_inv(book);
                if self.rng.rn2(4) == 0 {
                    self.ini_inv(&INI_MAGICMARKER);
                } else if self.rng.rn2(10) == 0 {
                    self.ini_inv(&INI_LAMP);
                }
                self.knows_class(ARMOR_CLASS);
                self.knows_object(SHURIKEN, false);
            }
            PM_CLERIC => {
                self.ini_inv(&INI_PRIEST);
                if self.rng.rn2(5) == 0 {
                    self.ini_inv(&INI_MAGICMARKER);
                } else if self.rng.rn2(10) == 0 {
                    self.ini_inv(&INI_LAMP);
                }
                self.knows_object(POT_WATER, true);
            }
            PM_RANGER => {
                self.ini_inv(&INI_RANGER);
                self.knows_class(WEAPON_CLASS);
            }
            PM_ROGUE => {
                self.hero.umoney0 = 0;
                self.ini_inv(&INI_ROGUE);
                if self.rng.rn2(5) == 0 {
                    self.ini_inv(&INI_BLINDFOLD);
                }
                self.knows_object(SACK, false);
                self.knows_class(WEAPON_CLASS);
            }
            PM_SAMURAI => {
                self.ini_inv(&INI_SAMURAI);
                if self.rng.rn2(5) == 0 {
                    self.ini_inv(&INI_BLINDFOLD);
                }
                self.knows_class(WEAPON_CLASS);
                self.knows_class(ARMOR_CLASS);
                for i in MAXOCLASSES as i16..NUM_OBJECTS {
                    if self.objects.classes[i as usize].magic {
                        continue;
                    }
                    if crate::object_types::JAPANESE_ITEMS.contains(&i) {
                        self.knows_object(i, false);
                    }
                }
            }
            PM_TOURIST => {
                self.hero.umoney0 = i64::from(self.rng.rnd(1000));
                self.ini_inv(&INI_TOURIST);
                if self.rng.rn2(25) == 0 {
                    self.ini_inv(&INI_TINOPENER);
                } else if self.rng.rn2(25) == 0 {
                    self.ini_inv(&INI_LEASH);
                } else if self.rng.rn2(25) == 0 {
                    self.ini_inv(&INI_TOWEL);
                } else if self.rng.rn2(20) == 0 {
                    self.ini_inv(&INI_MAGICMARKER);
                }
            }
            PM_VALKYRIE => {
                self.ini_inv(&INI_VALKYRIE);
                if self.rng.rn2(6) == 0 {
                    self.ini_inv(&INI_LAMP);
                }
                self.knows_class(WEAPON_CLASS);
                self.knows_class(ARMOR_CLASS);
            }
            PM_WIZARD => {
                self.ini_inv(&INI_WIZARD);
                if self.rng.rn2(5) == 0 {
                    self.ini_inv(&INI_BLINDFOLD);
                }
            }
            _ => {}
        }
        self.nocreate = [STRANGE_OBJECT; 4];
    }

    /// The race's extra starting objects and the object types it knows.
    /// C: u_init.c:u_init_race()
    fn u_init_race(&mut self) {
        match self.urace.mnum {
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
                    let otyp = TROTYP[self.rng.rn2(TROTYP.len() as i32) as usize];
                    self.ini_inv(&[trobj(otyp, 0, TOOL_CLASS, 1, 1, 0)]);
                }
                for otyp in [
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
                    self.knows_object(otyp, false);
                }
            }
            PM_DWARF => {
                for otyp in [
                    DWARVISH_SPEAR,
                    DWARVISH_SHORT_SWORD,
                    DWARVISH_MATTOCK,
                    DWARVISH_IRON_HELM,
                    DWARVISH_MITHRIL_COAT,
                    DWARVISH_CLOAK,
                    DWARVISH_ROUNDSHIELD,
                ] {
                    self.knows_object(otyp, false);
                }
            }
            PM_ORC => {
                if !self.role_if(PM_WIZARD) {
                    self.ini_inv(&INI_XTRA_FOOD);
                }
                for otyp in [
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
                    self.knows_object(otyp, false);
                }
            }
            _ => {}
        }
    }

    /// Raises strength, then constitution, until the hero can carry the
    /// starting inventory.
    /// C: u_init.c:u_init_carry_attr_boost()
    fn u_init_carry_attr_boost(&mut self) {
        while self.inv_weight() > 0 {
            if self.adjattrib(A_STR, 1, 1) {
                continue;
            }
            if self.adjattrib(A_CON, 1, 1) {
                continue;
            }
            break;
        }
    }

    /// Initializes the hero, except inventory, attributes, skills and
    /// discoveries.
    /// C: u_init.c:u_init_misc()
    pub fn u_init_misc(&mut self) {
        let roleplay = self.hero.uroleplay;
        self.flags.female = self.flags.initgend != 0;
        self.flags.beginner = true;
        // C zeroes u, then sets the game's birthday from the clock, which
        // the oracle fixes (StartupOptions::birthday).
        self.hero = crate::game::Hero::default();
        self.hero.uroleplay = roleplay;

        self.hero.level.level = 1;
        self.hero.uz0.level = 0;
        self.hero.utolev = self.hero.level;
        self.hero.umoved = false;
        self.hero.umortality = 0;
        self.hero.ugrave_arise = NON_PM;
        self.hero.umonnum = self.urole.mnum;
        self.hero.umonster = self.urole.mnum;
        self.hero.ulycn = NON_PM;
        self.set_uasmon();

        self.hero.ulevel = 0;
        let hp = self.newhp();
        self.hero.uhp = hp;
        self.hero.uhpmax = hp;
        self.hero.uhppeak = hp;
        let en = self.newpw();
        self.hero.uen = en;
        self.hero.uenmax = en;
        self.hero.uenpeak = en;
        self.hero.uspellprot = 0;
        self.adjabil(0, 1);
        self.hero.ulevel = 1;
        self.hero.ulevelmax = 1;

        self.init_uhunger();
        for spell in &mut self.spl_book {
            spell.sp_id = NO_SPELL;
        }
        self.hero.ublesscnt = 300;
        let align = crate::tables::ALIGNS[self.flags.initalign as usize].value;
        self.hero.ualignbase = [align, align];
        self.hero.ualign.type_ = align;

        self.hero.nv_range = 1;
        self.hero.xray_range = -1;
        self.hero.unblind_telepat_range = -1;
        if self.hero.uroleplay.blind {
            self.hero.uprops[BLINDED].intrinsic |= FROMOUTSIDE;
        }
        self.hero.uhandedness = if self.rng.rn2(10) != 0 {
            RIGHT_HANDED
        } else {
            LEFT_HANDED
        };
        self.max_rank_sz();
    }

    /// The longest rank title of the role, for the status line.
    /// C: botl.c:max_rank_sz()
    fn max_rank_sz(&mut self) {
        let mut maxr = 0;
        for rank in &self.urole.rank {
            for title in [rank.male, rank.female].into_iter().flatten() {
                maxr = maxr.max(title.len());
            }
        }
        self.mrank_sz = maxr as i32;
    }

    /// The hero starts out not hungry.
    /// C: eat.c:init_uhunger()
    fn init_uhunger(&mut self) {
        self.disp.botl = self.hero.uhs != NOT_HUNGRY || self.hero.atemp.a[A_STR] < 0;
        self.hero.uhunger = 900;
        self.hero.uhs = NOT_HUNGRY;
        if self.hero.atemp.a[A_STR] < 0 {
            self.hero.atemp.a[A_STR] = 0;
            panic!("encumber_msg() is not ported yet");
        }
    }

    /// Sets the hero's form-given properties from `u.umonnum`.
    /// C: polyself.c:set_uasmon()
    pub fn set_uasmon(&mut self) {
        let mdat = self.monsters[self.hero.umonnum as usize];
        let cham = self.hero.youmonst_cham;
        let was_vampshifter = cham >= LOW_PM
            && self.monsters[cham as usize].is_vampire()
            && (self.hero.umonnum == PM_VAMPIRE_BAT
                || self.hero.umonnum == PM_FOG_CLOUD
                || (self.hero.umonnum == PM_WOLF && cham != PM_VAMPIRE));
        if self.hero.uprops[PROT_FROM_SHAPE_CHANGERS].extrinsic != 0
            || self.hero.uprops[PROT_FROM_SHAPE_CHANGERS].intrinsic != 0
        {
            self.hero.youmonst_cham = NON_PM;
        } else if mdat.is_vampire() {
            self.hero.youmonst_cham = self.hero.umonnum;
        } else if !was_vampshifter {
            self.hero.youmonst_cham = NON_PM;
        }
        self.hero.mcham = self.hero.youmonst_cham;

        let mr = mdat.resists;
        let props = [
            (FIRE_RES, mr & MR_FIRE != 0),
            (COLD_RES, mr & MR_COLD != 0),
            (SLEEP_RES, mr & MR_SLEEP != 0),
            (DISINT_RES, mr & MR_DISINT != 0),
            (SHOCK_RES, mr & MR_ELEC != 0),
            (POISON_RES, mr & MR_POISON != 0),
            (ACID_RES, mr & MR_ACID != 0),
            (STONE_RES, mr & MR_STONE != 0),
            (DRAIN_RES, self.hero_resists_drli_by_form(&mdat)),
            (
                ANTIMAGIC,
                mdat.dmgtype(AD_MAGM)
                    || self.hero.umonnum == PM_BABY_GRAY_DRAGON
                    || mdat.dmgtype(AD_RBRE),
            ),
            (
                SICK_RES,
                mdat.symbol == S_FUNGUS || self.hero.umonnum == PM_GHOUL,
            ),
            (STUNNED, self.hero.umonnum == PM_STALKER || mdat.is_bat()),
            (HALLUC_RES, mdat.dmgtype(AD_HALU)),
            (SEE_INVIS, mdat.perceives()),
            (TELEPAT, mdat.telepathic()),
            (INFRAVISION, {
                let form = if self.upolyd() {
                    mdat
                } else {
                    self.monsters[self.urace.mnum as usize]
                };
                form.infravision()
            }),
            (INVIS, mdat.pm_invisible()),
            (TELEPORT, mdat.can_teleport()),
            (TELEPORT_CONTROL, mdat.control_teleport()),
            (LEVITATION, mdat.is_floater()),
            (FLYING, mdat.is_flyer() && !mdat.is_floater()),
            (SWIMMING, mdat.is_swimmer()),
            (PASSES_WALLS, mdat.passes_walls()),
            (REGENERATION, mdat.regenerates()),
            (REFLECTING, self.hero.umonnum == PM_SILVER_DRAGON),
            (BLINDED, !mdat.haseyes()),
            (
                BLND_RES,
                mdat.dmgtype_fromattack(AD_BLND, AT_EXPL).is_some()
                    || mdat.dmgtype_fromattack(AD_BLND, AT_GAZE).is_some(),
            ),
        ];
        for (prop, on) in props {
            let p = &mut self.hero.uprops[prop];
            if on {
                p.intrinsic |= FROMFORM;
            } else {
                p.intrinsic &= !FROMFORM;
            }
        }
        self.float_vs_flight();
        self.polysense();
        // C's status_initialize(REASSESS_ONLY) rechecks which status fields
        // show; the status line is ported in Phase 6.4.
        self.disp.botlx = true;
    }

    /// C `Upolyd`.
    pub fn upolyd(&self) -> bool {
        self.hero.umonnum != self.hero.umonster
    }

    /// C `resists_drli(&youmonst)` with the wielded weapon ignored, as
    /// `set_uasmon()` asks it.
    fn hero_resists_drli_by_form(&self, mdat: &crate::tables::MonsterType) -> bool {
        let mndx = self.hero.umonnum;
        let vampshifter = {
            let cham = self.hero.youmonst_cham;
            cham >= LOW_PM
                && self.monsters[cham as usize].is_vampire()
                && (mndx == PM_VAMPIRE_BAT
                    || mndx == PM_FOG_CLOUD
                    || (mndx == PM_WOLF && cham != PM_VAMPIRE))
        };
        if mdat.is_undead()
            || mdat.is_demon()
            || mdat.is_were()
            || self.hero.ulycn >= LOW_PM
            || mndx == PM_DEATH
            || vampshifter
        {
            return true;
        }
        // C defended(): no weapon; worn dragon scales or an adult dragon form.
        assert!(
            self.uworn.uarm.is_none() && !(PM_GRAY_DRAGON..=PM_YELLOW_DRAGON).contains(&mndx),
            "defended() for dragon armor is not ported yet"
        );
        false
    }

    /// Whether levitation blocks flying, and being stuck in the floor
    /// blocks levitation.
    /// C: polyself.c:float_vs_flight()
    pub(crate) fn float_vs_flight(&mut self) {
        let stuck_in_floor = self.hero.utrap != 0 && self.hero.utraptype != TT_PIT;
        let lev = self.hero.uprops[LEVITATION];
        let fly = self.hero.uprops[FLYING];
        let levitating = lev.intrinsic != 0 || lev.extrinsic != 0;
        if levitating || ((fly.intrinsic != 0 || fly.extrinsic != 0) && stuck_in_floor) {
            self.hero.uprops[FLYING].blocked |= I_SPECIAL;
        } else {
            self.hero.uprops[FLYING].blocked &= !I_SPECIAL;
        }
        if levitating && stuck_in_floor {
            self.hero.uprops[LEVITATION].blocked |= I_SPECIAL;
        } else {
            self.hero.uprops[LEVITATION].blocked &= !I_SPECIAL;
        }
        self.steed_vs_stealth();
        self.disp.botl = true;
    }

    /// Riding blocks stealth; the hero cannot ride until `steed.c` is
    /// ported (Phase 9.2), so this only clears the block.
    /// C: polyself.c:steed_vs_stealth()
    fn steed_vs_stealth(&mut self) {
        self.hero.uprops[STEALTH].blocked &= !FROMOUTSIDE;
    }

    /// The monster types the hero's form senses.
    /// C: polyself.c:polysense()
    fn polysense(&mut self) {
        let mut warnidx = NON_PM;
        let warntype = &mut self.context.warntype;
        warntype.speciesidx = NON_PM;
        warntype.species = None;
        warntype.polyd = 0;
        self.hero.uprops[WARN_OF_MON].intrinsic &= !FROMRACE;
        match self.hero.umonnum {
            PM_PURPLE_WORM | PM_BABY_PURPLE_WORM => warnidx = PM_SHRIEKER,
            PM_VAMPIRE | PM_VAMPIRE_LEADER => {
                self.context.warntype.polyd = M2_HUMAN | M2_ELF;
                self.hero.uprops[WARN_OF_MON].intrinsic |= FROMRACE;
                return;
            }
            _ => {}
        }
        if warnidx >= LOW_PM {
            self.context.warntype.speciesidx = warnidx;
            self.context.warntype.species = Some(warnidx as usize);
            self.hero.uprops[WARN_OF_MON].intrinsic |= FROMRACE;
        }
    }

    /// The quantity of a starting object.
    /// C: u_init.c:trquan()
    fn trquan(&mut self, trop: &StartingItem) -> i64 {
        if trop.trquan_min == 0 {
            return 1;
        }
        i64::from(trop.trquan_min)
            + i64::from(
                self.rng
                    .rn2(i32::from(trop.trquan_max) - i32::from(trop.trquan_min) + 1),
            )
    }

    /// The skills the role can learn.
    /// C: u_init.c:skills_for_role()
    fn skills_for_role(&self) -> &'static [(i8, i8)] {
        match self.urole.mnum {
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

    /// Whether the role cannot learn the school of spellbook `otyp`.
    /// C: u_init.c:restricted_spell_discipline()
    fn restricted_spell_discipline(&self, otyp: i16) -> bool {
        let this_skill = self.spell_skilltype(otyp);
        !self
            .skills_for_role()
            .iter()
            .any(|&(skill, _)| skill == this_skill)
    }

    /// C: spell.c:spell_skilltype()
    pub(crate) fn spell_skilltype(&self, booktype: i16) -> i8 {
        self.objects.classes[booktype as usize].subtyp
    }

    /// A random object of class `oclass` that is neither too powerful nor
    /// useless for a new hero.
    /// C: u_init.c:ini_inv_mkobj_filter()
    fn ini_inv_mkobj_filter(&mut self, oclass: i8, got_level1_spellbook: bool) -> ObjectId {
        let mut obj = self.mkobj(oclass, false);
        let mut otyp = self.objs.get(obj).otyp;
        let mut trycnt = 0;
        while otyp == WAN_WISHING
            || self.nocreate.contains(&otyp)
            || otyp == RIN_LEVITATION
            || otyp == POT_HALLUCINATION
            || otyp == POT_ACID
            || otyp == SCR_AMNESIA
            || otyp == SCR_FIRE
            || otyp == SCR_BLANK_PAPER
            || otyp == SPE_BLANK_PAPER
            || otyp == RIN_AGGRAVATE_MONSTER
            || otyp == RIN_HUNGER
            || otyp == WAN_NOTHING
            || (otyp == RIN_POISON_RESISTANCE && self.urace.mnum == PM_ORC)
            || (otyp == SCR_ENCHANT_WEAPON && self.role_if(PM_MONK))
            || (otyp == SPE_FORCE_BOLT && self.role_if(PM_WIZARD))
            || (self.objs.get(obj).oclass == SPBOOK_CLASS
                && (i32::from(self.objects.classes[otyp as usize].oc2)
                    > if got_level1_spellbook { 3 } else { 1 }
                    || self.restricted_spell_discipline(otyp)))
            || otyp == SPE_NOVEL
        {
            self.dealloc_obj(obj);
            trycnt += 1;
            if trycnt > 1000 {
                obj = self.mksobj(PANCAKE, true, false);
                break;
            }
            obj = self.mkobj(oclass, false);
            otyp = self.objs.get(obj).otyp;
        }
        obj
    }

    /// Substitutes the race's version of a starting object.
    /// C: u_init.c:ini_inv_obj_substitution()
    fn ini_inv_obj_substitution(&mut self, obj: ObjectId) -> i16 {
        if self.urace.mnum != PM_HUMAN {
            let otyp = self.objs.get(obj).otyp;
            if let Some(&(_, _, subs)) = INV_SUBS
                .iter()
                .find(|&&(race, item, _)| race == self.urace.mnum && item == otyp)
            {
                self.objs.get_mut(obj).otyp = subs;
            }
        }
        self.objs.get(obj).otyp
    }

    /// Makes a starting object known and sets its quantity, enchantment
    /// and blessing; true to stop making more like it.
    /// C: u_init.c:ini_inv_adjust_obj()
    fn ini_inv_adjust_obj(&mut self, trop: &StartingItem, obj: ObjectId) -> bool {
        let mut stop = false;
        if trop.trclass == COIN_CLASS {
            self.objs.get_mut(obj).quan = self.hero.umoney0;
        } else {
            let otyp = self.objs.get(obj).otyp;
            let class = self.objects.classes[otyp as usize];
            let chaotic = self.hero.ualign.type_ == A_CHAOTIC;
            let o = self.objs.get_mut(obj);
            if class.uses_known {
                o.known = true;
            }
            o.dknown = true;
            o.bknown = true;
            o.rknown = true;
            if Self::is_container(otyp) || otyp == STATUE {
                o.cknown = true;
                o.lknown = true;
                o.otrapped = false;
            }
            o.cursed = false;
            if o.opoisoned() && !chaotic {
                o.otrapped = false; // C opoisoned
            }
            if o.oclass == WEAPON_CLASS || o.oclass == TOOL_CLASS {
                let quan = self.trquan(trop);
                self.objs.get_mut(obj).quan = quan;
                stop = true;
            } else if o.oclass == GEM_CLASS
                && matches!(otyp, LUCKSTONE | LOADSTONE | FLINT | TOUCHSTONE)
                && otyp != FLINT
            {
                o.quan = 1;
            }
            if trop.trspe != UNDEF_SPE {
                self.objs.get_mut(obj).spe = trop.trspe;
                if trop.trotyp == MAGIC_MARKER && self.objs.get(obj).spe < 96 {
                    let extra = self.rng.rn2(4) as i8;
                    self.objs.get_mut(obj).spe += extra;
                }
            } else if class.class == RING_CLASS && class.charged && self.objs.get(obj).spe <= 0 {
                let spe = self.rng.rne(3, self.hero.ulevel) as i8;
                self.objs.get_mut(obj).spe = spe;
            }
            if trop.trbless != UNDEF_BLESS {
                self.objs.get_mut(obj).blessed = trop.trbless != 0;
            }
        }
        let owt = self.weight(obj) as u32;
        self.objs.get_mut(obj).owt = owt;
        stop
    }

    /// Wears, wields or learns a starting object, and discovers its type.
    /// C: u_init.c:ini_inv_use_obj()
    fn ini_inv_use_obj(&mut self, obj: ObjectId) {
        let o = self.objs.get(obj).clone();
        let class = self.objects.classes[o.otyp as usize];
        if self.objects.description(o.otyp as usize).is_some() && o.known {
            self.discover_object(o.otyp, true, true, false);
        }
        if o.otyp == OIL_LAMP {
            self.discover_object(POT_OIL, true, true, false);
        }
        let armcat = class.subtyp;
        if o.oclass == ARMOR_CLASS {
            let w = self.uworn;
            let uwep_bimanual = w.uwep.is_some_and(|u| self.bimanual(u));
            if armcat == ARM_SHIELD && w.uarms.is_none() && !uwep_bimanual {
                self.set_twoweap(false);
                self.setworn(Some(obj), W_ARMS);
            } else if armcat == ARM_HELM && w.uarmh.is_none() {
                self.setworn(Some(obj), W_ARMH);
            } else if armcat == ARM_GLOVES && w.uarmg.is_none() {
                self.setworn(Some(obj), W_ARMG);
            } else if armcat == ARM_SHIRT && w.uarmu.is_none() {
                self.setworn(Some(obj), W_ARMU);
            } else if armcat == ARM_CLOAK && w.uarmc.is_none() {
                self.setworn(Some(obj), W_ARMC);
            } else if armcat == ARM_BOOTS && w.uarmf.is_none() {
                self.setworn(Some(obj), W_ARMF);
            } else if armcat == ARM_SUIT && w.uarm.is_none() {
                self.setworn(Some(obj), W_ARM);
            }
        }
        if o.oclass == WEAPON_CLASS
            || self.is_weptool(obj)
            || o.otyp == TIN_OPENER
            || o.otyp == FLINT
            || o.otyp == ROCK
        {
            if self.is_ammo(obj) || self.is_missile(obj) {
                if self.uworn.uquiver.is_none() {
                    self.setuqwep(Some(obj));
                }
            } else if self.uworn.uwep.is_none()
                && (self.uworn.uarms.is_none() || !self.bimanual(obj))
            {
                self.setuwep(Some(obj));
            } else if self.uworn.uswapwep.is_none() {
                self.setuswapwep(Some(obj));
            }
        }
        if o.oclass == SPBOOK_CLASS && o.otyp != SPE_BLANK_PAPER {
            self.initialspell(obj);
        }
    }

    /// Gives the hero the objects `trops` describe.
    /// C: u_init.c:ini_inv()
    fn ini_inv(&mut self, trops: &[StartingItem]) {
        if self.hero.uroleplay.pauper {
            return;
        }
        let mut got_sp1 = false;
        let mut i = 0;
        let mut quan = trops.first().map_or(1, |t| self.trquan(t));
        while let Some(trop) = trops.get(i) {
            let obj = if trop.trotyp != UNDEF_TYP {
                self.mksobj(trop.trotyp, true, false)
            } else {
                let obj = self.ini_inv_mkobj_filter(trop.trclass, got_sp1);
                let otyp = self.objs.get(obj).otyp;
                match otyp {
                    WAN_POLYMORPH | RIN_POLYMORPH | POT_POLYMORPH => {
                        self.nocreate[0] = RIN_POLYMORPH_CONTROL;
                    }
                    RIN_POLYMORPH_CONTROL => {
                        self.nocreate[0] = RIN_POLYMORPH;
                        self.nocreate[1] = SPE_POLYMORPH;
                        self.nocreate[2] = POT_POLYMORPH;
                    }
                    _ => {}
                }
                let oclass = self.objs.get(obj).oclass;
                if oclass == RING_CLASS || oclass == SPBOOK_CLASS {
                    self.nocreate[3] = otyp;
                }
                obj
            };
            self.ini_inv_obj_substitution(obj);
            if self.hero.uroleplay.nudist && self.objs.get(obj).oclass == ARMOR_CLASS {
                self.dealloc_obj(obj);
                i += 1;
                // C goes on without drawing a new quantity.
                continue;
            }
            if self.ini_inv_adjust_obj(trop, obj) {
                quan = 1;
            }
            let obj = self.addinv(obj);
            let o = self.objs.get(obj);
            if o.oclass == SPBOOK_CLASS && self.objects.classes[o.otyp as usize].oc2 == 1 {
                got_sp1 = true;
            }
            quan -= 1;
            if quan != 0 {
                continue;
            }
            i += 1;
            quan = trops.get(i).map_or(1, |t| self.trquan(t));
        }
    }

    /// Gives the hero the starting inventory and attributes.
    /// C: u_init.c:u_init_inventory_attrs()
    pub fn u_init_inventory_attrs(&mut self) {
        self.lastinvnr = 51;
        assert!(
            self.invent.is_none(),
            "rerolling the starting inventory (useupall()) is not ported yet"
        );
        self.hero.umoney0 = 0;
        self.u_init_role();
        self.u_init_race();
        if self.discover {
            self.ini_inv(&INI_WISHING);
        }
        if self.hero.umoney0 != 0 {
            self.ini_inv(&INI_MONEY);
        }
        self.hero.umoney0 += self.hidden_gold(true);
        self.init_attr(75);
        self.vary_init_attr();
        self.u_init_carry_attr_boost();
    }

    /// Uses the starting inventory, then sets up skills, spell energy and
    /// armor class.
    /// C: u_init.c:u_init_skills_discoveries()
    pub fn u_init_skills_discoveries(&mut self) {
        let mut otmp = self.invent;
        while let Some(obj) = otmp {
            self.ini_inv_use_obj(obj);
            otmp = self.objs.get(obj).nobj;
        }
        self.skill_init(self.skills_for_role());
        assert!(
            !self.hero.uroleplay.pauper,
            "pauper_reinit() is not ported yet"
        );
        if self.num_spells() != 0 && self.hero.uenmax < 5 {
            let pw = 5; // C SPELL_LEV_PW(1)
            self.hero.uen = pw;
            self.hero.uenmax = pw;
            self.hero.uenpeak = pw;
            let ulevel = self.hero.ulevel as usize;
            self.hero.ueninc[ulevel] = pw as i16;
        }
        self.find_ac();
    }

    // invent.c

    /// Adds free object `obj` to the inventory, merging it into a stack if
    /// it can; returns what it became.
    /// C: invent.c:addinv()
    /// C: invent.c:addinv_core0()
    pub fn addinv(&mut self, obj: ObjectId) -> ObjectId {
        let obj = self.addinv_core0(obj);
        self.update_inventory();
        obj
    }

    /// [`Game::addinv`] without showing the inventory, as C's
    /// `update_perm_invent` asks. C can also put `obj` back before
    /// another object, for a thrown weapon that returns (Phase 8).
    /// C: invent.c:addinv_core0()
    pub(crate) fn addinv_core0(&mut self, obj: ObjectId) -> ObjectId {
        let o = self.objs.get_mut(obj);
        assert!(o.where_ == OBJ_FREE, "addinv: obj not free");
        assert!(
            o.how_lost != LOST_EXPLODING,
            "exploding objects are not ported yet"
        );
        o.no_charge = false;
        if o.cobj.is_some() {
            self.picked_container(obj);
        }
        let o = self.objs.get_mut(obj);
        let obj_was_thrown = o.how_lost == LOST_THROWN;
        o.how_lost = LOST_NONE;
        if std::mem::take(&mut self.loot_reset_justpicked) {
            self.reset_justpicked();
        }
        self.addinv_core1(obj);

        let mut obj = obj;
        let added = 'added: {
            if let Some(q) = self.uworn.uquiver
                && let Some(merged) = self.merged(q, obj)
            {
                break 'added merged;
            }
            let mut prev = None;
            let mut otmp = self.invent;
            while let Some(o) = otmp {
                if let Some(merged) = self.merged(o, obj) {
                    break 'added merged;
                }
                prev = Some(o);
                otmp = self.objs.get(o).nobj;
            }
            self.assigninvlet(obj);
            match prev {
                Some(p) if !self.flags.invlet_constant => {
                    self.objs.get_mut(p).nobj = Some(obj);
                    self.objs.get_mut(obj).nobj = None;
                }
                _ => {
                    self.objs.get_mut(obj).nobj = self.invent;
                    self.invent = Some(obj);
                    if self.flags.invlet_constant {
                        self.reorder_invent();
                    }
                }
            }
            self.objs.get_mut(obj).where_ = OBJ_INVENT;
            assert!(
                !(obj_was_thrown && self.flags.pickup_thrown),
                "refilling the quiver is Phase 8 (throwing)"
            );
            obj
        };
        obj = added;
        self.objs.get_mut(obj).pickup_prev = true;
        self.addinv_core2(obj);
        self.carry_obj_effects(obj);
        obj
    }

    /// Clears the no-charge marks of what container `obj` holds.
    /// C: shk.c:picked_container()
    fn picked_container(&mut self, obj: ObjectId) {
        let mut otmp = self.objs.get(obj).cobj;
        while let Some(o) = otmp {
            if self.objs.get(o).oclass != COIN_CLASS {
                self.objs.get_mut(o).no_charge = false;
                if self.objs.get(o).cobj.is_some() {
                    self.picked_container(o);
                }
            }
            otmp = self.objs.get(o).nobj;
        }
    }

    /// The side effects of carrying `obj`: special items and achievements.
    /// C: invent.c:addinv_core1()
    pub(crate) fn addinv_core1(&mut self, obj: ObjectId) {
        let o = self.objs.get(obj);
        if o.oclass == COIN_CLASS {
            self.disp.botl = true;
        } else if matches!(
            o.otyp,
            AMULET_OF_YENDOR | CANDELABRUM_OF_INVOCATION | BELL_OF_OPENING | SPE_BOOK_OF_THE_DEAD
        ) || o.oartifact != 0
        {
            panic!("carrying invocation items and artifacts is not ported yet");
        }
        let achieveo = &self.context.achieveo;
        if o.o_id == achieveo.mines_prize_oid || o.o_id == achieveo.soko_prize_oid {
            panic!("record_achievement() is not ported yet");
        }
    }

    /// The side effects of carrying `obj` once it is in the inventory.
    /// C: invent.c:addinv_core2()
    pub(crate) fn addinv_core2(&mut self, obj: ObjectId) {
        if self.confers_luck(obj) {
            self.set_moreluck();
        }
        let o = self.objs.get(obj);
        let otyp = o.otyp;
        if self.role_if(PM_ARCHEOLOGIST)
            && o.oclass == SCROLL_CLASS
            && otyp != SCR_BLANK_PAPER
            && !self.blind()
            && !self.objects.classes[otyp as usize].name_known
        {
            // Archeologists can read a scroll's label.
            self.observe_object(obj);
            let name = self.yname(obj);
            self.pline(&format!("You decipher the label on {name}."));
            self.makeknown(otyp);
            self.hero.uconduct.literate += 1;
        }
    }

    /// Works out the hero's luck bonus from what they carry.
    /// C: attrib.c:set_moreluck()
    pub fn set_moreluck(&mut self) {
        const LUCKADD: i8 = 3;
        let luckbon = self.stone_luck(true);
        self.hero.moreluck = if luckbon == 0 && self.carrying(LUCKSTONE).is_none() {
            0
        } else if luckbon >= 0 {
            LUCKADD
        } else {
            -LUCKADD
        };
    }

    /// Which way the hero's luck stones go: -1, 0 or 1.
    /// C: attrib.c:stone_luck()
    pub(crate) fn stone_luck(&self, include_uncursed: bool) -> i64 {
        let mut bonchance = 0;
        for obj in self.objs.nobj_chain(self.invent) {
            if self.confers_luck(obj) {
                let o = self.objs.get(obj);
                if o.cursed {
                    bonchance -= o.quan;
                } else if o.blessed || include_uncursed {
                    bonchance += o.quan;
                }
            }
        }
        bonchance.signum()
    }

    /// C: invent.c:carry_obj_effects()
    fn carry_obj_effects(&mut self, obj: ObjectId) {
        let o = self.objs.get(obj);
        if o.otyp == FIGURINE
            && o.cursed
            && o.corpsenm != i32::from(NON_PM)
            && !self.dead_species(o.corpsenm, true)
        {
            self.attach_fig_transform_timeout(obj);
        }
    }

    /// Gives `otmp` an inventory letter, keeping its own if that is free.
    /// C: invent.c:assigninvlet()
    pub(crate) fn assigninvlet(&mut self, otmp: ObjectId) {
        if self.objs.get(otmp).oclass == COIN_CLASS {
            self.objs.get_mut(otmp).invlet = GOLD_SYM;
            return;
        }
        let mut inuse = [false; INVLET_BASIC as usize];
        let mut obj = self.invent;
        while let Some(o) = obj {
            if o != otmp {
                let i = i32::from(self.objs.get(o).invlet);
                if (i32::from(b'a')..=i32::from(b'z')).contains(&i) {
                    inuse[(i - i32::from(b'a')) as usize] = true;
                } else if (i32::from(b'A')..=i32::from(b'Z')).contains(&i) {
                    inuse[(i - i32::from(b'A') + 26) as usize] = true;
                }
                if i == i32::from(self.objs.get(otmp).invlet) {
                    self.objs.get_mut(otmp).invlet = 0;
                }
            }
            obj = self.objs.get(o).nobj;
        }
        let i = self.objs.get(otmp).invlet as u8;
        if i != 0 && i.is_ascii_alphabetic() {
            return;
        }
        let mut i = self.lastinvnr + 1;
        while i != self.lastinvnr {
            if i == INVLET_BASIC {
                i = -1;
                i += 1;
                continue;
            }
            if !inuse[i as usize] {
                break;
            }
            i += 1;
        }
        self.objs.get_mut(otmp).invlet = if inuse[i as usize] {
            NOINVSYM as i8
        } else if i < 26 {
            (b'a' + i as u8) as i8
        } else {
            (b'A' + (i - 26) as u8) as i8
        };
        self.lastinvnr = i;
    }

    /// Sorts the inventory by letter (C `inv_rank()`: the letter with
    /// case swapped).
    /// C: invent.c:reorder_invent()
    pub(crate) fn reorder_invent(&mut self) {
        let rank = |g: &Game, o: ObjectId| g.objs.get(o).invlet ^ 0o40;
        loop {
            let mut need_more_sorting = false;
            let mut prev: Option<ObjectId> = None;
            let mut otmp = self.invent;
            while let Some(o) = otmp {
                let next = self.objs.get(o).nobj;
                if let Some(n) = next
                    && rank(self, n) < rank(self, o)
                {
                    need_more_sorting = true;
                    match prev {
                        Some(p) => self.objs.get_mut(p).nobj = Some(n),
                        None => self.invent = Some(n),
                    }
                    self.objs.get_mut(o).nobj = self.objs.get(n).nobj;
                    self.objs.get_mut(n).nobj = Some(o);
                    prev = Some(n);
                } else {
                    prev = Some(o);
                    otmp = next;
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
        let mut obj = self.invent;
        while let Some(o) = obj {
            let ob = self.objs.get(o);
            if ob.cobj.is_some() && (ob.cknown || even_if_unknown) {
                value += self.contained_gold(o, even_if_unknown);
            }
            obj = ob.nobj;
        }
        value
    }

    /// The gold in container `obj` and the containers inside it.
    /// C: shk.c:contained_gold()
    fn contained_gold(&self, obj: ObjectId, even_if_unknown: bool) -> i64 {
        let mut value = 0;
        let mut otmp = self.objs.get(obj).cobj;
        while let Some(o) = otmp {
            let ob = self.objs.get(o);
            if ob.oclass == COIN_CLASS {
                value += ob.quan;
            } else if ob.cobj.is_some() && (ob.cknown || even_if_unknown) {
                value += self.contained_gold(o, even_if_unknown);
            }
            otmp = ob.nobj;
        }
        value
    }

    // hack.c

    /// How much more the hero carries than they can.
    /// C: hack.c:inv_weight()
    pub fn inv_weight(&mut self) -> i32 {
        let mut wt = 0;
        let mut otmp = self.invent;
        let throws_rocks = self.monsters[self.hero.umonnum as usize].throws_rocks();
        while let Some(o) = otmp {
            let ob = self.objs.get(o);
            if ob.oclass == COIN_CLASS {
                wt += ((ob.quan + 50) / 100) as i32;
            } else if ob.otyp != BOULDER || !throws_rocks {
                wt += ob.owt as i32;
            }
            otmp = ob.nobj;
        }
        self.wc = self.weight_cap();
        wt - self.wc
    }

    /// How much the hero can carry.
    /// C: hack.c:weight_cap()
    pub fn weight_cap(&mut self) -> i32 {
        const WT_WEIGHTCAP_STRCON: i64 = 25;
        const WT_WEIGHTCAP_SPARE: i64 = 50;
        const MAX_CARR_CAP: i64 = 1000;
        const WT_WOUNDEDLEG_REDUCT: i64 = 100;
        // Boots of levitation do not help until they are fully on.
        let save_elev = self.hero.uprops[LEVITATION].extrinsic;
        let boots_on = AfterMove::ArmorOn(crate::wear::ArmorSlot::Boots);
        if self.ml.afternmv == Some(boots_on) && save_elev & W_ARMF != 0 {
            self.hero.uprops[LEVITATION].extrinsic &= !W_ARMF;
            self.float_vs_flight();
        }
        let save_blev = self.hero.uprops[LEVITATION].blocked;
        self.hero.uprops[LEVITATION].blocked &= !I_SPECIAL;
        let mut carrcap = WT_WEIGHTCAP_STRCON
            * (i64::from(self.acurrstr()) + i64::from(self.acurr(A_CON)))
            + WT_WEIGHTCAP_SPARE;
        assert!(
            !self.upolyd(),
            "a polymorphed hero's capacity is not ported yet"
        );
        let lev = self.hero.uprops[LEVITATION];
        let levitation = (lev.intrinsic != 0 || lev.extrinsic != 0) && lev.blocked == 0;
        let on_air = self
            .topology
            .is_special(self.hero.level)
            .is_some_and(|l| l.definition.name == "air");
        if levitation || on_air {
            carrcap = MAX_CARR_CAP;
        } else {
            carrcap = carrcap.min(MAX_CARR_CAP);
            let fly = self.hero.uprops[FLYING];
            let flying = (fly.intrinsic != 0 || fly.extrinsic != 0) && fly.blocked == 0;
            if !flying {
                let legs = self.hero.uprops[WOUNDED_LEGS].extrinsic;
                if legs & W_RINGL != 0 {
                    carrcap -= WT_WOUNDEDLEG_REDUCT;
                }
                if legs & W_RINGR != 0 {
                    carrcap -= WT_WOUNDEDLEG_REDUCT;
                }
            }
        }
        let now = self.hero.uprops[LEVITATION];
        if now.extrinsic != save_elev || now.blocked != save_blev {
            self.hero.uprops[LEVITATION].extrinsic = save_elev;
            self.hero.uprops[LEVITATION].blocked = save_blev;
            self.float_vs_flight();
        }
        carrcap.max(1) as i32
    }

    // worn.c and wield.c

    /// Puts `obj` (or nothing) in the hero's equipment slots `mask`.
    /// C: worn.c:setworn()
    pub fn setworn(&mut self, obj: Option<ObjectId>, mask: i64) {
        assert!(
            mask & (W_ARM | I_SPECIAL) != (W_ARM | I_SPECIAL),
            "restoring a hero's skin is not ported yet"
        );
        for wmask in WORN_MASKS {
            if wmask & mask == 0 {
                continue;
            }
            if let Some(oobj) = *self.worn_slot(wmask) {
                let o = self.objs.get(oobj);
                let (omask, oartifact, otyp) = (o.owornmask, o.oartifact, o.otyp);
                assert!(omask & wmask != 0, "Setworn: mask={wmask:#010x}.");
                if self.hero.twoweap && omask & (W_WEP | W_SWAPWEP) != 0 {
                    self.set_twoweap(false);
                }
                self.objs.get_mut(oobj).owornmask &= !wmask;
                if wmask & !(W_SWAPWEP | W_QUIVER) != 0 {
                    let p = self.objects.classes[otyp as usize].oprop;
                    self.hero.uprops[p].extrinsic &= !wmask;
                    // C: monstunseesu_prop(), for monsters (Phase 8).
                    let p = self.w_blocks(oobj, mask);
                    if p != 0 {
                        self.hero.uprops[p].blocked &= !wmask;
                    }
                    assert!(oartifact == 0, "set_artifact_intrinsic() is Phase 9.3");
                }
                self.cancel_doff(oobj, wmask);
            }
            *self.worn_slot(wmask) = obj;
            if let Some(o) = obj {
                self.objs.get_mut(o).owornmask |= wmask;
                if wmask & !(W_SWAPWEP | W_QUIVER) != 0 {
                    let ob = self.objs.get(o);
                    if ob.oclass == WEAPON_CLASS || self.is_weptool(o) || mask != W_WEP {
                        let p = self.objects.classes[ob.otyp as usize].oprop;
                        self.hero.uprops[p].extrinsic |= wmask;
                        let p = self.w_blocks(o, mask);
                        if p != 0 {
                            self.hero.uprops[p].blocked |= wmask;
                        }
                    }
                    assert!(
                        self.objs.get(o).oartifact == 0,
                        "set_artifact_intrinsic() is not ported yet"
                    );
                }
            }
        }
        if let Some(o) = obj
            && self.objs.get(o).owornmask & W_ARMOR != 0
        {
            self.hero.uroleplay.nudist = false;
        }
        self.iflags.tux_penalty =
            self.uworn.uarm.is_some() && self.role_if(PM_MONK) && self.urole.spelarmr != 0;
        if (self.flags.weaponstatus && mask & W_WEP != 0)
            || (self.flags.armorstatus && mask & W_ARMOR != 0)
        {
            self.disp.botl = true;
        }
        self.update_inventory();
        self.recalc_telepat_range();
    }

    /// Takes `obj` out of whatever equipment slots it is in.
    /// C: worn.c:setnotworn()
    pub fn setnotworn(&mut self, obj: Option<ObjectId>) {
        let Some(o) = obj else { return };
        if self.hero.twoweap && (obj == self.uworn.uwep || obj == self.uworn.uswapwep) {
            self.set_twoweap(false);
        }
        let mut unworn = 0;
        for wmask in WORN_MASKS {
            if *self.worn_slot(wmask) != obj {
                continue;
            }
            self.cancel_doff(o, wmask);
            *self.worn_slot(wmask) = None;
            unworn |= wmask;
            let ob = self.objs.get_mut(o);
            ob.owornmask &= !wmask;
            let (otyp, oartifact) = (ob.otyp, ob.oartifact);
            let p = self.objects.classes[otyp as usize].oprop;
            self.hero.uprops[p].extrinsic &= !wmask;
            assert!(oartifact == 0, "set_artifact_intrinsic() is Phase 9.3");
            let p = self.w_blocks(o, wmask);
            if p != 0 {
                self.hero.uprops[p].blocked &= !wmask;
            }
        }
        if self.uworn.uarm.is_none() {
            self.iflags.tux_penalty = false;
        }
        if (self.flags.weaponstatus && unworn & W_WEP != 0)
            || (self.flags.armorstatus && unworn & W_ARMOR != 0)
        {
            self.disp.botl = true;
        }
        self.update_inventory();
        self.recalc_telepat_range();
    }

    /// Whether `obj` is welded to the hero's hand, which the hero learns
    /// is a curse.
    /// C: wield.c:welded()
    pub fn welded(&mut self, obj: ObjectId) -> bool {
        if Some(obj) != self.uworn.uwep {
            return false;
        }
        let welded = self.will_weld(obj);
        if welded {
            self.set_bknown(obj, true);
        }
        welded
    }

    /// Whether `obj` welds itself to a hand that wields it.
    /// C macro: wield.c:will_weld()
    pub fn will_weld(&self, obj: ObjectId) -> bool {
        let o = self.objs.get(obj);
        o.cursed
            && (o.oclass == WEAPON_CLASS
                || self.is_weptool(obj)
                || matches!(o.otyp, HEAVY_IRON_BALL | IRON_CHAIN | TIN_OPENER))
    }

    /// Says that welded `obj` cannot be let go.
    /// C: wield.c:weldmsg()
    pub fn weldmsg(&mut self, obj: ObjectId) {
        let hand = if self.bimanual(obj) { "hands" } else { "hand" };
        let savewornmask = std::mem::take(&mut self.objs.get_mut(obj).owornmask);
        let name = self.yobjnam2(obj, Some("are"));
        self.pline(&format!("{name} welded to your {hand}!"));
        self.objs.get_mut(obj).owornmask = savewornmask;
    }

    /// C: worn.c:recalc_telepat_range()
    fn recalc_telepat_range(&mut self) {
        let mut nobjs = 0;
        for wmask in WORN_MASKS {
            if let Some(o) = *self.worn_slot(wmask)
                && self.objects.classes[self.objs.get(o).otyp as usize].oprop == TELEPAT
            {
                nobjs += 1;
            }
        }
        if self.hero.uprops[TELEPAT].extrinsic & W_ART != 0 {
            nobjs += 1;
        }
        self.hero.unblind_telepat_range = if nobjs != 0 {
            BOLT_LIM * BOLT_LIM * nobjs
        } else {
            -1
        };
    }

    /// C: wield.c:setuwep()
    pub fn setuwep(&mut self, obj: Option<ObjectId>) {
        if obj == self.uworn.uwep {
            return;
        }
        let olduwep = self.uworn.uwep;
        self.setworn(obj, W_WEP);
        let is_ogre = |g: &Game, o: Option<ObjectId>| {
            o.is_some_and(|o| i16::from(g.objs.get(o).oartifact) == ART_OGRESMASHER)
        };
        if self.uworn.uwep == obj && (is_ogre(self, self.uworn.uwep) || is_ogre(self, olduwep)) {
            self.disp.botl = true;
        }
        assert!(
            olduwep.is_none_or(|o| !self.objs.get(o).lamplit),
            "unwielding a lit artifact is not ported yet"
        );
        self.unweapon = match obj {
            Some(o) => {
                let ob = self.objs.get(o);
                if ob.oclass == WEAPON_CLASS {
                    let skill = self.objects.classes[ob.otyp as usize].subtyp;
                    self.is_launcher(o)
                        || self.is_ammo(o)
                        || self.is_missile(o)
                        || ((skill == P_POLEARMS || skill == P_LANCE)
                            && i16::from(ob.oartifact) != ART_SNICKERSNEE)
                } else {
                    !self.is_weptool(o) && !(ob.otyp == TOWEL && ob.spe > 0)
                }
            }
            None => true,
        };
    }

    /// C: wield.c:setuqwep()
    pub fn setuqwep(&mut self, obj: Option<ObjectId>) {
        self.setworn(obj, W_QUIVER);
    }

    /// C: wield.c:setuswapwep()
    pub fn setuswapwep(&mut self, obj: Option<ObjectId>) {
        self.setworn(obj, W_SWAPWEP);
    }

    /// C: wield.c:set_twoweap()
    pub(crate) fn set_twoweap(&mut self, on_off: bool) {
        if on_off != self.hero.twoweap {
            self.hero.twoweap = on_off;
            if self.flags.weaponstatus {
                self.disp.botl = true;
            }
        }
    }

    // obj.h predicates

    fn obj_skill(&self, obj: ObjectId) -> i8 {
        self.objects.classes[self.objs.get(obj).otyp as usize].subtyp
    }

    /// C `is_weptool()`.
    pub(crate) fn is_weptool(&self, obj: ObjectId) -> bool {
        self.objs.get(obj).oclass == TOOL_CLASS && self.obj_skill(obj) != P_NONE
    }

    /// C `is_ammo()`.
    pub(crate) fn is_ammo(&self, obj: ObjectId) -> bool {
        let c = self.objs.get(obj).oclass;
        (c == WEAPON_CLASS || c == GEM_CLASS)
            && (-P_CROSSBOW..=-P_BOW).contains(&self.obj_skill(obj))
    }

    /// C `is_missile()`.
    pub(crate) fn is_missile(&self, obj: ObjectId) -> bool {
        let c = self.objs.get(obj).oclass;
        (c == WEAPON_CLASS || c == TOOL_CLASS)
            && (-P_BOOMERANG..=-P_DART).contains(&self.obj_skill(obj))
    }

    /// C `is_launcher()`.
    pub(crate) fn is_launcher(&self, obj: ObjectId) -> bool {
        self.objs.get(obj).oclass == WEAPON_CLASS
            && (P_BOW..=P_CROSSBOW).contains(&self.obj_skill(obj))
    }

    /// C `bimanual()`.
    pub(crate) fn bimanual(&self, obj: ObjectId) -> bool {
        let o = self.objs.get(obj);
        (o.oclass == WEAPON_CLASS || o.oclass == TOOL_CLASS)
            && self.objects.classes[o.otyp as usize].big
    }

    // weapon.c

    /// The skill object `obj` is used with.
    /// C: weapon.c:weapon_type()
    pub(crate) fn weapon_type(&self, obj: Option<ObjectId>) -> i8 {
        let Some(obj) = obj else {
            return P_BARE_HANDED_COMBAT;
        };
        let c = self.objs.get(obj).oclass;
        if c != WEAPON_CLASS && c != TOOL_CLASS && c != GEM_CLASS {
            return P_NONE;
        }
        self.obj_skill(obj).abs()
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
        let mut obj = self.invent;
        while let Some(o) = obj {
            if !self.is_ammo(o) {
                let skill = self.weapon_type(Some(o));
                if skill != P_NONE {
                    self.hero.weapon_skills[skill as usize].skill = P_BASIC.into();
                }
            }
            obj = self.objs.get(o).nobj;
        }
        let skills = &mut self.hero.weapon_skills;
        if self.urole.mnum == PM_HEALER || self.urole.mnum == PM_MONK {
            skills[P_HEALING_SPELL as usize].skill = P_BASIC.into();
        } else if self.urole.mnum == PM_CLERIC {
            skills[P_CLERIC_SPELL as usize].skill = P_BASIC.into();
        } else if self.urole.mnum == PM_WIZARD {
            skills[P_ATTACK_SPELL as usize].skill = P_BASIC.into();
            skills[P_ENCHANTMENT_SPELL as usize].skill = P_BASIC.into();
        }
        for &(skill, skmax) in class_skill {
            let s = &mut skills[skill as usize];
            s.max_skill = skmax.into();
            if s.skill == i16::from(P_ISRESTRICTED) {
                s.skill = P_UNSKILLED.into();
            }
        }
        let bare = &mut skills[P_BARE_HANDED_COMBAT as usize];
        if bare.max_skill > i16::from(P_EXPERT) {
            bare.skill = P_BASIC.into();
        }
        if self.urole.petnum == PM_PONY {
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
        let special = self.spell_skilltype(self.urole.spelspec as i16);
        self.unrestrict_weapon_skill(special);
        if !self.hero.uroleplay.pauper {
            self.skill_based_spellbook_id();
        }
    }

    /// C: weapon.c:unrestrict_weapon_skill()
    fn unrestrict_weapon_skill(&mut self, skill: i8) {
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
        let first = self.objects.bases[SPBOOK_CLASS as usize];
        let last = self.objects.bases[SPBOOK_CLASS as usize + 1];
        for booktype in first..last {
            let booktype = booktype as i16;
            let skill = self.spell_skilltype(booktype);
            if skill == P_NONE {
                continue;
            }
            let known_up_to_level = match self.hero.weapon_skills[skill as usize].skill as i8 {
                P_BASIC => 3,
                P_SKILLED => 5,
                P_EXPERT | P_MASTER | P_GRAND_MASTER => 7,
                _ => {
                    if self.hero.uroleplay.pauper {
                        0
                    } else {
                        1
                    }
                }
            };
            if self.objects.classes[booktype as usize].oc2 <= known_up_to_level {
                self.discover_object(booktype, true, false, false);
            }
        }
    }

    /// Learns the spell of a starting spellbook.
    /// C: spell.c:initialspell()
    fn initialspell(&mut self, obj: ObjectId) {
        let otyp = self.objs.get(obj).otyp;
        let i = (0..MAXSPELL)
            .find(|&i| self.spl_book[i].sp_id == NO_SPELL || self.spl_book[i].sp_id == otyp);
        match i {
            None => panic!("Too many spells memorized!"),
            Some(i) if self.spl_book[i].sp_id != NO_SPELL => {
                panic!("Spell {otyp} already known.")
            }
            Some(i) => {
                self.spl_book[i] = Spell {
                    sp_id: otyp,
                    sp_lev: self.objects.classes[otyp as usize].oc2.into(),
                    sp_know: KEEN,
                };
            }
        }
    }

    /// How many spells the hero knows.
    /// C: spell.c:num_spells()
    pub fn num_spells(&self) -> usize {
        (0..MAXSPELL)
            .find(|&i| self.spl_book[i].sp_id == NO_SPELL)
            .unwrap_or(MAXSPELL)
    }

    // do_wear.c

    /// Recomputes the hero's armor class.
    /// C: do_wear.c:find_ac()
    pub fn find_ac(&mut self) {
        let mut uac = i32::from(self.monsters[self.hero.umonnum as usize].ac);
        let w = self.uworn;
        for o in [w.uarm, w.uarmc, w.uarmh, w.uarmf, w.uarms, w.uarmg, w.uarmu]
            .into_iter()
            .flatten()
        {
            uac -= self.arm_bonus(o);
        }
        for ring in [w.uleft, w.uright].into_iter().flatten() {
            let r = self.objs.get(ring);
            if r.otyp == RIN_PROTECTION {
                uac -= i32::from(r.spe);
            }
        }
        if w.uamul
            .is_some_and(|a| self.objs.get(a).otyp == AMULET_OF_GUARDING)
        {
            uac -= 2;
        }
        if self.hero.uprops[PROTECTION].intrinsic & INTRINSIC != 0 {
            uac -= self.hero.ublessed;
        }
        uac -= i32::from(self.hero.uspellprot);
        if uac.abs() > AC_MAX {
            uac = uac.signum() * AC_MAX;
        }
        if uac != i32::from(self.hero.uac) {
            self.hero.uac = uac as i8;
            self.disp.botl = true;
        }
    }
}

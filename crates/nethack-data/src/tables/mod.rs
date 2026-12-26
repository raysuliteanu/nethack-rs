// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from objclass.h. The Git history records
// each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Pasi Kallinen, 2018.
// NetHack may be freely redistributed.  See license for details.

//! The engine's constant tables, generated from the compiled C tables
//! ([ADR 0006](../../docs/adr/0006-static-tables.md)). The types are written
//! by hand; the data modules are written by `just gen-tables` and must not be
//! edited.

mod artifacts;
mod commands;
mod enum_names;
mod glyphs;
/// The C enum and `#define` constants the port names (`PM_*`, object
/// types, `M1_*`, ...), with C's names.
#[rustfmt::skip]
pub mod ids;
pub mod monster_type;
mod monsters;
mod objects;
mod roles;
mod shops;
mod symbols;

pub use artifacts::ARTIFACTS;
pub use commands::EXTCMDLIST;
pub use enum_names::ENUM_NAMES;
pub use glyphs::GLYPH_TTYCHAR;
pub use monsters::MONSTERS;
pub use objects::OBJECTS;
pub use roles::{ALIGNS, GENDERS, RACES, ROLES};
pub use shops::SHTYPES;
pub use symbols::{DEF_MONSYMS, DEF_OC_SYMS, DEF_R_OC_SYMS, DEF_WARNSYMS, DEFSYMS, LOADSYMS};

/// A kind of object: the index of its [`ObjectType`] in [`OBJECTS`], the
/// object constants in [`ids`] (`STRANGE_OBJECT` .. `ACID_VENOM`).
/// Ordered and counted through, as C takes the kinds of a class as a range
/// from `bases[]` and offsets one kind from another; that arithmetic is
/// done on the inner integer.
/// C: enum objects_nums
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ObjectTypeId(pub i16);

impl ObjectTypeId {
    /// The kind's entry in [`OBJECTS`] and the tables indexed by kind.
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// A species of monster: the index of its [`MonsterType`] in [`MONSTERS`],
/// the `PM_*` constants in [`ids`], or one of C's markers below 0 (`NON_PM`
/// for none). Ordered, as C takes ranges of related species; offsets
/// between species, and from a species to an object type or a glyph, are
/// done on the inner integer.
/// C: enum monnums
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Species(pub i16);

impl Species {
    /// The species' entry in [`MONSTERS`] and the tables indexed by species.
    pub const fn index(self) -> usize {
        self.0 as usize
    }

    /// The species, or `None` for C's `NON_PM`.
    pub fn known(self) -> Option<Species> {
        (self != ids::NON_PM).then_some(self)
    }
}

/// One object type's compiled-in properties: an entry of C `objects[]` as
/// `objects_globals_init()` sets it, with its names from `obj_descr[]`. The
/// original C type is `struct objclass`.
///
/// The fields that C changes during a game (`oc_name_idx`, `oc_descr_idx`,
/// `oc_uname`, `oc_encountered` and the shop price observations) hold the
/// same initial values in every entry and are not part of the table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObjectType {
    /// C `oc_name`: the actual name.
    pub name: Option<&'static str>,
    /// C `oc_descr`: the description shown while the name is unknown.
    pub description: Option<&'static str>,
    /// C `oc_name_known`.
    pub name_known: bool,
    /// C `oc_merge`: equal objects of this type merge.
    pub merge: bool,
    /// C `oc_uses_known`: `obj->known` affects the full description.
    pub uses_known: bool,
    /// C `oc_magic`.
    pub magic: bool,
    /// C `oc_charged`: may have +n or (n) charges.
    pub charged: bool,
    /// C `oc_unique`.
    pub unique: bool,
    /// Cannot be wished for.
    /// C: oc_nowish
    pub no_wish: bool,
    /// C `oc_big` (also `oc_bimanual` and `oc_bulky`).
    pub big: bool,
    /// C `oc_tough`: hard gems and rings.
    pub tough: bool,
    /// Zap style, or strike modes for weapons.
    /// C: oc_dir
    pub direction: u8,
    /// C `oc_material` (`enum obj_material_types`).
    pub material: u8,
    /// C `oc_subtyp` (also `oc_skill` and `oc_armcat`).
    /// C: oc_subtyp
    pub subtype: i8,
    /// The property conveyed.
    /// C: oc_oprop
    pub property: u8,
    /// C `oc_class` (`enum objclass_classes`).
    pub class: i8,
    /// C `oc_delay`: delay when using the object.
    pub delay: i8,
    /// C `oc_color`.
    pub color: u8,
    /// Generation probability.
    /// C: oc_prob
    pub probability: i16,
    /// C `oc_weight`.
    pub weight: u32,
    /// C `oc_cost`: base shop price.
    pub cost: i16,
    /// Maximum damage to small monsters.
    /// C: oc_wsdam
    pub small_damage: i8,
    /// Maximum damage to large monsters.
    /// C: oc_wldam
    pub large_damage: i8,
    /// A weapon's to-hit bonus or armor's armor class; read it through
    /// [`ObjectType::to_hit_bonus`] or [`ObjectType::armor_class`].
    /// C: oc_oc1
    pub extra1: i8,
    /// Armor's magic cancellation or a spellbook's level; read it through
    /// [`ObjectType::magic_cancellation`] or [`ObjectType::spell_level`].
    /// C: oc_oc2
    pub extra2: i8,
    /// C `oc_nutrition`.
    pub nutrition: u16,
}

impl ObjectType {
    /// A weapon's to-hit bonus.
    /// C macro: objclass.h:oc_hitbon
    pub fn to_hit_bonus(&self) -> i8 {
        self.extra1
    }

    /// Armor's base armor class.
    /// C macro: objclass.h:a_ac
    pub fn armor_class(&self) -> i8 {
        self.extra1
    }

    /// Armor's magic cancellation.
    /// C macro: objclass.h:a_can
    pub fn magic_cancellation(&self) -> i8 {
        self.extra2
    }

    /// A spellbook's level.
    /// C macro: objclass.h:oc_level
    pub fn spell_level(&self) -> i8 {
        self.extra2
    }
}

/// How a monster attacks (the `AT_*` constants in [`ids`]): `AT_NONE` ends a
/// monster's attacks. Ordered, as C tests `AT_STNG <= kind < AT_WEAP`.
/// C: attack.aatyp, AT_*
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AttackKind(pub u8);

/// What an attack does (the `AD_*` constants in [`ids`]): dense from
/// `AD_PHYS`, then the spellcasting and breath specials from `AD_CLRC`.
/// Ordered, as C tests ranges such as `AD_MAGM..=AD_SPC2`; arithmetic that
/// turns one into a ray or explosion type works on the inner integer.
/// C: attack.adtyp, AD_*
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DamageType(pub u8);

/// One attack of a monster type; the original C type is `struct attack`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Attack {
    /// C: aatyp
    pub kind: AttackKind,
    /// C: adtyp
    pub damage_type: DamageType,
    /// The number of damage dice.
    /// C: damn
    pub dice_count: u8,
    /// The sides of each damage die.
    /// C: damd
    pub dice_sides: u8,
}

/// The sound a monster type makes or the way it talks (the `MS_*`
/// constants in [`ids`]). An enum, as it is never saved and C stores no
/// other value; the discriminants are C's, and the derived order follows
/// them, as C tests `sound <= MS_ANIMAL` and `sound >= MS_HUMANOID`.
/// C: enum ms_sounds
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum MonsterSound {
    /// Makes no sound.
    Silent = 0,
    /// If full moon, may howl.
    Bark = 1,
    /// Mews or hisses.
    Mew = 2,
    /// Roars.
    Roar = 3,
    /// Adult male crocodiles; hatchlings chirp.
    Bellow = 4,
    /// Growls.
    Growl = 5,
    /// Squeaks, as a rodent.
    /// C: MS_SQEEK
    Squeak = 6,
    /// Squawks, as a bird.
    /// C: MS_SQAWK
    Squawk = 7,
    /// Baby crocodile.
    Chirp = 8,
    /// Hisses.
    Hiss = 9,
    /// Buzzes (killer bee).
    Buzz = 10,
    /// Grunts (or speaks own language).
    Grunt = 11,
    /// Neighs, as an equine.
    Neigh = 12,
    /// Minotaurs, rothes.
    Moo = 13,
    /// Wails, as a tortured soul.
    Wail = 14,
    /// Gurgles, as liquid or through saliva.
    Gurgle = 15,
    /// Burbles (jabberwock).
    Burble = 16,
    /// Trumpets (elephant): the last animal noise, `MS_ANIMAL`.
    Trumpet = 17,
    /// Wakes up others.
    Shriek = 18,
    /// Rattles bones (skeleton).
    Bones = 19,
    /// Grins, smiles, giggles, and laughs.
    Laugh = 20,
    /// Says something or other.
    Mumble = 21,
    /// Imitates others (leocrotta).
    Imitate = 22,
    /// Lycanthrope in human form.
    Were = 23,
    /// Intelligent brutes.
    Orc = 24,
    /// Generic traveling companion: from here on, speech can be comprehended.
    Humanoid = 25,
    /// "Stop in the name of the law!" (Kops).
    Arrest = 26,
    /// Army and watchmen expressions.
    Soldier = 27,
    /// "Please drop that gold and follow me."
    Guard = 28,
    /// "Thank you for freeing me!"
    Djinni = 29,
    /// "Take off your shirt, please."
    Nurse = 30,
    /// "Hello, sailor." (Nymphs).
    Seduce = 31,
    /// Vampiric seduction, Vlad's exclamations.
    Vampire = 32,
    /// Asks for money, or berates you.
    Bribe = 33,
    /// Berates (demons) or intimidates (Wiz).
    Cuss = 34,
    /// Astral level special monsters.
    Rider = 35,
    /// Your class leader.
    Leader = 36,
    /// Your nemesis.
    Nemesis = 37,
    /// Your leader's guards.
    Guardian = 38,
    /// Demand payment, complain about shoplifters.
    Sell = 39,
    /// Do a consultation.
    Oracle = 40,
    /// Ask for contribution; do cleansing.
    Priest = 41,
    /// Spellcaster not matching any of the above.
    Spell = 42,
    /// Giants.
    Boast = 43,
    /// Zombies groan.
    Groan = 44,
}

impl MonsterSound {
    /// Every sound, in C value order.
    const ALL: [Self; 45] = [
        Self::Silent,
        Self::Bark,
        Self::Mew,
        Self::Roar,
        Self::Bellow,
        Self::Growl,
        Self::Squeak,
        Self::Squawk,
        Self::Chirp,
        Self::Hiss,
        Self::Buzz,
        Self::Grunt,
        Self::Neigh,
        Self::Moo,
        Self::Wail,
        Self::Gurgle,
        Self::Burble,
        Self::Trumpet,
        Self::Shriek,
        Self::Bones,
        Self::Laugh,
        Self::Mumble,
        Self::Imitate,
        Self::Were,
        Self::Orc,
        Self::Humanoid,
        Self::Arrest,
        Self::Soldier,
        Self::Guard,
        Self::Djinni,
        Self::Nurse,
        Self::Seduce,
        Self::Vampire,
        Self::Bribe,
        Self::Cuss,
        Self::Rider,
        Self::Leader,
        Self::Nemesis,
        Self::Guardian,
        Self::Sell,
        Self::Oracle,
        Self::Priest,
        Self::Spell,
        Self::Boast,
        Self::Groan,
    ];

    /// The sound with C value `value`, if there is one.
    pub fn from_c(value: u8) -> Option<Self> {
        Self::ALL
            .get(usize::from(value))
            .copied()
            .filter(|sound| *sound as u8 == value)
    }
}

bitflags::bitflags! {
    /// How a monster type is generated and whether it can be genocided: the
    /// `G_*` constants in [`ids`] that C keeps in `permonst.geno`, and
    /// `G_IGNORE`, which only `mkclass()`'s caller passes. The low three bits
    /// are no flags but the frequency, which [`GenerationFlags::frequency`]
    /// reads.
    /// C: permonst.geno, G_*
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct GenerationFlags: u16 {
        const _ = !0;
    }
}

impl GenerationFlags {
    /// How often the type is generated at random, 0 to 7.
    pub fn frequency(self) -> u16 {
        self.bits() & ids::G_FREQ
    }
}

bitflags::bitflags! {
    /// A monster type's body and abilities: the `M1_*` constants in [`ids`].
    /// `M1_NOLIMBS` (with `M1_NOHANDS`) and `M1_OMNIVORE` (carnivore and
    /// herbivore) have two bits.
    /// C: permonst.mflags1, M1_*
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct MonsterFlags1: u64 {
        const _ = !0;
    }
}

bitflags::bitflags! {
    /// A monster type's race, rank, gender and behaviour: the `M2_*`
    /// constants in [`ids`]. Warnings against kinds of monsters hold them too.
    /// C: permonst.mflags2, M2_*
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct MonsterFlags2: u64 {
        const _ = !0;
    }
}

bitflags::bitflags! {
    /// More of a monster type's traits: the `M3_*` constants in [`ids`].
    /// `M3_COVETOUS` (also `M3_WANTSALL`) is every `M3_WANTS*` bit, and
    /// `M3_WAITMASK` both waiting bits.
    /// C: permonst.mflags3, M3_*
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct MonsterFlags3: u16 {
        const _ = !0;
    }
}

bitflags::bitflags! {
    /// The slots an object is worn or wielded in, or that give or block a
    /// property: the `W_*` constants in [`crate::tables::ids`]. `W_ARMOR`,
    /// `W_WEAPONS`, `W_RING` and `W_ACCESSORY` have several bits. C stores
    /// other values in the same words, which are kept: `I_SPECIAL` and
    /// `FROMOUTSIDE` ([`WornSlots::SPECIAL`], [`WornSlots::FROM_OUTSIDE`]),
    /// a migrating object's destination (`MIGR_*`, read with `bits()`), and
    /// whatever a damaged save holds.
    /// C: owornmask, misc_worn_check, prop.extrinsic/blocked, takeoff.mask/what, W_*
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct WornSlots: i64 {
        const _ = !0;
    }
}

impl WornSlots {
    /// C's intrinsic `I_SPECIAL` bit, which worn words borrow for a state
    /// with no slot: a monster to look over its gear next turn, dragon
    /// scales that are the hero's skin, a take-off being cancelled,
    /// levitation or flight blocked by being trapped, monster detection
    /// while it is shown.
    /// C: I_SPECIAL
    pub const SPECIAL: Self = Self::from_bits_retain(ids::I_SPECIAL);
    /// C's intrinsic `FROMOUTSIDE` bit in `blocked`: blocked by where the
    /// hero is (in rock or water, on a steed), not by an object.
    /// C: FROMOUTSIDE
    pub const FROM_OUTSIDE: Self = Self::from_bits_retain(ids::FROMOUTSIDE);
}

/// A skill: the `P_*` constants in [`crate::tables::ids`], from `P_NONE`
/// (0) to `P_RIDING`, ordered as C compares them with the last weapon and
/// spell skills. Object types hold it in their `subtype` as an `i8`,
/// negated for ammunition and missiles, and the record of advances as an
/// `i16`.
/// C: enum p_skills
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SkillKind(pub i8);

impl SkillKind {
    /// The skill's entry in `Skills` and the tables indexed by skill.
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

bitflags::bitflags! {
    /// What a monster is up to: the `STRAT_*` constants in
    /// [`crate::tables::ids`]. `STRAT_WAITMASK` is both waiting bits and
    /// `STRAT_STRATMASK` the four strategies; the low byte (`STRAT_GOAL`)
    /// holds the `M3_WANTS*` bit of what a covetous monster is after. Saved;
    /// a save can hold other bits, which are kept.
    /// C: mstrategy, STRAT_*
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct MonsterStrategy: u64 {
        const _ = !0;
    }
}

bitflags::bitflags! {
    /// How to make a monster and where it may stand: the flags of
    /// `Game::make_monster` (`MM_*`,
    /// `NO_MINVENT`) and of `good_position()` (`GP_*`), which share one word.
    /// The flags are the constants in [`crate::tables::ids`].
    /// C: mmflags_nht
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct MonsterCreationFlags: u32 {
        const _ = !0;
    }
}

bitflags::bitflags! {
    /// What has become of a monster type: the `G_KNOWN`, `G_GENOD`,
    /// `G_EXTINCT` and `G_GONE` constants in [`crate::tables::ids`],
    /// `STATUS_NO_CORPSE` and `MV_KNOWS_EGG`. Saved; a save can hold other
    /// bits, which are kept.
    /// C: mvitals.mvflags
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct SpeciesStatus: u8 {
        const _ = !0;
    }
}

/// One monster type: an entry of C `mons[]` as `monst_globals_init()` sets
/// it. The original C type is `struct permonst`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MonsterType {
    /// C `pmnames`: the male, female and neuter names, where they exist.
    pub names: [Option<&'static str>; 3],
    /// C `pmidx`: the index in `mons[]` (`enum monnums`).
    pub index: i32,
    /// C `mlet`: the monster class symbol.
    pub symbol: i8,
    /// C `mlevel`: the base level.
    pub level: i8,
    /// C `mmove`: the speed.
    pub speed: i8,
    /// The base armor class.
    /// C: ac
    pub armor_class: i8,
    /// The base magic resistance.
    /// C: mr
    pub magic_resistance: i8,
    /// C `maligntyp`: the alignment.
    pub alignment: i8,
    /// C: geno
    pub generation_flags: GenerationFlags,
    /// C `mattk`.
    pub attacks: [Attack; 6],
    /// C `cwt`: the corpse weight.
    pub corpse_weight: u32,
    /// C `cnutrit`: the corpse nutrition.
    pub corpse_nutrition: u16,
    /// C `msound`.
    pub sound: MonsterSound,
    /// C `msize` (`MZ_*`).
    pub size: u8,
    /// C `mresists` (`MR_*`).
    pub resists: u8,
    /// C `mconveys`: the resistances conveyed by eating the corpse.
    pub conveys: u8,
    /// C `mflags1`; C `unsigned long`, 64-bit on every lane.
    pub flags1: MonsterFlags1,
    /// C `mflags2`.
    pub flags2: MonsterFlags2,
    /// C `mflags3`.
    pub flags3: MonsterFlags3,
    /// C `difficulty`.
    pub difficulty: u8,
    /// C `mcolor`.
    pub color: u8,
}

/// A name with an optional female form; the original C type is
/// `struct RoleName`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RoleName {
    /// C `m`: the name for a male character.
    pub male: Option<&'static str>,
    /// C `f`: the name for a female character, if different.
    pub female: Option<&'static str>,
}

/// Hit point or energy advancement; the original C type is
/// `struct RoleAdvance`. Each pair is a fixed amount and a random amount.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RoleAdvance {
    /// C `infix`, `inrnd`: at character creation.
    /// C: infix
    pub initial_fixed: i16,
    /// C: inrnd
    pub initial_random: i16,
    /// C `lofix`, `lornd`: per level below the role's `cutoff_level`.
    /// C: lofix
    pub low_fixed: i16,
    /// C: lornd
    pub low_random: i16,
    /// C `hifix`, `hirnd`: per level from `cutoff_level` on.
    /// C: hifix
    pub high_fixed: i16,
    /// C: hirnd
    pub high_random: i16,
}

/// A role (class); an entry of C `roles[]`, the original C type
/// `struct Role`. The last entry is C's empty terminator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Role {
    pub name: RoleName,
    /// Titles for each band of experience levels.
    pub rank: [RoleName; 9],
    /// C `lgod`, `ngod`, `cgod`: the lawful, neutral and chaotic gods.
    /// C: lgod
    pub lawful_god: Option<&'static str>,
    /// C: ngod
    pub neutral_god: Option<&'static str>,
    /// C: cgod
    pub chaotic_god: Option<&'static str>,
    /// C: filecode
    pub file_code: Option<&'static str>,
    /// The quest leader's home.
    /// C: homebase
    pub home_base: Option<&'static str>,
    /// The quest's intermediate goal.
    /// C: intermed
    pub intermediate_goal: Option<&'static str>,
    /// C `mnum`, `petnum`, `ldrnum`, `guardnum`, `neminum`, `enemy1num`,
    /// `enemy2num`: monster indices (`PM_*`), with `None` for C's `NON_PM`
    /// where C only asks whether there is one.
    /// C: mnum
    pub species: Species,
    /// C: petnum
    pub pet_species: Option<Species>,
    /// C: ldrnum
    pub leader_species: Species,
    /// C: guardnum
    pub guard_species: Species,
    /// C: neminum
    pub nemesis_species: Species,
    /// C: enemy1num
    pub enemy1_species: Option<Species>,
    /// C: enemy2num
    pub enemy2_species: Option<Species>,
    /// C `enemy1sym`, `enemy2sym`: quest enemy classes (`S_*`).
    /// C: enemy1sym
    pub enemy1_class: i8,
    /// C: enemy2sym
    pub enemy2_class: i8,
    /// The quest artifact.
    /// C: questarti
    pub quest_artifact: ArtifactNumber,
    /// C `allow`: the allowed races, genders and alignments (`ROLE_*`).
    pub allow: i16,
    /// C: attrbase
    pub attribute_base: [i16; 6],
    /// C: attrdist
    pub attribute_distribution: [i16; 6],
    /// C: hpadv
    pub hit_point_advance: RoleAdvance,
    /// C: enadv
    pub energy_advance: RoleAdvance,
    /// C: xlev
    pub cutoff_level: i16,
    /// C: initrecord
    pub initial_alignment_record: i16,
    /// C: spelbase
    pub spell_base: i32,
    /// C: spelheal
    pub spell_heal: i32,
    /// C: spelshld
    pub spell_shield: i32,
    /// C: spelarmr
    pub spell_armor: i32,
    /// C: spelstat
    pub spell_attribute: i32,
    /// C: spelspec
    pub special_spell: i32,
    /// C: spelsbon
    pub special_spell_bonus: i32,
}

/// A race; an entry of C `races[]`, the original C type `struct Race`. The
/// last entry is C's empty terminator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Race {
    pub noun: Option<&'static str>,
    /// C: adj
    pub adjective: Option<&'static str>,
    /// The collective noun.
    /// C: coll
    pub collective: Option<&'static str>,
    /// C: filecode
    pub file_code: Option<&'static str>,
    pub individual: RoleName,
    /// C: mnum
    pub species: Species,
    /// `None` for C's `NON_PM`.
    /// C: mummynum
    pub mummy_species: Option<Species>,
    /// `None` for C's `NON_PM`.
    /// C: zombienum
    pub zombie_species: Option<Species>,
    pub allow: i16,
    /// C: selfmask
    pub self_mask: i16,
    /// C: lovemask
    pub love_mask: i16,
    /// C: hatemask
    pub hate_mask: i16,
    /// C: attrmin
    pub attribute_min: [i16; 6],
    /// C: attrmax
    pub attribute_max: [i16; 6],
    /// C: hpadv
    pub hit_point_advance: RoleAdvance,
    /// C: enadv
    pub energy_advance: RoleAdvance,
}

/// A gender; an entry of C `genders[]`, the original C type
/// `struct Gender`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Gender {
    /// C: adj
    pub adjective: Option<&'static str>,
    pub he: Option<&'static str>,
    pub him: Option<&'static str>,
    pub his: Option<&'static str>,
    /// C: filecode
    pub file_code: Option<&'static str>,
    pub allow: i16,
}

/// An alignment; an entry of C `aligns[]`, the original C type
/// `struct Align`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AlignmentChoice {
    pub noun: Option<&'static str>,
    /// C: adj
    pub adjective: Option<&'static str>,
    /// C: filecode
    pub file_code: Option<&'static str>,
    pub allow: i16,
    /// C `value`: the `A_*` alignment value.
    pub value: i8,
}

/// An artifact by its entry in [`ARTIFACTS`], from 1 (the `ART_*`
/// constants in [`ids`]); 0 is no artifact. Ordered, as C compares the
/// quest artifacts with `ART_ORB_OF_DETECTION`, the first of them.
/// C: enum artifacts_nums
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ArtifactNumber(pub i16);

bitflags::bitflags! {
    /// What an artifact does when wielded or worn, or when carried: the
    /// `SPFX_*` constants in [`ids`]. `SPFX_DBONUS` has several bits, which
    /// say what [`Artifact::target`] holds.
    /// C: spfx, SPFX_*
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct ArtifactEffects: u64 {
        const _ = !0;
    }
}

/// An artifact as compiled in C `artilist[]`; the original C type is
/// `struct artifact`. Entry 0 and the last entry are C's dummy entries.
/// `init_artifacts()` changes a few entries for each game.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Artifact {
    /// C: otyp
    pub object_type: ObjectTypeId,
    pub name: Option<&'static str>,
    /// C `spfx`, `cspfx`: special effects when wielded or worn, and when
    /// carried (`SPFX_*`); C `unsigned long`, 64-bit on every lane.
    /// C: spfx
    pub special_effects: ArtifactEffects,
    /// C: cspfx
    pub carried_special_effects: ArtifactEffects,
    /// The monster type, class or flag it targets.
    /// C: mtype
    pub target: u64,
    /// C `attk`, `defn`, `cary`: attack, defense when wielded, defense when
    /// carried.
    /// C: attk
    pub attack: Attack,
    /// C: defn
    pub defense: Attack,
    /// C: cary
    pub carried_defense: Attack,
    /// C: inv_prop
    pub invoke_property: u8,
    pub alignment: i8,
    /// The role it is for, `None` for C's `NON_PM`.
    pub role: Option<Species>,
    /// The race it is for, `None` for C's `NON_PM`.
    pub race: Option<Species>,
    /// C: gen_spe
    pub generation_bonus: i8,
    pub gift_value: u8,
    /// C `long`, 64-bit on every lane.
    pub cost: i64,
    /// C: acolor
    pub color: i8,
}

/// A class symbol; the original C type is `struct class_sym`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClassSymbol {
    /// C: sym
    pub symbol: i8,
    pub name: Option<&'static str>,
    /// C: explain
    pub explanation: Option<&'static str>,
}

/// A map symbol; the original C type is `struct symdef`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SymbolDef {
    /// C: sym
    pub symbol: u8,
    pub explanation: Option<&'static str>,
    pub color: u8,
}

/// A symbol name that symbol files may set; the original C type is
/// `struct symparse`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SymbolParse {
    /// C `range` (`enum symparse_range`).
    pub range: i32,
    /// C: idx
    pub index: i32,
    pub name: Option<&'static str>,
}

/// One kind of item a shop stocks, with its chance in percent; the
/// original C type is `struct itp`. A nonnegative `item_type` is an object
/// class, a negative one a specific object type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ShopItemProb {
    /// C: iprob
    pub probability: i32,
    /// C: itype
    pub item_type: i32,
}

/// A command, with its default key; an entry of C `extcmdlist[]`, whose
/// original C type is `struct ext_func_tab`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Command {
    /// C `key`: the key bound to it by default, or 0.
    pub key: u8,
    /// C `ef_txt`: the command's name.
    pub name: &'static str,
    /// What the command does, for the help commands; internal commands have
    /// none.
    /// C: ef_desc
    pub description: Option<&'static str>,
    /// C `ef_funct`, as the index of the first command with the same
    /// function: commands that share a function share this.
    /// C: func
    pub function: u16,
    /// C `flags` (`IFBURIED`, `INTERNALCMD`, ...).
    pub flags: u32,
}

/// The names and values of a C enumeration, as `--dumpenums` lists them.
/// C: struct de_params
pub struct EnumerationNames {
    pub title: &'static str,
    /// The values are characters.
    /// C: dumpflgs
    pub as_characters: bool,
    /// Each entry's name, value and comment.
    /// C: struct enum_dump
    pub entries: &'static [(&'static str, i32, Option<&'static str>)],
}

/// The name of each monster type in glyph names: `giant_ant`, in capitals.
pub fn monster_identifier(species: usize) -> &'static str {
    let (name, _, _) = ENUM_NAMES[0].entries[species];
    name.strip_prefix("PM_").unwrap_or(name)
}

/// A shop type; the original C type is `struct shclass`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ShopClass {
    pub name: &'static str,
    /// A simpler name for `#overview`, if it differs.
    pub annotation: Option<&'static str>,
    /// The object class symbol identifying the type.
    /// C: symb
    pub symbol: i8,
    /// The chance of this type in percent.
    /// C: prob
    pub probability: i32,
    /// How objects are placed (`D_SHOP` for all of these).
    /// C: shdist
    pub placement: i8,
    /// C: iprobs
    pub item_probabilities: [ShopItemProb; 9],
    /// The shopkeeper names for this type.
    /// C: shknms
    pub shopkeeper_names: &'static [&'static str],
}

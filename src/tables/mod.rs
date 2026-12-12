//! The engine's constant tables, generated from the compiled C tables
//! ([ADR 0006](../../docs/adr/0006-static-tables.md)). The types are written
//! by hand; the data modules are written by `just gen-tables` and must not be
//! edited.

mod artifacts;
mod commands;
mod glyphs;
/// The C enum and `#define` constants the port names (`PM_*`, object
/// types, `M1_*`, ...), with C's names.
#[rustfmt::skip]
pub mod ids;
mod monsters;
mod objects;
mod roles;
mod shops;
mod symbols;

pub use artifacts::ARTIFACTS;
pub use commands::EXTCMDLIST;
pub use glyphs::GLYPH_TTYCHAR;
pub use monsters::MONSTERS;
pub use objects::OBJECTS;
pub use roles::{ALIGNS, GENDERS, RACES, ROLES};
pub use shops::SHTYPES;
pub use symbols::{DEF_MONSYMS, DEF_OC_SYMS, DEF_R_OC_SYMS, DEF_WARNSYMS, DEFSYMS, LOADSYMS};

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
    /// C `oc_nowish`: cannot be wished for.
    pub nowish: bool,
    /// C `oc_big` (also `oc_bimanual` and `oc_bulky`).
    pub big: bool,
    /// C `oc_tough`: hard gems and rings.
    pub tough: bool,
    /// C `oc_dir`: zap style, or strike modes for weapons.
    pub dir: u8,
    /// C `oc_material` (`enum obj_material_types`).
    pub material: u8,
    /// C `oc_subtyp` (also `oc_skill` and `oc_armcat`).
    pub subtyp: i8,
    /// C `oc_oprop`: the property conveyed.
    pub oprop: u8,
    /// C `oc_class` (`enum objclass_classes`).
    pub class: i8,
    /// C `oc_delay`: delay when using the object.
    pub delay: i8,
    /// C `oc_color`.
    pub color: u8,
    /// C `oc_prob`: generation probability.
    pub prob: i16,
    /// C `oc_weight`.
    pub weight: u32,
    /// C `oc_cost`: base shop price.
    pub cost: i16,
    /// C `oc_wsdam`: maximum damage to small monsters.
    pub wsdam: i8,
    /// C `oc_wldam`: maximum damage to large monsters.
    pub wldam: i8,
    /// C `oc_oc1` (also `oc_hitbon` and `a_ac`).
    pub oc1: i8,
    /// C `oc_oc2` (also `a_can` and `oc_level`).
    pub oc2: i8,
    /// C `oc_nutrition`.
    pub nutrition: u16,
}

/// One attack of a monster type; the original C type is `struct attack`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Attack {
    /// C `aatyp`: the attack type (`AT_*`).
    pub aatyp: u8,
    /// C `adtyp`: the damage type (`AD_*`).
    pub adtyp: u8,
    /// C `damn`: the number of damage dice.
    pub damn: u8,
    /// C `damd`: the sides of each damage die.
    pub damd: u8,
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
    /// C `ac`: the base armor class.
    pub ac: i8,
    /// C `mr`: the base magic resistance.
    pub mr: i8,
    /// C `maligntyp`: the alignment.
    pub alignment: i8,
    /// C `geno`: the creation and genocide flags (`G_*`).
    pub geno: u16,
    /// C `mattk`.
    pub attacks: [Attack; 6],
    /// C `cwt`: the corpse weight.
    pub corpse_weight: u32,
    /// C `cnutrit`: the corpse nutrition.
    pub corpse_nutrition: u16,
    /// C `msound` (`MS_*`).
    pub sound: u8,
    /// C `msize` (`MZ_*`).
    pub size: u8,
    /// C `mresists` (`MR_*`).
    pub resists: u8,
    /// C `mconveys`: the resistances conveyed by eating the corpse.
    pub conveys: u8,
    /// C `mflags1` (`M1_*`); C `unsigned long`, 64-bit on every lane.
    pub flags1: u64,
    /// C `mflags2` (`M2_*`).
    pub flags2: u64,
    /// C `mflags3` (`M3_*`).
    pub flags3: u16,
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
    pub infix: i16,
    pub inrnd: i16,
    /// C `lofix`, `lornd`: per level below the role's `xlev`.
    pub lofix: i16,
    pub lornd: i16,
    /// C `hifix`, `hirnd`: per level from `xlev` on.
    pub hifix: i16,
    pub hirnd: i16,
}

/// A role (class); an entry of C `roles[]`, the original C type
/// `struct Role`. The last entry is C's empty terminator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Role {
    pub name: RoleName,
    /// Titles for each band of experience levels.
    pub rank: [RoleName; 9],
    /// C `lgod`, `ngod`, `cgod`: the lawful, neutral and chaotic gods.
    pub lgod: Option<&'static str>,
    pub ngod: Option<&'static str>,
    pub cgod: Option<&'static str>,
    pub filecode: Option<&'static str>,
    /// The quest leader's home.
    pub homebase: Option<&'static str>,
    /// The quest's intermediate goal.
    pub intermed: Option<&'static str>,
    /// C `mnum`, `petnum`, `ldrnum`, `guardnum`, `neminum`, `enemy1num`,
    /// `enemy2num`: monster indices (`PM_*`, or `NON_PM`).
    pub mnum: i16,
    pub petnum: i16,
    pub ldrnum: i16,
    pub guardnum: i16,
    pub neminum: i16,
    pub enemy1num: i16,
    pub enemy2num: i16,
    /// C `enemy1sym`, `enemy2sym`: quest enemy classes (`S_*`).
    pub enemy1sym: i8,
    pub enemy2sym: i8,
    /// C `questarti`: the quest artifact (`ART_*`).
    pub questarti: i16,
    /// C `allow`: the allowed races, genders and alignments (`ROLE_*`).
    pub allow: i16,
    pub attrbase: [i16; 6],
    pub attrdist: [i16; 6],
    pub hpadv: RoleAdvance,
    pub enadv: RoleAdvance,
    pub xlev: i16,
    pub initrecord: i16,
    pub spelbase: i32,
    pub spelheal: i32,
    pub spelshld: i32,
    pub spelarmr: i32,
    pub spelstat: i32,
    pub spelspec: i32,
    pub spelsbon: i32,
}

/// A race; an entry of C `races[]`, the original C type `struct Race`. The
/// last entry is C's empty terminator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Race {
    pub noun: Option<&'static str>,
    pub adj: Option<&'static str>,
    /// C `coll`: the collective noun.
    pub coll: Option<&'static str>,
    pub filecode: Option<&'static str>,
    pub individual: RoleName,
    pub mnum: i16,
    pub mummynum: i16,
    pub zombienum: i16,
    pub allow: i16,
    pub selfmask: i16,
    pub lovemask: i16,
    pub hatemask: i16,
    pub attrmin: [i16; 6],
    pub attrmax: [i16; 6],
    pub hpadv: RoleAdvance,
    pub enadv: RoleAdvance,
}

/// A gender; an entry of C `genders[]`, the original C type
/// `struct Gender`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Gender {
    pub adj: Option<&'static str>,
    pub he: Option<&'static str>,
    pub him: Option<&'static str>,
    pub his: Option<&'static str>,
    pub filecode: Option<&'static str>,
    pub allow: i16,
}

/// An alignment; an entry of C `aligns[]`, the original C type
/// `struct Align`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AlignmentChoice {
    pub noun: Option<&'static str>,
    pub adj: Option<&'static str>,
    pub filecode: Option<&'static str>,
    pub allow: i16,
    /// C `value`: the `A_*` alignment value.
    pub value: i8,
}

/// An artifact as compiled in C `artilist[]`; the original C type is
/// `struct artifact`. Entry 0 and the last entry are C's dummy entries.
/// `init_artifacts()` changes a few entries for each game.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Artifact {
    pub otyp: i16,
    pub name: Option<&'static str>,
    /// C `spfx`, `cspfx`: special effects when wielded or worn, and when
    /// carried (`SPFX_*`); C `unsigned long`, 64-bit on every lane.
    pub spfx: u64,
    pub cspfx: u64,
    /// C `mtype`: the monster type, class or flag it targets.
    pub mtype: u64,
    /// C `attk`, `defn`, `cary`: attack, defense when wielded, defense when
    /// carried.
    pub attk: Attack,
    pub defn: Attack,
    pub cary: Attack,
    pub inv_prop: u8,
    pub alignment: i8,
    pub role: i16,
    pub race: i16,
    pub gen_spe: i8,
    pub gift_value: u8,
    /// C `long`, 64-bit on every lane.
    pub cost: i64,
    pub acolor: i8,
}

/// A class symbol; the original C type is `struct class_sym`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClassSymbol {
    pub sym: i8,
    pub name: Option<&'static str>,
    pub explain: Option<&'static str>,
}

/// A map symbol; the original C type is `struct symdef`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SymbolDef {
    pub sym: u8,
    pub explanation: Option<&'static str>,
    pub color: u8,
}

/// A symbol name that symbol files may set; the original C type is
/// `struct symparse`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SymbolParse {
    /// C `range` (`enum symparse_range`).
    pub range: i32,
    pub idx: i32,
    pub name: Option<&'static str>,
}

/// One kind of item a shop stocks, with its chance in percent; the
/// original C type is `struct itp`. A nonnegative `itype` is an object
/// class, a negative one a specific object type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ShopItemProb {
    pub iprob: i32,
    pub itype: i32,
}

/// A command, with its default key; an entry of C `extcmdlist[]`, whose
/// original C type is `struct ext_func_tab`. The descriptions are left
/// out until the help commands need them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Command {
    /// C `key`: the key bound to it by default, or 0.
    pub key: u8,
    /// C `ef_txt`: the command's name.
    pub name: &'static str,
    /// C `ef_funct`, as the index of the first command with the same
    /// function: commands that share a function share this.
    pub func: u16,
    /// C `flags` (`IFBURIED`, `INTERNALCMD`, ...).
    pub flags: u32,
}

/// A shop type; the original C type is `struct shclass`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ShopClass {
    pub name: &'static str,
    /// A simpler name for `#overview`, if it differs.
    pub annotation: Option<&'static str>,
    /// The object class symbol identifying the type.
    pub symb: i8,
    /// The chance of this type in percent.
    pub prob: i32,
    /// C `shdist`: how objects are placed (`D_SHOP` for all of these).
    pub shdist: i8,
    pub iprobs: [ShopItemProb; 9],
    /// The shopkeeper names for this type.
    pub shknms: &'static [&'static str],
}

//! The engine's constant tables, generated from the compiled C tables
//! ([ADR 0006](../../docs/adr/0006-static-tables.md)). The types are written
//! by hand; the data modules are written by `just gen-tables` and must not be
//! edited.

mod monsters;
mod objects;

pub use monsters::MONSTERS;
pub use objects::OBJECTS;

/// One object type's compiled-in properties: an entry of C `objects[]` as
/// `objects_globals_init()` sets it, with its names from `obj_descr[]`. The
/// original C type is `struct objclass`.
///
/// The fields that C changes during a game (`oc_name_idx`, `oc_descr_idx`,
/// `oc_uname`, `oc_encountered` and the shop price observations) hold the
/// same initial values in every entry and are not part of the table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObjectClass {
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

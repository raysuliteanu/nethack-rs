//! Reads the compiled C tables as Rust values ([ADR 0006]): `just gen-tables`
//! writes them out as the port's table modules, and the table tests compare
//! the port's tables with them.
//!
//! [ADR 0006]: ../../../docs/adr/0006-static-tables.md

use std::ffi::{CStr, c_char};

use nethack_data::tables::{
    AlignmentChoice, Artifact, ArtifactEffects, ArtifactNumber, Attack, AttackKind, ClassSymbol,
    Command, DamageType, Gender, GenerationFlags, MonsterFlags1, MonsterFlags2, MonsterFlags3,
    MonsterSound, MonsterType, ObjectType, ObjectTypeId, Race, Role, RoleAdvance, RoleName,
    ShopClass, ShopItemProb, Species, SymbolDef, SymbolParse,
};
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;

// Tables that no header declares, or declares without a size.
unsafe extern "C" {
    // Added by oracle/patches/0004-oracle-artifact-table.patch.
    fn nhrs_artilist(count: *mut std::ffi::c_int) -> *const c::artifact;
    fn nhrs_artiexist() -> *const c::arti_info;
    fn nhrs_artidisco() -> *const c::xint16;
    static loadsyms: [c::symparse; 0];
    static def_r_oc_syms: [c::uchar; c::objclass_classes_MAXOCLASSES as usize];
}

/// `count` entries of a C array declared with no size.
fn c_array<T>(first: *const T, count: usize) -> &'static [T] {
    // SAFETY: each caller passes an array that C defines with `count`
    // initialized entries and never frees.
    unsafe { std::slice::from_raw_parts(first, count) }
}

/// Claims the C engine and fills its tables as C startup does, with the
/// global-state steps of `early_init()` and nothing after them, so the
/// tables hold their compiled values (`init_objects()` would shuffle them).
pub fn load_compiled_tables() {
    c::claim_process();
    // SAFETY: the engine was just claimed, so nothing else uses the globals.
    unsafe {
        c::decl_globals_init();
        c::objects_globals_init();
        c::monst_globals_init();
    }
}

/// A C `char` as the port stores it. `char` is signed on macOS arm64 and
/// unsigned on Linux arm64, so the cast is a no-op on one lane only.
#[allow(clippy::unnecessary_cast)]
pub(crate) fn c_char_value(value: c_char) -> i8 {
    value as i8
}

/// A C `char` holding a byte, such as a room number, as the port stores it
/// (see `c_char_value()`).
#[allow(clippy::unnecessary_cast)]
pub(crate) fn c_char_byte(value: c_char) -> u8 {
    value as u8
}

fn c_string(text: *const c_char) -> Option<&'static str> {
    // SAFETY: the C tables point at string literals or are null.
    (!text.is_null()).then(|| {
        unsafe { CStr::from_ptr(text) }
            .to_str()
            .expect("C table strings are UTF-8")
    })
}

/// C `objects[]` with names from `obj_descr[]`, after
/// [`load_compiled_tables`].
pub fn c_objects() -> Vec<ObjectType> {
    // SAFETY: the tables are initialized and not written after that.
    let (objects, descriptions) =
        unsafe { (&*(&raw const g::objects), &*(&raw const g::obj_descr)) };
    assert_eq!(objects.len(), descriptions.len());
    objects
        .iter()
        .zip(descriptions)
        .map(|(o, d)| {
            // The per-game fields that ObjectType leaves out hold their
            // OBJECT() initial values: no user name, not encountered, and
            // price observations empty (minimums at ULONG_MAX, or 0 in the
            // zeroed sentinel entry).
            assert!(o.oc_uname.is_null() && o.oc_encountered() == 0);
            for minimum in [o.oc_sell_minseen, o.oc_buy_minseen] {
                assert!(minimum == std::ffi::c_ulong::MAX || minimum == 0);
            }
            assert!(o.oc_sell_maxseen == 0 && o.oc_buy_maxseen == 0);
            ObjectType {
                name: c_string(d.oc_name),
                description: c_string(d.oc_descr),
                name_known: o.oc_name_known() != 0,
                merge: o.oc_merge() != 0,
                uses_known: o.oc_uses_known() != 0,
                magic: o.oc_magic() != 0,
                charged: o.oc_charged() != 0,
                unique: o.oc_unique() != 0,
                no_wish: o.oc_nowish() != 0,
                big: o.oc_big() != 0,
                tough: o.oc_tough() != 0,
                direction: o.oc_dir() as u8,
                material: o.oc_material() as u8,
                subtype: o.oc_subtyp,
                property: o.oc_oprop,
                class: c_char_value(o.oc_class),
                delay: o.oc_delay,
                color: o.oc_color,
                probability: o.oc_prob,
                weight: o.oc_weight,
                cost: o.oc_cost,
                small_damage: o.oc_wsdam,
                large_damage: o.oc_wldam,
                extra1: o.oc_oc1,
                extra2: o.oc_oc2,
                nutrition: o.oc_nutrition,
            }
        })
        .collect()
}

/// C `mons[]`, after [`load_compiled_tables`].
pub fn c_monsters() -> Vec<MonsterType> {
    // SAFETY: the table is initialized and not written after that.
    let monsters = unsafe { &*(&raw const g::mons) };
    monsters
        .iter()
        .map(|m| MonsterType {
            names: m.pmnames.map(c_string),
            index: m.pmidx,
            symbol: c_char_value(m.mlet),
            level: m.mlevel,
            speed: m.mmove,
            armor_class: m.ac,
            magic_resistance: m.mr,
            alignment: m.maligntyp,
            generation_flags: GenerationFlags::from_bits_retain(m.geno),
            attacks: m.mattk.each_ref().map(attack),
            corpse_weight: m.cwt,
            corpse_nutrition: m.cnutrit,
            sound: monster_sound(m.msound),
            size: m.msize,
            resists: m.mresists,
            conveys: m.mconveys,
            flags1: MonsterFlags1::from_bits_retain(m.mflags1),
            flags2: MonsterFlags2::from_bits_retain(m.mflags2),
            flags3: MonsterFlags3::from_bits_retain(m.mflags3),
            difficulty: m.difficulty,
            color: m.mcolor,
        })
        .collect()
}

fn attack(a: &c::attack) -> Attack {
    Attack {
        kind: AttackKind(a.aatyp),
        damage_type: DamageType(a.adtyp),
        dice_count: a.damn,
        dice_sides: a.damd,
    }
}

fn role_name(name: &c::RoleName) -> RoleName {
    RoleName {
        male: c_string(name.m),
        female: c_string(name.f),
    }
}

fn advance(a: &c::RoleAdvance) -> RoleAdvance {
    RoleAdvance {
        initial_fixed: a.infix,
        initial_random: a.inrnd,
        low_fixed: a.lofix,
        low_random: a.lornd,
        high_fixed: a.hifix,
        high_random: a.hirnd,
    }
}

/// C `roles[]`: `NUM_ROLES` roles and the empty terminator.
pub fn c_roles() -> Vec<Role> {
    // role.c defines roles[NUM_ROLES + 1].
    let roles = c_array(
        (&raw const g::roles).cast::<c::Role>(),
        g::NUM_ROLES as usize + 1,
    );
    roles.iter().map(c_role).collect()
}

/// C `races[]`: `NUM_RACES` races and the empty terminator.
pub fn c_races() -> Vec<Race> {
    // role.c defines races[NUM_RACES + 1].
    let races = c_array(
        (&raw const g::races).cast::<c::Race>(),
        g::NUM_RACES as usize + 1,
    );
    races.iter().map(c_race).collect()
}

/// A C `struct Role`, such as `gu.urole`, as a Rust [`Role`].
pub fn c_role(r: &c::Role) -> Role {
    Role {
        name: role_name(&r.name),
        rank: r.rank.each_ref().map(role_name),
        lawful_god: c_string(r.lgod),
        neutral_god: c_string(r.ngod),
        chaotic_god: c_string(r.cgod),
        file_code: c_string(r.filecode),
        home_base: c_string(r.homebase),
        intermediate_goal: c_string(r.intermed),
        species: Species(r.mnum),
        pet_species: Species(r.petnum).known(),
        leader_species: Species(r.ldrnum),
        guard_species: Species(r.guardnum),
        nemesis_species: Species(r.neminum),
        enemy1_species: Species(r.enemy1num).known(),
        enemy2_species: Species(r.enemy2num).known(),
        enemy1_class: c_char_value(r.enemy1sym),
        enemy2_class: c_char_value(r.enemy2sym),
        quest_artifact: ArtifactNumber(r.questarti),
        allow: r.allow,
        attribute_base: r.attrbase,
        attribute_distribution: r.attrdist,
        hit_point_advance: advance(&r.hpadv),
        energy_advance: advance(&r.enadv),
        cutoff_level: r.xlev,
        initial_alignment_record: r.initrecord,
        spell_base: r.spelbase,
        spell_heal: r.spelheal,
        spell_shield: r.spelshld,
        spell_armor: r.spelarmr,
        spell_attribute: r.spelstat,
        special_spell: r.spelspec,
        special_spell_bonus: r.spelsbon,
    }
}

/// A C `struct Race`, such as `gu.urace`, as a Rust [`Race`].
pub fn c_race(r: &c::Race) -> Race {
    Race {
        noun: c_string(r.noun),
        adjective: c_string(r.adj),
        collective: c_string(r.coll),
        file_code: c_string(r.filecode),
        individual: role_name(&r.individual),
        species: Species(r.mnum),
        mummy_species: Species(r.mummynum).known(),
        zombie_species: Species(r.zombienum).known(),
        allow: r.allow,
        self_mask: r.selfmask,
        love_mask: r.lovemask,
        hate_mask: r.hatemask,
        attribute_min: r.attrmin,
        attribute_max: r.attrmax,
        hit_point_advance: advance(&r.hpadv),
        energy_advance: advance(&r.enadv),
    }
}

/// C `genders[]`: role.c defines four, the last for pronouns only.
pub fn c_genders() -> Vec<Gender> {
    let genders = c_array((&raw const g::genders).cast::<c::Gender>(), 4);
    genders
        .iter()
        .map(|gender| Gender {
            adjective: c_string(gender.adj),
            he: c_string(gender.he),
            him: c_string(gender.him),
            his: c_string(gender.his),
            file_code: c_string(gender.filecode),
            allow: gender.allow,
        })
        .collect()
}

/// C `aligns[]`: role.c defines four, the last unaligned.
pub fn c_aligns() -> Vec<AlignmentChoice> {
    let aligns = c_array((&raw const g::aligns).cast::<c::Align>(), 4);
    aligns
        .iter()
        .map(|align| AlignmentChoice {
            noun: c_string(align.noun),
            adjective: c_string(align.adj),
            file_code: c_string(align.filecode),
            allow: align.allow,
            value: align.value,
        })
        .collect()
}

/// C `artilist[]` as compiled, before `init_artifacts()` changes it.
pub fn c_artifacts() -> Vec<Artifact> {
    let mut count = 0;
    // SAFETY: the accessor returns artilist and its length.
    let artifacts = c_array(unsafe { nhrs_artilist(&mut count) }, count as usize);
    artifacts
        .iter()
        .map(|a| Artifact {
            object_type: ObjectTypeId(a.otyp),
            name: c_string(a.name),
            special_effects: ArtifactEffects::from_bits_retain(a.spfx),
            carried_special_effects: ArtifactEffects::from_bits_retain(a.cspfx),
            target: a.mtype,
            attack: attack(&a.attk),
            defense: attack(&a.defn),
            carried_defense: attack(&a.cary),
            invoke_property: a.inv_prop,
            alignment: a.alignment,
            role: Species(a.role).known(),
            race: Species(a.race).known(),
            generation_bonus: a.gen_spe,
            gift_value: a.gift_value,
            cost: a.cost,
            color: c_char_value(a.acolor),
        })
        .collect()
}

/// C `artidisco[]`: the discovered artifacts, in discovery order.
pub fn c_artidisco() -> Vec<i16> {
    let count = c::misc_arti_nums_NROFARTIFACTS as usize;
    // SAFETY: the accessor returns artidisco, which has NROFARTIFACTS
    // entries.
    c_array(unsafe { nhrs_artidisco() }, count).to_vec()
}

/// C `artiexist[]`, indexed by artifact number.
pub fn c_artiexist() -> Vec<nethack_rs::object::artifact::ArtifactState> {
    let count = c::misc_arti_nums_NROFARTIFACTS as usize + 1;
    // SAFETY: the accessor returns artiexist, which has NROFARTIFACTS + 1
    // entries.
    c_array(unsafe { nhrs_artiexist() }, count)
        .iter()
        .map(|a| nethack_rs::object::artifact::ArtifactState {
            exists: a.exists() != 0,
            found: a.found() != 0,
            gift: a.gift() != 0,
            wish: a.wish() != 0,
            named: a.named() != 0,
            via_dip: a.viadip() != 0,
            level_defined: a.lvldef() != 0,
            bones: a.bones() != 0,
            random: a.rndm() != 0,
        })
        .collect()
}

fn class_symbols(table: &[c::class_sym]) -> Vec<ClassSymbol> {
    table
        .iter()
        .map(|s| ClassSymbol {
            symbol: c_char_value(s.sym),
            name: c_string(s.name),
            explanation: c_string(s.explain),
        })
        .collect()
}

fn symbol_defs(table: &[c::symdef]) -> Vec<SymbolDef> {
    table
        .iter()
        .map(|s| SymbolDef {
            symbol: s.sym,
            explanation: c_string(s.explanation),
            color: s.color,
        })
        .collect()
}

/// C `defsyms[]`.
pub fn c_defsyms() -> Vec<SymbolDef> {
    // SAFETY: a constant table.
    symbol_defs(unsafe { &*(&raw const g::defsyms) })
}

/// C `def_warnsyms[]`.
pub fn c_def_warnsyms() -> Vec<SymbolDef> {
    // SAFETY: a constant table.
    symbol_defs(unsafe { &*(&raw const g::def_warnsyms) })
}

/// C `def_oc_syms[]`.
pub fn c_def_oc_syms() -> Vec<ClassSymbol> {
    // SAFETY: a constant table.
    class_symbols(unsafe { &*(&raw const g::def_oc_syms) })
}

/// C `def_monsyms[]`.
pub fn c_def_monsyms() -> Vec<ClassSymbol> {
    // SAFETY: a constant table.
    class_symbols(unsafe { &*(&raw const g::def_monsyms) })
}

/// C `def_r_oc_syms[]`: the Rogue level's object class symbols.
pub fn c_def_r_oc_syms() -> Vec<u8> {
    // SAFETY: a constant table.
    unsafe { (*(&raw const def_r_oc_syms)).to_vec() }
}

/// C `loadsyms[]`, up to and including its null-named fence post.
pub fn c_loadsyms() -> Vec<SymbolParse> {
    let first = (&raw const loadsyms).cast::<c::symparse>();
    let mut count = 0;
    // SAFETY: the table ends with an entry whose name is null.
    while !unsafe { (*first.add(count)).name }.is_null() {
        count += 1;
    }
    c_array(first, count + 1)
        .iter()
        .map(|s| SymbolParse {
            range: s.range as i32,
            index: s.idx,
            name: c_string(s.name),
        })
        .collect()
}

/// The Rust type of a family of constants in
/// `crates/nethack-data/src/tables/ids.rs`.
enum IdType {
    /// The integer type: `pub const N: i16 = 3;`.
    Integer(&'static str),
    /// A flag set made with `bitflags`, by its path:
    /// `pub const N: T = T::from_bits_retain(3);`.
    FlagSet(&'static str),
    /// A newtype over an integer, by its path: `pub const N: T = T(3);`.
    Newtype(&'static str),
    /// An enum, by its path and the name of its variant with a C value:
    /// `pub const N: T = T::Variant;`.
    Enum(&'static str, fn(&str) -> String),
}
use IdType::*;

/// The constants of typed families that stay integers, with their integer
/// type: counts and C's `-1` wildcards, which are no value of the type.
const UNTYPED_IDS: [(&str, &str); 7] = [
    ("NUMMONS", "i16"),
    ("NUM_OBJECTS", "i16"),
    ("AFTER_LAST_ARTIFACT", "i16"),
    ("P_NUM_SKILLS", "i8"),
    ("AT_ANY", "i32"),
    ("AD_ANY", "i32"),
    ("G_FREQ", "u16"),
];

/// The constants that belong to another type than the rest of their family:
/// the `G_*` bits of a species' status share the prefix with its generation
/// flags.
const RETYPED_IDS: [(&str, IdType); 4] = [
    ("G_KNOWN", FlagSet("crate::tables::SpeciesStatus")),
    ("G_GENOD", FlagSet("crate::tables::SpeciesStatus")),
    ("G_EXTINCT", FlagSet("crate::tables::SpeciesStatus")),
    ("G_GONE", FlagSet("crate::tables::SpeciesStatus")),
];

/// The constants a family's prefix catches that belong to no family here:
/// rm.h's wall bits, which `crate::dungeon::level` defines for the cells.
const FOREIGN_IDS: [&str; 2] = ["W_NONDIGGABLE", "W_NONPASSWALL"];

/// The C constants that `crates/nethack-data/src/tables/ids.rs` defines:
/// `(prefix in the bindings, Rust type, from globals.rs)`. Enum constants
/// appear in the bindings as `<enum>_<NAME>` and keep only `<NAME>`.
const ID_FAMILIES: [(&str, IdType, bool); 46] = [
    ("monnums_", Newtype("crate::tables::Species"), false),
    (
        "objects_nums_",
        Newtype("crate::tables::ObjectTypeId"),
        false,
    ),
    ("mon_syms_", Integer("i8"), false),
    (
        "ms_sounds_",
        Enum("crate::tables::MonsterSound", monster_sound_variant),
        false,
    ),
    ("trap_types_", Integer("i32"), false),
    ("m_seen_resistance_", Integer("u64"), false),
    (
        "artifacts_nums_",
        Newtype("crate::tables::ArtifactNumber"),
        false,
    ),
    ("misc_arti_nums_", Integer("i16"), false),
    ("objclass_classes_", Integer("i8"), false),
    ("obj_material_types_", Integer("u8"), false),
    ("p_skills_", Newtype("crate::tables::SkillKind"), false),
    ("obj_armor_types_", Integer("i8"), false),
    ("prop_types_", Integer("u8"), false),
    ("cmap_symbols_", Integer("u32"), false),
    ("roomtype_types_", Integer("i32"), false),
    ("M1_", FlagSet("crate::tables::MonsterFlags1"), true),
    ("M2_", FlagSet("crate::tables::MonsterFlags2"), true),
    ("M3_", FlagSet("crate::tables::MonsterFlags3"), true),
    ("MR_", Integer("u8"), true),
    ("MR2_", Integer("u16"), true),
    ("MZ_", Integer("u8"), true),
    ("AT_", Newtype("crate::tables::AttackKind"), true),
    ("AD_", Newtype("crate::tables::DamageType"), true),
    ("G_", FlagSet("crate::tables::GenerationFlags"), true),
    ("ONAME_", Integer("u32"), true),
    ("SPFX_", FlagSet("crate::tables::ArtifactEffects"), true),
    ("CORPSTAT_", Integer("i8"), true),
    ("MM_", FlagSet("crate::tables::MonsterCreationFlags"), true),
    ("GP_", FlagSet("crate::tables::MonsterCreationFlags"), true),
    (
        "NO_MM_FLAGS",
        FlagSet("crate::tables::MonsterCreationFlags"),
        true,
    ),
    (
        "NO_MINVENT",
        FlagSet("crate::tables::MonsterCreationFlags"),
        true,
    ),
    ("CC_", Integer("u32"), true),
    ("W_", FlagSet("crate::tables::WornSlots"), true),
    ("STRAT_", FlagSet("crate::tables::MonsterStrategy"), true),
    ("attrib_types_", Integer("usize"), false),
    ("hunger_state_types_", Integer("u32"), false),
    ("FROM", Integer("i64"), true),
    ("INTRINSIC", Integer("i64"), true),
    ("MAXULEV", Integer("usize"), true),
    ("skill_levels_", Integer("i8"), false),
    ("I_SPECIAL", Integer("i64"), true),
    ("AC_MAX", Integer("i32"), true),
    ("BOLT_LIM", Integer("i32"), true),
    ("NOINVSYM", Integer("u8"), true),
    ("LOST_", Integer("u8"), true),
    ("glyph_offsets_", Integer("i32"), false),
];

/// Why a family of `ID_FAMILIES` stays plain integers rather than a type,
/// written as a comment above its constants.
const ID_FAMILY_NOTES: [(&str, &str); 4] = [
    (
        "MR_",
        "Plain integers: monsters hold them as u16 and the table as u8, and\n\
         the bits are also made by shifting a property index.",
    ),
    (
        "CORPSTAT_",
        "Plain integers: they end up in an object's `special` (C `spe`), which\n\
         holds other meanings for other classes and must stay i8.",
    ),
    (
        "skill_levels_",
        "Plain integers: skill records hold them as i16 and add to, square and\n\
         compare them.",
    ),
    (
        "glyph_offsets_",
        "Plain integers: glyphs are made and tested by offset arithmetic and\n\
         ranges throughout.",
    ),
];

/// The source of `crates/nethack-data/src/tables/ids.rs`: the C enum and
/// `#define` values the port names, read from the bindings in declaration
/// order.
pub fn ids_source() -> String {
    use std::fmt::Write as _;

    let mut source = String::from(
        "// @generated by `just gen-tables` from the C headers' constants; do not edit.\n\n\
         #![allow(non_upper_case_globals)] // C names, such as S_invisible\n",
    );
    let mut imported = Vec::new();
    let id_types = ID_FAMILIES.iter().map(|family| &family.1);
    for id_type in id_types.chain(RETYPED_IDS.iter().map(|id| &id.1)) {
        if let FlagSet(path) | Newtype(path) | Enum(path, _) = id_type
            && !imported.contains(path)
        {
            writeln!(source, "use {path};").expect("writing to a String");
            imported.push(*path);
        }
    }
    for (prefix, id_type, in_globals) in ID_FAMILIES {
        let text = if in_globals {
            c::GLOBALS_SOURCE
        } else {
            c::BINDINGS_SOURCE
        };
        let mut wrote_family = false;
        for line in text.lines() {
            let Some(rest) = line.trim().strip_prefix("pub const ") else {
                continue;
            };
            let Some((name, value)) = rest.split_once(':') else {
                continue;
            };
            if !name.starts_with(prefix) || FOREIGN_IDS.contains(&name) {
                continue;
            }
            let value = value
                .split_once('=')
                .expect("a constant has a value")
                .1
                .trim()
                .trim_end_matches(';');
            let name = if in_globals {
                name
            } else {
                &name[prefix.len()..]
            };
            if !wrote_family {
                writeln!(source, "\n// {prefix}*").expect("writing to a String");
                if let Some((_, note)) = ID_FAMILY_NOTES.iter().find(|(p, _)| *p == prefix) {
                    for note_line in note.lines() {
                        writeln!(source, "// {note_line}").expect("writing to a String");
                    }
                }
                wrote_family = true;
            }
            let id_type = RETYPED_IDS
                .iter()
                .find(|id| id.0 == name)
                .map_or(&id_type, |id| &id.1);
            let (rust_type, value) = match (UNTYPED_IDS.iter().find(|id| id.0 == name), id_type) {
                (Some((_, integer)), _) | (None, Integer(integer)) => (*integer, value.to_owned()),
                (None, FlagSet(path)) => {
                    let rust_type = type_name(path);
                    (rust_type, format!("{rust_type}::from_bits_retain({value})"))
                }
                (None, Newtype(path)) => {
                    let rust_type = type_name(path);
                    (rust_type, format!("{rust_type}({value})"))
                }
                (None, Enum(path, variant)) => {
                    let rust_type = type_name(path);
                    (rust_type, format!("{rust_type}::{}", variant(value)))
                }
            };
            writeln!(source, "pub const {name}: {rust_type} = {value};")
                .expect("writing to a String");
        }
        assert!(wrote_family, "no C constants start with {prefix}");
    }
    source
}

/// The name of the [`MonsterSound`] variant with C value `value`.
fn monster_sound_variant(value: &str) -> String {
    let value = value.parse().expect("a C sound is a u8");
    format!("{:?}", monster_sound(value))
}

/// The [`MonsterSound`] with C value `value`.
fn monster_sound(value: u8) -> MonsterSound {
    MonsterSound::from_c(value).unwrap_or_else(|| panic!("unknown C msound {value}"))
}

/// The last segment of a type's path.
fn type_name(path: &str) -> &str {
    path.rsplit("::").next().expect("a path has a segment")
}

/// A [`ShopClass`] that prints as the Rust expression for it, with its
/// name list as a slice reference.
pub struct ShopClassSource(pub ShopClass);

impl std::fmt::Debug for ShopClassSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = &self.0;
        write!(
            f,
            "ShopClass {{ name: {:?}, annotation: {:?}, symbol: {:?}, probability: {:?}, placement: {:?}, \
             item_probabilities: {:?}, shopkeeper_names: &{:?} }}",
            s.name,
            s.annotation,
            s.symbol,
            s.probability,
            s.placement,
            s.item_probabilities,
            s.shopkeeper_names
        )
    }
}

unsafe extern "C" {
    /// C `shtypes[]` (shknam.c), which no header declares.
    static shtypes: [c::shclass; 0];
}

/// C `shtypes[]`, up to its terminating entry with no name.
pub fn c_shtypes() -> Vec<ShopClassSource> {
    let mut out = Vec::new();
    // SAFETY: shtypes ends with an entry whose name is null; each name list
    // ends with a null pointer.
    unsafe {
        let mut shp = (&raw const shtypes).cast::<c::shclass>();
        while !(*shp).name.is_null() {
            let s = &*shp;
            let mut names = Vec::new();
            let mut nlp = s.shknms;
            while !(*nlp).is_null() {
                names.push(c_string(*nlp).expect("not null"));
                nlp = nlp.add(1);
            }
            out.push(ShopClassSource(ShopClass {
                name: c_string(s.name).expect("not null"),
                annotation: c_string(s.annotation),
                symbol: c_char_value(s.symb),
                probability: s.prob,
                placement: s.shdist,
                item_probabilities: s.iprobs.map(|itp| ShopItemProb {
                    probability: itp.iprob,
                    item_type: itp.itype,
                }),
                shopkeeper_names: names.leak(),
            }));
            shp = shp.add(1);
        }
    }
    out
}

/// C `struct ext_func_tab`, which the bindings leave opaque.
#[repr(C)]
struct ExtFuncTab {
    key: u8,
    ef_txt: *const c_char,
    ef_desc: *const c_char,
    ef_funct: Option<unsafe extern "C" fn() -> std::ffi::c_int>,
    flags: std::ffi::c_uint,
    f_text: *const c_char,
}

unsafe extern "C" {
    /// C `extcmdlist[]` (cmd.c), declared without a size.
    static extcmdlist: [ExtFuncTab; 0];
}

/// C `extcmdlist[]`, up to its terminating entry with no name, with each
/// function as the index of its first command.
pub fn c_extcmdlist() -> Vec<Command> {
    let mut out = Vec::new();
    let mut funcs: Vec<usize> = Vec::new();
    // SAFETY: extcmdlist ends with an entry whose name is null.
    unsafe {
        let mut e = (&raw const extcmdlist).cast::<ExtFuncTab>();
        while !(*e).ef_txt.is_null() {
            let x = &*e;
            let f = x.ef_funct.map_or(0, |f| f as usize);
            funcs.push(f);
            out.push(Command {
                key: x.key,
                name: c_string(x.ef_txt).expect("not null"),
                description: c_string(x.ef_desc),
                function: funcs.iter().position(|&g| g == f).expect("just pushed") as u16,
                flags: x.flags,
            });
            e = e.add(1);
        }
    }
    out
}

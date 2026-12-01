//! Reads the compiled C tables as Rust values ([ADR 0006]): `just gen-tables`
//! writes them out as the port's table modules, and the table tests compare
//! the port's tables with them.
//!
//! [ADR 0006]: ../../../docs/adr/0006-static-tables.md

use std::ffi::{CStr, c_char};

use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_rs::tables::{Attack, MonsterType, ObjectClass};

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
fn c_char_value(value: c_char) -> i8 {
    value as i8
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
pub fn c_objects() -> Vec<ObjectClass> {
    // SAFETY: the tables are initialized and not written after that.
    let (objects, descriptions) =
        unsafe { (&*(&raw const g::objects), &*(&raw const g::obj_descr)) };
    assert_eq!(objects.len(), descriptions.len());
    objects
        .iter()
        .zip(descriptions)
        .map(|(o, d)| {
            // The per-game fields that ObjectClass leaves out hold their
            // OBJECT() initial values: no user name, not encountered, and
            // price observations empty (minimums at ULONG_MAX, or 0 in the
            // zeroed sentinel entry).
            assert!(o.oc_uname.is_null() && o.oc_encountered() == 0);
            for minimum in [o.oc_sell_minseen, o.oc_buy_minseen] {
                assert!(minimum == std::ffi::c_ulong::MAX || minimum == 0);
            }
            assert!(o.oc_sell_maxseen == 0 && o.oc_buy_maxseen == 0);
            ObjectClass {
                name: c_string(d.oc_name),
                description: c_string(d.oc_descr),
                name_known: o.oc_name_known() != 0,
                merge: o.oc_merge() != 0,
                uses_known: o.oc_uses_known() != 0,
                magic: o.oc_magic() != 0,
                charged: o.oc_charged() != 0,
                unique: o.oc_unique() != 0,
                nowish: o.oc_nowish() != 0,
                big: o.oc_big() != 0,
                tough: o.oc_tough() != 0,
                dir: o.oc_dir() as u8,
                material: o.oc_material() as u8,
                subtyp: o.oc_subtyp,
                oprop: o.oc_oprop,
                class: c_char_value(o.oc_class),
                delay: o.oc_delay,
                color: o.oc_color,
                prob: o.oc_prob,
                weight: o.oc_weight,
                cost: o.oc_cost,
                wsdam: o.oc_wsdam,
                wldam: o.oc_wldam,
                oc1: o.oc_oc1,
                oc2: o.oc_oc2,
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
            ac: m.ac,
            mr: m.mr,
            alignment: m.maligntyp,
            geno: m.geno,
            attacks: m.mattk.map(|a| Attack {
                aatyp: a.aatyp,
                adtyp: a.adtyp,
                damn: a.damn,
                damd: a.damd,
            }),
            corpse_weight: m.cwt,
            corpse_nutrition: m.cnutrit,
            sound: m.msound,
            size: m.msize,
            resists: m.mresists,
            conveys: m.mconveys,
            flags1: m.mflags1,
            flags2: m.mflags2,
            flags3: m.mflags3,
            difficulty: m.difficulty,
            color: m.mcolor,
        })
        .collect()
}

//! The port's static tables match the compiled C tables field by field
//! (ADR 0006). A failure means `crates/nethack-data/src/tables/` is stale
//! or was edited: run `just gen-tables`.

use nethack_data::tables::{
    ALIGNS, ARTIFACTS, DEF_MONSYMS, DEF_OC_SYMS, DEF_R_OC_SYMS, DEF_WARNSYMS, DEFSYMS, GENDERS,
    LOADSYMS, MONSTERS, OBJECTS, RACES, ROLES, SHTYPES,
};
use nethack_oracle::tables::{
    c_aligns, c_artifacts, c_def_monsyms, c_def_oc_syms, c_def_r_oc_syms, c_def_warnsyms,
    c_defsyms, c_genders, c_loadsyms, c_monsters, c_objects, c_races, c_roles, c_shtypes,
    load_compiled_tables,
};

/// Compares one table entry by entry, naming the first entry that differs.
fn assert_same_table<T: PartialEq + std::fmt::Debug>(name: &str, c: &[T], rust: &[T]) {
    assert_eq!(c.len(), rust.len(), "{name}[] length");
    for (index, (c_entry, rust_entry)) in c.iter().zip(rust).enumerate() {
        assert_eq!(c_entry, rust_entry, "{name}[{index}]: C left, Rust right");
    }
}

// One test: the C tables are loaded once per process.
#[test]
fn tables_match_c() {
    load_compiled_tables();
    assert_same_table("objects", &c_objects(), &OBJECTS);
    assert_same_table("mons", &c_monsters(), &MONSTERS);
    assert_same_table("artilist", &c_artifacts(), &ARTIFACTS);
    assert_same_table("roles", &c_roles(), &ROLES);
    assert_same_table("races", &c_races(), &RACES);
    assert_same_table("genders", &c_genders(), &GENDERS);
    assert_same_table("aligns", &c_aligns(), &ALIGNS);
    assert_same_table("defsyms", &c_defsyms(), &DEFSYMS);
    assert_same_table("def_oc_syms", &c_def_oc_syms(), &DEF_OC_SYMS);
    assert_same_table("def_monsyms", &c_def_monsyms(), &DEF_MONSYMS);
    assert_same_table("def_warnsyms", &c_def_warnsyms(), &DEF_WARNSYMS);
    assert_same_table("def_r_oc_syms", &c_def_r_oc_syms(), &DEF_R_OC_SYMS);
    assert_same_table("loadsyms", &c_loadsyms(), &LOADSYMS);
    let shtypes: Vec<_> = c_shtypes().into_iter().map(|source| source.0).collect();
    assert_same_table("shtypes", &shtypes, &SHTYPES);
}

/// `text` without the NetHack notice that `scripts/source-notices.py` adds
/// to a generated file after `gen_tables` writes it.
fn without_notice(text: &str) -> String {
    let Some(start) = text.find("// Part of nethack-rs") else {
        return text.to_owned();
    };
    let end = text[start..]
        .find("\n\n")
        .map_or(text.len(), |end| start + end + 2);
    format!("{}{}", &text[..start], &text[end..])
}

/// `crates/nethack-data/src/tables/ids.rs` holds the constants of the
/// current bindings.
#[test]
fn ids_match_c() {
    assert!(
        without_notice(include_str!("../../nethack-data/src/tables/ids.rs"))
            == nethack_oracle::tables::ids_source(),
        "crates/nethack-data/src/tables/ids.rs is stale: run `just gen-tables`"
    );
}

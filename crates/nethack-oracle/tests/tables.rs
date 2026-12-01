//! The port's static tables match the compiled C tables field by field
//! (ADR 0006). A failure means `src/tables/` is stale or was edited: run
//! `just gen-tables`.

use nethack_oracle::tables::{c_monsters, c_objects, load_compiled_tables};
use nethack_rs::tables::{MONSTERS, OBJECTS};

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
}

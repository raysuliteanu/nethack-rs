# AGENTS.md

Use Rust standard naming conventions in Rust code. If type names differ from the
upstream C code as a result, note the original C type name in a comment for
traceability.

Use `just` and a Justfile for convenient target execution particularly for
non-trivial commands. For example, no need to add a `just run` for `cargo run`
but if there were multiple commands to run in addition to `cargo run` then a
`just` command would be warranted.

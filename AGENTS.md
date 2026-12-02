# AGENTS.md

Use Rust standard naming conventions in Rust code. If type names differ from the
upstream C code as a result, note the original C type name in a comment for
traceability.

Mark every Rust function that ports a C function with a doc line
`/// C: file.c:function()`, one line per C function it covers, so divergences
found by the RNG trace can be traced back. `just port-coverage` checks that
each marker names a real function in the pinned C source and reports
coverage.

Porting work follows `docs/porting-plan.md` and is tracked in
`docs/porting-checklist.md`. Before starting, pick an open item from the
checklist and read its phase in the plan. Mark it in progress, tick it in the
same commit that completes it, and follow the rules at the top of the
checklist. Do not tick an item whose verification has not passed.

When a commit completes a whole phase (ticks its `N.exit` item), also update
the "Porting status" section of `README.md` and check whether
`docs/porting-plan.md`, especially "Where the port stands", needs updating.
Do this for phases only, not for individual items.

When the port turns up a bug in upstream NetHack (code, build, data, or docs
that disagree with the code), add it to `docs/upstream-bugs.md` in the same
change, with its location, a reproduction, and how the port handles it. Port
gameplay bugs faithfully; do not fix them in the Rust code. Where Rust code
reproduces one, add a comment there naming its `UB-NNN` ID and saying that
the behaviour is bug-compatible with C.

Use `just` and a Justfile for convenient target execution particularly for
non-trivial commands. For example, no need to add a `just run` for `cargo run`
but if there were multiple commands to run in addition to `cargo run` then a
`just` command would be warranted.

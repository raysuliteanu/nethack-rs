# 0006. Static tables generated from the compiled C tables

- Status: accepted
- Date: 2026-11-30
- Deciders: project maintainer
- Supersedes: none

## Context

The engine reads large constant tables on almost every path: `objects[]`
(about 450 object types, from the `OBJECT()` X-macros in `objects.h`),
`mons[]` (about 380 monsters, from `monsters.h`), the artifacts in
`artilist.h`, the `role.c` tables (`roles[]`, `races[]`, `genders[]`,
`aligns[]`) and the default symbols in `drawing.c` (`defsyms[]`,
`def_oc_syms[]`, `def_monsyms[]`, `def_warnsyms[]`). Every field must match
C exactly: probabilities, weights and flags decide RNG draws, and the
counts go into the save file header ([compatibility
baseline](../compatibility-baseline.md#save-and-bones-files)). The values
come out of nested macros, so what the C compiler produces is the reference,
not the text of the headers.

The in-process oracle ([ADR 0001](0001-porting-strategy.md)) already links
the pinned engine and reads its globals through bindgen. All the tables
above are exported from `libnh.a` except `artilist[]`, which is `static`.

## Decision

Generate the tables as checked-in Rust source from the compiled C tables.

- A generator in `crates/nethack-oracle` initializes the C tables as
  `early_init()` does, reads them through the bindings, and writes Rust
  source files under `src/` that define them as Rust data with the port's
  own types. `just gen-tables` runs it; the output is formatted and
  committed like any other code.
- An oracle test compares every field of every entry of the Rust tables
  with C, so a table that is stale, hand-edited or wrongly generated fails
  `just oracle-test`.
- `artilist[]` is read through an accessor that an oracle patch adds; the
  shipped build is unaffected.

## Considered options

### A. Generate from the compiled C tables (chosen)

- Pros: values are exactly what C compiles, with no C or macro parser; the
  generated source is reviewable and diffs show what changed; the
  `nethack-rs` crate gains no build-time dependency on the C headers.
- Cons: regenerating needs the oracle build (`just oracle-lib`); the
  generator has to map C values (such as the `M1_*` flag words) to the
  port's types; generated files are large.

### B. Parse the headers at build time

- Pros: always in step with the pinned headers; no generated files in the
  repository.
- Cons: needs a parser for NetHack's X-macros and the macros they expand,
  which can disagree with the C compiler; every build of the shipped crate
  depends on the reference checkout's headers.

### C. Transcribe by hand

- Pros: reads like the C source; no generator to maintain.
- Cons: over 850 entries typed by hand; every upstream change is a manual
  edit. The oracle test would still catch mistakes, but only after they are
  made.

## Consequences

- The tables live in generated modules that carry a header saying not to
  edit them, and how to regenerate them.
- A pin bump of the C source means `just gen-tables` and reviewing the
  diff, which the comparison test enforces.
- Phase 1.3 of the [porting plan](../porting-plan.md) ports the tables in
  this order: `objects[]`, `mons[]`, then the rest.

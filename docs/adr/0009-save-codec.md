# 0009. Saved structs go through one field list that follows C's layout rules

- Status: accepted
- Date: 2026-12-16
- Deciders: project maintainer
- Supersedes: none

## Context

Save, bones and level files must be exchangeable with the pinned C tty build
in both directions ([ADR 0005](0005-platform-lanes.md)). C's `historical`
format is a sequence of `write(&struct, sizeof struct)` calls, so a file
holds each struct's memory image: its fields at their offsets, the padding
between them, and pointers as they were in the process that wrote them.
`norm_ptrs_*()`, which could clear the pointers, does nothing in 5.0.0.
Readers use a few of those pointers only as flags: a non-null `oextra`,
`mextra`, `cobj`, `minvent`, `mw`, `oc_uname` or `next` says that more data
follows.

The port's structs have other names, types and shapes than C's (ids for
pointers, `Option` for flags, `String` for `char` arrays), so their memory
cannot be written as it is.

## Decision

- Every struct that C saves has one function that lists its fields in C's
  order, `SavedLayout::fields()`. The same list writes and reads.
- The list gives each field's C type, not its offset. `LayoutFields` places
  fields by the alignment rules that the C compilers of all three lanes share
  (LP64, natural alignment, `unsigned` bit-fields packed from the low bit).
- Padding and fields the port does not keep are written as zero. A pointer is
  written as 1 or 0, and read as whether it was null. No pointer value from a
  file is ever used as anything else.
- A writer can also record which bytes carry meaning, so that comparisons
  with C files skip padding and pointer values and check all the rest.
- Reading checks everything that the port relies on (enum values, counts,
  lengths) and returns a `SaveError`. C trusts its files.
- Levels the hero has left are kept as level files in this format, not as
  Rust values, so each ordinary replay that returns to a level also tests the
  codec, and list orders that C changes by writing and reading change the
  same way.
- Files are reached through a `Playground`: a directory, or a map in memory
  for tests and replays that need no files.

## Considered options

### A — `repr(C)` structs copied as bytes

Pros: short; the compiler computes the layout.
Cons: needs a second set of structs with `unsafe` transmutes, makes padding
and `bool` values from files undefined behaviour, and Rust has no bit-fields.

### B — Recorded offsets for every field

Pros: explicit.
Cons: several hundred hand-written numbers, stated once for writing and once
for reading. A wrong offset is as easy to write as a right one.

### C — Field lists with computed layout (chosen)

Pros: one list per struct; writing and reading cannot disagree; sizes and
offsets come from the rules and are checked against the C headers.
Cons: a field that is missing from a list moves everything after it, which
only the checks below catch.

## Consequences

- The oracle test `save_layouts` compares each struct's size and each field's
  offset with the C headers' (`bindgen`) on each lane.
- `just save-sweep` plays games in several sessions, in C, in Rust and in
  turns, and compares the traces and the save files' meaningful bytes after
  each session.
- A struct change in a later NetHack version means editing one list.

## Links

- [Porting plan, Phase 10](../porting-plan.md#phase-10-persistence-and-end-of-game)
- [Save and bones files](../compatibility-baseline.md#save-and-bones-files)
- C: `sfstruct.c`, `sfbase.c`, `save.c`, `restore.c`, `version.c`

# 0018. C's integer widths and capacities stay through stage 2

- Status: accepted
- Date: 2026-12-23
- Deciders: project maintainer
- Supersedes: none

## Context

The game's data keeps C's shapes: `i16` coordinates, `i8` skill ids,
`i64` worn masks, fixed capacities (`ROWNO`, `COLNO`, inventory letters).
Stage 1 gave many of these values types, each wrapping the integer its
field already had. With functions freed from C's bodies
([0016](0016-stage-2-frees-structure.md)), the question is whether those
widths should now live only at the save codec, with wider or unsigned
types inside the game.

## Decision

- Stage 2 changes no integer width, signedness or fixed capacity. A type
  keeps the integer its field has, as in stage 1.
- After the structure is done, a width may be revisited one type at a
  time, each with a proof that no arithmetic on it can overflow or wrap
  differently, and its own ADR or Y-statement.

## Considered options

### A. Leave widths as they are in stage 2 (chosen)

- Pros: overflow, wrap-around and comparisons stay exactly C's, including
  the bugs kept from C; stage 2 changes one kind of thing, structure.
- Cons: casts between widths remain (3,512 outside the tables); some types
  are narrower than a Rust reader expects.

### B. C's widths only at the save codec

- Pros: fewer casts; indices could be `usize`.
- Cons: every changed width changes where arithmetic overflows, which is
  behaviour the comparisons check; the proof would be needed for hundreds
  of sites at once, in the same commits that restructure them.

## Consequences

- The rule in `AGENTS.md`, "a type that replaces an integer wraps the same
  integer type", holds for stage 2 unchanged.
- A cast that exists today stays value for value the same when the code
  around it is reshaped.

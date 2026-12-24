# 0016. Stage 2 frees the shape of state and functions, not the order of effects

- Status: accepted
- Date: 2026-12-23
- Deciders: project maintainer
- Supersedes: [0004](0004-game-state-model.md) in part

## Context

[0004](0004-game-state-model.md) made `Game` one value that every ported
function takes as `&mut Game`, so that bodies line up with their C
functions. That served the port: all twelve phases are done and the game
matches C. Stage 1 of the refactoring kept the rule
([summary](../refactoring-stage-1-summary.md)).

Its cost is now measured. 191 of 207 modules are one dependency cycle; 70%
of `Game`'s 4,602 functions reach four or more groups of its fields through
what they call; a unit test of one rule needs a whole game
([stage 2 plan](../refactoring-plan-stage-2.md)).

## Decision

- Stage 2 may change the shape of state: `Game` is taken apart into
  subsystems that own their fields, and a function borrows the subsystems
  it uses.
- Stage 2 may change the shape of functions: a Rust function need not
  follow the body of one C function. Functions may be split, joined,
  return values where C has out-parameters, and use iterators.
- The order of effects stays C's wherever it can be observed: RNG draws,
  messages and display flushes, the order of the object and monster lists,
  and the bytes of save, bones and level files. The game still matches C
  NetHack 5.0.0 draw for draw and byte for byte
  ([0005](0005-platform-lanes.md)), and `just verify` on every lane decides.
- From 0004 these stay: objects and monsters are identified by their C
  ids, references between them are ids, lists are id links walked in C's
  order, and no Rust borrow of game state is live across a call into Lua.
- From 0004 these are superseded: that one `Game` value owns all state
  directly, and that ported functions take `&mut Game`.

## Considered options

### A. Free shape, keep order of effects (chosen)

- Pros: borrows show what a function touches; subsystems can be tested
  alone; crates become possible where the graph has boundaries.
- Cons: bodies no longer read side by side with C, so tracing a divergence
  leans on the `C:` markers ([0017](0017-c-markers-many-to-many.md)); the
  comparisons catch a reordering only on paths a sweep plays.

### B. Keep 0004 whole

- Pros: no risk to compatibility from restructuring; review against C
  stays direct.
- Cons: the cycle and the single borrow stay for good; every new test and
  every later feature pays for them.

### C. Free the order of effects too, within "same outcome"

- Pros: the simplest Rust.
- Cons: "same outcome" cannot be checked: the comparisons are draw for
  draw and byte for byte, and saves must stay exchangeable with C.

## Consequences

- The porting convention that a body follows its C function no longer
  binds refactoring work; the "Refactoring" rules of `AGENTS.md` still do.
- Work proceeds by the phases of the stage 2 plan, each ending with the
  dependency measurements taken again.
- The nightly soak and the fuzzers matter more than before, since they
  play paths the sweeps do not.

## Links

- [refactoring-plan-stage-2.md](../refactoring-plan-stage-2.md)

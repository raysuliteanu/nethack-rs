# 0019. Three crates for the game in stage 2

- Status: accepted
- Date: 2026-12-23
- Deciders: project maintainer
- Supersedes: none

## Context

The game is one crate (the verification code has its own, by
[0013](0013-separate-compatibility-verification.md)). The dependency graph
at the end of stage 1 shows few real boundaries: the generated tables, the
RNG and `support/` would stand alone once five edges are cut; the tty
port (`interface/terminal`) is used through four references, all from
`program/`; everything else is one cycle of 191 modules
([stage 2 plan](../refactoring-plan-stage-2.md)).

## Decision

- Stage 2 splits the game into three crates: the plain data (the tables,
  the RNG, `support/` and the plain types they share); the engine; and the
  tty port with the program.
- No further crate is made until the graph, measured again after `Game`
  has been taken apart (phase C of the plan), shows a boundary for it.
  `persistence/` and `lua/` with `level_generation/` are the candidates
  to look at then.

## Considered options

### A. Three crates now, more when the graph shows them (chosen)

- Pros: each boundary exists in the measurements today or after a small,
  planned change; the engine builds without terminal code; a crate
  boundary keeps the data free of game logic by construction.
- Cons: the engine stays large, so its build time gains little.

### B. One crate

- Pros: nothing to maintain between crates; visibility stays
  `pub(crate)`.
- Cons: nothing stops the tables from depending on the game again, as six
  types made them do in stage 1; the tty port stays compiled into the
  engine.

### C. A crate per directory

- Pros: the tree and the crates would match.
- Cons: thirteen directories are one cycle; crates cannot depend on each
  other in a cycle, so this needs the whole of phase C first and may never
  hold.

## Consequences

- Phase A of the plan moves the six types the tables use below the game
  and makes the data crate; phase D makes the tty port and program crate.
- Items the other crates use become `pub`; phase 3's rule (the narrowest
  visibility that compiles) is applied again per crate.
- The oracle, fuzz and verification crates follow the items they use.
- 2026-12-24: [0022](0022-tty-port-crate.md) narrows the third crate to the
  tty port; the measurements after phase C showed that the engine uses
  most of `program/` itself.

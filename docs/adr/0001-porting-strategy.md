# 0001. Clean-room rewrite verified against an in-process C oracle

- Status: accepted
- Date: 2026-11-29
- Deciders: project maintainer
- Supersedes: none

## Context

The port aims to be a drop-in replacement for NetHack 5.0.0
([0003](0003-compatibility-surfaces.md)). Given the same seed and input, it must
make the same RNG calls in the same order and produce the same state, output
and files as the pinned C build. The engine is about 250,000 lines of C with
heavily shared mutable state, and its behaviour depends on evaluation and
iteration order ([upstream-architecture.md](../upstream-architecture.md) §13).
One extra RNG draw changes everything after it.

So far the port is a bottom-up Rust rewrite: RNG, Lua loading, dungeon
topology, stairs, rooms, corridors. Each piece is checked against C through
the libnh shim driver in a separate process. The
[port review](../port-approach-review.md) §2 asked for this approach to be
chosen deliberately.

## Decision

Continue the clean-room rewrite in idiomatic Rust, kept close enough to the
C to compare function by function. Verify it at two levels:

1. **Process-level oracle** (exists): the pinned engine built as libnh with
   test-only patches (`oracle/patches/`), driven by `oracle/shim_oracle.c`.
   It produces window-port traces, state dumps and an RNG call trace;
   `scripts/compare-rng-trace.py` reports the first draw where C and the
   Rust `GameRng` trace differ.
2. **In-process oracle** (to build): libnh linked into a test-only Rust
   harness, so a test can run a C function and its port from the same state
   and compare the results in memory.

A comparison passes only if both the state and the RNG trace match.

## Considered options

### A. Clean-room, process-level oracle only

- Pros: already in place; no FFI to the engine.
- Cons: comparisons happen only where C writes a dump, often after an RNG
  reset. Each new check needs a new driver mode and dump format, and a state
  diff shows that something differs, not where.

### B. Clean-room plus an in-process C oracle (chosen)

- Pros: idiomatic Rust design with FFI confined to tests; function-level
  differential tests; reuses the libnh build.
- Cons: C globals exist once per process, so tests that drive C must run
  serially or in a fresh process; bindings for the C structs that tests set
  up must be maintained.

### C. Incremental replacement over FFI

Rust owns `main`, links the C engine, and replaces C functions one at a time
with `extern "C"` Rust code that works on the C globals.

- Pros: playable from the start; the whole game is a differential test after
  every replacement; save compatibility is free while C structs hold the
  state.
- Cons: the existing Rust modules would be reworked around C structs, and the
  result is `unsafe`, C-shaped code that needs a second rewrite to become
  idiomatic.

## Consequences

- Each ported subsystem lands with a differential test against C: a
  process-level comparison now, in-process tests once the harness exists.
- Divergences are located by the first differing RNG draw.
- Every RNG reset used to line up a comparison hides the draws before it.
  The resets are listed as debt in
  [compatibility-baseline.md](../compatibility-baseline.md#rng-reset-boundaries)
  and are removed as the code before them is ported.
- The game stays unplayable until startup, level generation, display, the
  command loop and a window port are all ported; this late integration is the
  main schedule risk.
- Save compatibility must be designed in ([0003](0003-compatibility-surfaces.md)),
  because the Rust structs are not the C structs.

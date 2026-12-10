# 0012. Gate C-oracle instrumentation behind an opt-in feature

- Status: superseded
- Date: 2026-12-05
- Deciders: project maintainer
- Supersedes: none
- Superseded by: [0013](0013-separate-compatibility-verification.md)

## Context

The C oracle is a required verification tool ([0001](0001-porting-strategy.md)),
not part of the game being ported. Its support code spans the main crate:
`src/rng.rs` records draws and Rust call sites, gameplay inserts trace marks,
`src/level.rs`, `src/mklev.rs` and `src/dungeon_init.rs` emit C comparison
formats, and `src/startup.rs` reproduces the oracle drivers' options and fixed
clock. The comparison binaries in `src/bin/` consume those APIs, as do the
in-process tests in `crates/nethack-oracle/`.

The headless port in `src/window.rs` also records window events and replays
scripted input. Meanwhile `crates/nethack-oracle/` converts C and Rust state,
compares results and generates static tables, and
`crates/nethack-oracle-sys/` generates bindings to and links the patched C
engine. Those two packages are deliberately outside the root package's normal
build, but they depend on APIs currently compiled into every main-crate build.
The root library also needs its comparison support in release mode for level
sweeps, so a debug-build conditional is the wrong boundary.

## Decision

Add an **opt-in `oracle` Cargo feature** to the root `nethack-rs` package and
keep it disabled by default. Gate only C-comparison support with
`#[cfg(feature = "oracle")]`; do not gate ported gameplay or shared production
abstractions merely because an oracle test uses them.

The feature covers the main-crate trace storage, capture and formatting,
including `#[cfg_attr(feature = "oracle", track_caller)]` where the trace needs
call sites; trace marks; C-format level and dungeon dumps; oracle-driver
startup options; and oracle-only capture in the headless window port. The
shared `WindowPort` interface and gameplay RNG behaviour remain unconditional.
Tests of feature-gated APIs run with the feature enabled.

The binaries in `src/bin/` that exist only for comparison use
`required-features = ["oracle"]`. Comparison scripts and `just` recipes enable
the feature in debug and release builds alike. Verification checks both a
normal build without the feature and an oracle-enabled build.

Keep `crates/nethack-oracle/` and `crates/nethack-oracle-sys/` as separate,
unpublished, test-only workspace packages. Their `nethack-rs` dependencies
enable `oracle`; the root package never depends on either crate. Thus the
in-process harness can use the gated APIs while normal builds compile neither
the C bindings nor the C engine. The existing process-per-test execution of C
code remains unchanged.

## Considered options

### A. One opt-in main-crate feature, with separate oracle crates (chosen)

- Pros: no oracle-only state, formatting or C linkage in normal builds; the
  same policy covers unit tests, process-level binaries and in-process tests;
  optimized comparisons remain possible without making release gameplay
  different from debug gameplay.
- Cons: conditional code and its `cfg` attributes remain beside gameplay;
  verification needs both feature configurations; a disabled API produces a
  compile error rather than a runtime switch.

### B. Use `debug_assertions`, `debug` or `cfg(test)`

- Pros: no new feature or dependency wiring for local tests.
- Cons: ordinary debug builds still carry the instrumentation, release
  comparisons cannot use it consistently, and library code compiled for an
  integration-test or binary dependency does not inherit that target's
  `cfg(test)`. `debug` is not a standard Rust configuration predicate.

### C. Move all comparison support into another crate

- Pros: the main source tree contains fewer test-specific functions, and the
  existing oracle crates already hold most C conversion and assertion code.
- Cons: a separate crate cannot instrument private RNG draws without hooks in
  the main crate, and moving dumps would expose internal state or duplicate
  C-specific traversal. It adds a dependency boundary without removing the
  hot-path coupling.

## Consequences

- Normal `cargo build`, debug gameplay and release gameplay use the same
  uninstrumented code paths; oracle comparisons require an explicit feature.
- `GameRng` without `oracle` has no trace buffers or mark collection, and its
  draw path need not capture caller locations. Differential comparison still
  validates the shared draw algorithm when the feature is enabled.
- The C-only FFI, C global-state conversion and table generation stay in
  `crates/nethack-oracle*/`, never in the shipped game or its dependencies.
- Future comparison hooks must justify main-crate placement and use the same
  feature; new C-specific conversions belong in the oracle crates. If headless
  capture becomes a production automation interface, its shared parts should
  be made unconditional rather than hidden behind `oracle`.

# 0013. Separate compatibility verification from the game

- Status: accepted
- Date: 2026-12-10
- Deciders: project maintainer
- Supersedes: [0012](0012-gate-oracle-instrumentation.md)

## Context

The C oracle is essential to the porting strategy ([0001](0001-porting-strategy.md)),
but it is verification infrastructure, not part of the game. At present the
root package mixes the two: oracle startup options and fixed time, comparison
binaries, RNG tracing, C-format dumps and headless capture live beside game
code. [0012](0012-gate-oracle-instrumentation.md) proposed hiding that support
behind an `oracle` Cargo feature.

That would make testing support a build-time variant of the game. Cargo
features should instead select optional **game capabilities or behaviour**.
Some of those extensions may also have runtime switches. For example, a
possible Rust-only save format could be omitted from a minimal build, selected
by a command-line, configuration-file or environment option in a build that
contains it, or both. The save-format analysis is exploratory; C-compatible
saves and bones remain required by [0005](0005-platform-lanes.md).

## Decision

### Verification has its own package boundary

Move C-oracle and compatibility-comparison support out of the root game
package into separate, unpublished workspace verification packages. This
includes the oracle startup options and fixed clock, process-level drivers,
C-specific trace capture, storage and formatting, comparison dump formats,
oracle-only window capture and C FFI. Put the pure-Rust process-level drivers
in verification tooling rather than making them depend on the C FFI harness.

The game package contains the ported game and general production abstractions,
not oracle-only fields, functions, binaries or `cfg` branches. There is no
`oracle` feature on the game package. Verification packages depend on the game;
the game never depends on them.

Differential verification may use C-agnostic engine interfaces, but C-specific
interpretation and output belong to verification tooling. A need to inspect
game internals is not a reason to retain oracle-specific instrumentation in
the game. Ordinary unit tests that do not provide C-oracle support are
unaffected.

### Game extensions choose build-time and runtime controls independently

Cargo features control whether optional game behaviour is present in a binary.
Runtime command-line, configuration-file or environment options control
whether behaviour present in that binary is active. An extension may use
either mechanism or combine them: the Cargo feature makes it available and
the runtime option selects it.

Defaults remain C-compatible. An extension that changes a compatibility
surface requires an explicit opt-in and its own decision about naming,
configuration precedence and compatibility safeguards. This ADR does not add
or name a Rust-only save option.

## Considered options

### A. Separate verification packages, with independent game extension controls (chosen)

- Pros: a clean game/verification boundary; no test-only game build variants;
  comparison drivers can still run in debug or release mode; small game builds
  and selectable runtime extensions are both possible.
- Cons: requires moving existing instrumentation and drivers; more workspace
  packages; some comparisons need C-agnostic observation interfaces rather
  than direct access to private game internals.

### B. Keep verification in the game behind an `oracle` feature (0012)

- Pros: smaller initial move; existing private instrumentation can remain;
  default builds can omit the code.
- Cons: conflates testing with game build variants; leaves C-specific code and
  conditional branches throughout the game; does not establish the desired
  package boundary.

### C. Require one selection mechanism for every game extension

- Pros of runtime-only selection: one binary contains all behaviour and users
  can change selections without rebuilding.
- Cons of runtime-only selection: every binary carries all optional code and
  configuration choices.
- Pros of build-time-only selection: distributors can omit unwanted behaviour
  and produce smaller binaries.
- Cons of build-time-only selection: changing behaviour requires another build
  and increases the build matrix. Neither extreme fits every extension.

## Consequences

- ADR 0012 is superseded; no `oracle` feature or `required-features` wiring is
  added to the game package.
- Existing comparison support in `src/` migrates to verification packages.
  New C-specific comparison helpers start there.
- The blocking-input semantics in [0011](0011-blocking-input.md) remain
  unchanged, although its recorded `src/bin/replay.rs` location changes when
  the driver moves.
- Normal game builds do not compile oracle tooling. Verification builds the
  tooling explicitly and may optimize it independently of the game build.
- Future optional non-compatible behaviour may have build-time and runtime
  controls, but neither mechanism is mandatory for every extension.
- The compatibility requirements in ADR 0005 remain the default; the
  [Rust-only save format analysis](../rust-only-save-format-analysis.md) does
  not become an implementation commitment.

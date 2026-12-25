# 0022. The tty port is the third crate; the command line stays in the engine

- Status: accepted
- Date: 2026-12-24
- Deciders: project maintainer
- Supersedes: none (narrows the third crate of [0019](0019-three-crates.md))

## Context

[0019](0019-three-crates.md) names three crates: the plain data, the
engine, and "the tty port with the program". Phase D of the
[stage 2 plan](../refactoring-plan-stage-2.md) makes the third. Measured
after phase C:

- `interface/terminal` (5,000 lines) is used only from `program/`. From
  the engine it uses the window port's trait and plain types and
  constants (status fields, menu keys, glyphs, colors), about 200 items,
  and never `Game`.
- The engine itself uses most of `program/`: the playground's files, the
  configuration, the system options, the version, the data library and
  mail. Only `command_line.rs` (C's `unixmain.c`, 1,000 lines) has no
  user in the engine.
- `command_line.rs` uses about 150 of the game's internals (fields of
  `Game`, `Options` and `Program`, and start-up methods) and holds 13
  functions in `impl Game`. It names the tty port once, to construct it.

## Decision

- The third crate is `crates/nethack-tty`: the tty port
  (`interface/terminal`) and the `nethack` binary's `main()`. It links
  ncurses; the engine no longer does.
- `program/`, `command_line.rs` included, stays in the engine.
  `command_line::run()` is handed the window port to use.
- The engine stays the root package `nethack-rs`. The workspace's default
  members are the engine and the tty crate.
- What the tty port uses of the engine becomes `pub`; nothing else does.

## Considered options

### A. The tty port only (chosen)

- Pros: the engine has no terminal code and builds without ncurses, which
  is phase D's exit; the public surface grows by plain types only;
  another window port can start the game the same way.
- Cons: the engine keeps an entry point and the code that reads the
  command line.

### B. The tty port and the command line

- Pros: the engine is a library with no entry point, as 0019 worded it.
- Cons: about 150 internals of the game become `pub` for one caller; 13
  methods of `Game` become free functions in another crate.

### C. The engine moves to `crates/`, the root package becomes the program

- Pros: the root is what is run and `crates/` holds the libraries.
- Cons: 200 files move, and about 20 scripts, the justfile, CI and the 41
  files that name the `nethack_rs` library change with them, for no
  change in what depends on what.

## Consequences

- `cargo build` at the root still builds the `nethack` binary, into the
  same `target/` path.
- The checks that read `src/` (naming, port coverage, source notices) read
  the tty crate's sources too; `just port-coverage` must not fall.
- A second window port would be a sibling crate of `nethack-tty`.

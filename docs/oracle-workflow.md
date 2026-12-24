# Working with the C oracle

How to check a change against C, and how to find out why the port differs
when it does. [compatibility-baseline.md](compatibility-baseline.md) has the
reference details: the pins, the oracle builds and patches, and what each
comparison compares. [ADR 0001](adr/0001-porting-strategy.md) says why the
port works this way.

## The two oracles

The pinned C NetHack 5.0.1 is the reference (the port matches 5.0.0 until
[upstream-5.0.1-plan.md](upstream-5.0.1-plan.md) is done). It runs in two ways:

- **In process** (`crates/nethack-oracle*`): C's engine is linked into a Rust
  test, which calls a C function and its Rust port on the same state and
  compares the results and the RNG draws. Each test runs in its own process,
  as C's globals cannot be reset (`just oracle-test`, which uses
  cargo-nextest). Use it for one function or one table.
- **As a program** (the shim oracle, `oracle/shim_oracle.c`): the C game with
  a window port that writes every window call as a JSON line, plays a
  keystroke script. The Rust `replay` driver
  (`crates/nethack-verification`) starts the port as the shim starts C
  (`oracle_startup`: the same options, defaults and fixed clock), plays the
  same script on its `HeadlessWindowPort` and writes the same files. Use it for anything a
  player does.

Both are built from `reference/`, which `just reference` fetches and checks
against the pinned commits. Nothing in `reference/` is edited by hand; the
oracle's changes to C are the patches in `oracle/patches/`.

## Checking a change

1. `just check`: formatting, clippy, the unit tests, shellcheck, and the
   naming and `C:` marker check.
2. The sweep that covers what you changed, natively, as the plan's phase for
   it says (`just look-sweep`, `just item-sweep`, `just play-sweep`, ...). The
   Justfile describes each one.
3. The same sweep in the Linux arm64 lane: `just linux <recipe>` runs it in
   the pinned Docker image, with its own `reference/` and `target/`.
4. The x86-64 lane runs only in CI (`.github/workflows/linux.yml`);
   `just linux-x86 <recipe>` tries the replay sweeps under emulation before a
   push.

`just verify` is everything CI runs, in the parts that CI runs as separate
jobs. The long exits of earlier phases (`play-sweep 5000 1 200` and the
others) run by hand in CI with `gh workflow run linux`. The nightly soak
(`just soak`) plays new seeds each night.

## When a comparison fails

A comparison checks the RNG trace first, because the first draw that differs
is nearly always closest to the cause. `scripts/compare-rng-trace.py` prints
it with the C function that made each draw and the Rust source line.

1. **Reproduce one game.** The sweeps print the role and seed, and keep the
   keys and logs of a game that differs in `reference/oracle/` (the play
   sweeps in `reference/oracle/play/`). `just replay-compare SCRIPT SEED`
   (`scripts/compare-replay.sh`, with `--role` and the other options the
   sweep used) replays it and keeps its playground.
2. **Read the first RNG difference.** The playground has `c-rng.txt` and
   `rust/rng.txt`. Each line is a draw: its bound, its result, and the C
   function or the Rust source line that drew it. Look at the C caller of the first draw that differs, and at the
   draws just before it: often the port draws in the same function but made
   a different decision earlier, without drawing.
3. **Then the window trace and the state lines.** If the RNG traces match,
   the difference is in what the player sees: `startup.jsonl` (C) and
   `rust/trace.jsonl` hold every window call, and `state.jsonl` the hero's
   turn, place and hit points each time a key is asked for.
4. **Narrow it down.** Cut the keystroke script to the shortest that still
   differs. For a function that can be called alone, write an in-process test
   in `crates/nethack-oracle/tests/` that calls C and Rust on the same state.
5. **Fix it in C's order.** Find the C function (its `C:` marker leads to
   the Rust one) and port what it does, in the same order, with the same
   integer types. If C's behaviour is a bug, keep it and record it in
   [upstream-bugs.md](upstream-bugs.md).

The RNG trace can be marked: `--rng-through STEP` stops the comparison at a
trace mark such as `newgame`, and the level comparisons mark each level with
`begin mklev` and `end mklev`.

## Levels

`just level-compare SEEDS` builds level 1 in C and Rust and compares the RNG
draws and a dump of the level; `just level-sweep COUNT` builds every level of
the dungeon in one game. A difference prints the first differing draw of the
level, then a diff of the two dumps.

## The terminal

`just compare-tty SESSIONS` plays the C tty game and the port side by side in
a pseudo-terminal, with the same seed and random keys, and compares the
screens after each key. `--bytes` also compares every byte that the programs
write, `--restore` goes on with each program's save in the other, and `--end`
quits down to the scores. A difference keeps both outputs and screens in
`reference/tty-compare/SESSION/`. It needs Python's `pyte`
(`uv run --with pyte` is enough). `just compare-tty-var` does the same with C
built with `VAR_PLAYGROUND`, as Homebrew builds it, and `--installed` compares
any installed C game, such as a distribution's package, with the port installed
beside it.

## Saves and bones

`just save-sweep` plays games in sessions with a save between them, in C, in
Rust, and with the two taking turns on one save file; it compares the save
files byte by byte but for padding and pointers (`saved-meaning`, written by
the replay driver, says which bytes carry meaning). `just exchange-tty` moves
games and bones between the port and the C tty game, and `just endings`
compares the ways a game ends, score files included.

## Hardening checks

- `just fuzz TARGET SECONDS` fuzzes the options parser, the save and bones
  readers, or the Lua API (`crates/nethack-fuzzing`). A failing input lands in
  `fuzz/artifacts/`; once fixed, keep it in `fuzz/regressions/`.
- `just bench-compare` times the port against the C oracle; `cargo bench`
  times the port alone.
- `just check-asan` runs the library tests, the Lua FFI included, under
  AddressSanitizer ([unsafe-audit.md](unsafe-audit.md)).

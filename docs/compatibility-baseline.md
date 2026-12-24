# Compatibility baseline

The port matches the released NetHack 5.0.1 source. It matched 5.0.0 until
release 0.2.0, and was then moved to 5.0.1
([upstream-5.0.1-plan.md](upstream-5.0.1-plan.md),
[ADR 0020](adr/0020-move-to-nethack-5.0.1.md)).

## Source pins

| Component | Version | Commit |
| --- | --- | --- |
| NetHack | `NetHack-5.0.1_Release` | `08eef34d844507c0da7366bb3d06edfd60bedc28` |
| C's Lua | 5.5.1, in NetHack's tree (`nhlua/lua`) | the NetHack commit |
| The port's Lua | 5.5.1 (`vendor/lua`, tag `v5.5.1`) | `7579fc9d7ed90240487251dfb69168f8e64e9294` |

Run `just reference` to create or verify a shallow checkout under
`reference/NetHack-5.0.1/`. A 5.0.0 checkout left from before,
`reference/NetHack-5.0.0/`, and its builds are no longer used. The task is idempotent and fails rather than
changing an existing checkout that has local edits or an unexpected commit.
`reference/` is ignored by Git and lives outside `target/`, so `cargo clean`
leaves the checkout, the builds and the oracle playground in place. The build
directories are Git worktrees of the checkout; if they are ever moved, run
`git worktree repair` in the checkout.

NetHack's `USE_ISAAC64` configuration selects its cross-platform ISAAC64 RNG.
On the supported 64-bit Unix targets, `init_isaac64()` converts an
`unsigned long` seed to bytes in little-endian order. The in-process oracle
compares `GameRng` with the C streams draw by draw (see below).

Run `just lua` to build the exact Lua 5.5.1 of the port's `vendor/lua`
submodule (Lua's tag `v5.5.1`, the release C 5.0.1 carries in `nhlua/lua`)
under `target/lua-5.5.1/` ([ADR 0015](adr/0015-game-data-files.md)). Rust links this library directly;
it does not substitute a system Lua or another Lua version. `just check`
performs this step before running Rust checks. `LuaEngine` runs C's own
scripts (`nhlib.lua`, `dungeon.lua`, `nhcore.lua`, `quest.lua` and every
level script) in a sandbox with C's memory and instruction limits, with the
`des.*`, `selection.*`, `obj` and `nh.*` functions that they call.

`DungeonTopology` transfers the Lua description into Rust dungeon, level,
and branch definitions and completes C initialization. It makes inclusion
and `rn1()` level-count rolls in C order, places special levels with
backtracking, constructs ordered branches and depths, applies named-location
fixups, and generates the castle tune. Unit tests validate nine dungeons, 37
level definitions, seven branches, and the seed-1 counts and ledger offsets.

`Game` ([ADR 0004](adr/0004-game-state-model.md)) owns the RNG, the dungeon
topology, the active `Level` (80x21 terrain grid, rooms, stairs) and the
hero. Temporary Lua states such as the `dungeon.lua` one borrow the `Game`
and draw from its RNG, as C's draw from the global stream. Level generation
is complete: every level of every dungeon matches C (see
[porting-plan.md](porting-plan.md#where-the-port-stands)).

Run `just dungeon-compare` to build the C oracle and compare a new game,
from the start of `newgame()` to the end of `init_dungeons()`, with
`dump_dungeon` from Rust. The comparison covers the object description
shuffle, `role_init()`, and the complete dungeon topology: 36 included
special levels, seven constructed branches, dungeon depths, named locations,
and the tune. Both sides seed both RNG streams from the game seed,
`NETHACK_ORACLE_SEED` on the C side and `dump_dungeon --seed` on the Rust
side, as C `init_random()` does, with no reset in between.

`just dungeon-compare 3 7` compares the listed seeds for the oracle's
default lawful male human Archeologist; `just dungeon-compare --role Val 3 7`
makes the hero a Valkyrie and leaves race, gender and alignment to
`role_init()`. The shim oracle takes the options from
`NETHACK_ORACLE_ROLE`, `NETHACK_ORACLE_RACE`, `NETHACK_ORACLE_GENDER` and
`NETHACK_ORACLE_ALIGN` (unset: the defaults; empty: left random), and the
Rust drivers from `--role`, `--race`, `--gender` and `--align`. `just
dungeon-sweep 200` compares seeds 1 through 200 for each of the 13 roles; the
first differing seed is reported with its RNG divergence. Levels have their
own sweep, `just level-sweep` (below).

The same run also compares RNG call traces, before the topology diff. With
`NETHACK_ORACLE_RNG_TRACE=PATH`, the oracle writes one `bound result caller`
line per core draw from C `RND()`, naming the calling C function, and marks
scenario windows with `# begin NAME` / `# end NAME` lines. `dump_dungeon
OUTPUT TRACE` writes the matching Rust trace from `rng_trace::start` (in
`crates/nethack-verification`), with the Rust call site as the caller. `scripts/compare-rng-trace.py --span newgame
init_dungeons` compares bound and result draw by draw from `# begin newgame`
to `# end init_dungeons` and prints the first divergence with both callers
(`--window NAME` compares one marked window).

### RNG reset boundaries

Each reset that lines up a comparison hides every draw before it, so each one
is debt to remove once the code before it is ported
([ADR 0001](adr/0001-porting-strategy.md)). There are none: the reset at the
start of `init_dungeons()` was removed once the new-game steps before it were
ported (Phase 2). A new reset needs a row here:

| Boundary | Patch | Hides | Remove when |
| --- | --- | --- | --- |

## Reference build profiles

The reference builds use:

- `sys/unix/hints/macOS.501` on macOS;
- `sys/unix/hints/linux.501` on Linux;
- the tty window port and the configuration supplied by those hints;
- the Lua 5.5.1 in NetHack's tree, built as `nhlua/lua/src/libnhlua.a`.

Run `just reference-build`. It creates a separate worktree under
`reference/build/<lane>-NetHack-5.0.1/`, leaving the pinned source checkout
pristine, and builds the game, recovery tool, and runtime data. `USE_MANDOC=1`
uses the host's existing `mandoc`; the optional Guidebook target is not built.
The game's `HACKDIR` is `reference/tty-playground/`, so that it reads its
`sysconf` from there and not from the user's home directory.

What the hints turn on or off decides what the drop-in game must do, lane by
lane:

- **Mail** (`MAIL`, `mail.c`): `macOS.501` sets `NOMAIL`, and `linux.501`
  leaves mail on. The port does the same: on Linux the mail daemon brings a
  scroll of mail when the player's mailbox (`$MAIL`, or
  `/var/spool/mail/<user>`) gets new mail, and reading it runs `$MAILREADER`
  or `/bin/mail`. On macOS no daemon comes, so a scroll of mail comes only
  from bones or a wish. `SIMPLE_MAIL` and `SERVER_ADMIN_MSG` are off in both.
- **Dumplog** (`DUMPLOG`): on in `linux.501` only, so only the Linux game
  writes the `DUMPLOGFILE` that `sysconf` names.
- **Game UUID** (`NHUUID`): on in both. Each new game gets a random UUID,
  which macOS writes in capitals and Linux does not.
- Off in both: `TTY_PERM_INVENT` (no permanent inventory on tty),
  `CHANGE_COLOR`, `SCORE_ON_BOTL`, `USER_SOUNDS` and every sound library but
  `nosound`. `CRASHREPORT` and `PANICTRACE` are on; the port gives its own
  backtrace and sends no crash reports.
- The terminal library: macOS links Homebrew's or MacPorts' ncurses when
  there is one, Linux the system's; the port links the same
  ([ADR 0010](adr/0010-terminal-library.md)).

The verified macOS binary is `reference/build/macos-NetHack-5.0.1/src/nethack`.
It reports NetHack 5.0.1 at the pinned commit and the `I32LP64` data model,
color, data-file compression, and the data librarian (DLB).

### Linux lanes

`scripts/linux-lane.sh ARCH RECIPE...` runs recipes in a pinned Linux lane:
`scripts/linux-lane.Dockerfile`, Debian trixie-slim pinned by the digest of its
multi-platform index, with Rust from `rust-toolchain.toml`. The repository is
bind-mounted; named Docker volumes per architecture
(`nethack-rs-linux-<arch>-*`) hold the lane's own `reference/`, `target/` and
cargo registry, so Linux worktrees and builds never touch the macOS ones.
`scripts/lane.sh` selects the hints file, oracle link flags and build
directory names per platform.

- **arm64** runs natively on the development host through
  `just linux <recipe>`. `check`, `dungeon-compare`, `oracle-smoke` and
  `reference-build` all pass. The dungeon RNG trace and topology match the
  Rust port, and the shim startup trace is byte-identical to the macOS lane's.
- **x86-64** runs in full only in GitHub Actions
  (`.github/workflows/linux.yml`), natively on an x86-64 runner: under Docker Desktop's QEMU emulation on
  Apple silicon the pinned `rustc` segfaults
  ([ADR 0005](adr/0005-platform-lanes.md)). `just linux-x86 <recipe>` runs the
  recipes that replay games (`play-sweep`, `supplied-sweep`, `feature-sweep`
  and the like) on the development host, to find differences before a push. It
  builds C and plays under emulation, with Rust programs cross-compiled in the
  arm64 image. It does not replace CI: recipes that need `cargo` for more,
  such as `check` and `oracle-test`, fail there.

CI runs `just verify` on both Linux lanes for every push that changes more
than Markdown files, each in six parallel jobs, in the lane image on runners of their own architecture. It
runs the macOS arm64 lane nightly and by hand (`gh workflow run macos`), in
three jobs on macOS runners, as a second check of what the development host
runs before each push: GitHub's free macOS runners are few, and jobs can
wait for one, or be cancelled for want of one. That lane has its own workflow
(`.github/workflows/macos.yml`), so that this does not fail the Linux run.
Jobs that got no runner are rerun up to three times, half an hour apart, by
`.github/workflows/macos-retry.yml`; a job that ran and failed is not.

## Quality tooling and `just verify`

`just check` is the fast loop: formatting, clippy, the unit tests (with
`proptest` invariants for rectangle splitting and room spots) and
shellcheck. The slower checks use a nightly pinned by date
(`nightly-2026-11-15`, the `nightly` variable in the Justfile and
`RUST_NIGHTLY` in the Linux lane image) with the `miri` and `rust-src`
components, so `rust-toolchain.toml` keeps pinning stable:

- `just check-miri` runs the library tests under Miri. Test modules that
  call into Lua are compiled out under `cfg(miri)`, because Miri cannot run
  C, and proptest runs two cases instead of 256. It runs only by hand, not in
  `just verify` or CI: it leaves out the tests of nearly all the `unsafe`
  code, the Lua FFI, and took 12 to 22 minutes a run, the longest CI job.
- `just check-asan` runs the library tests, including the Lua FFI ones,
  with `-Zsanitizer=address`. It does not use `-Zbuild-std`: with this
  nightly, any `-Zbuild-std` ASAN binary segfaults at startup on aarch64
  Linux, so the standard library itself is not instrumented. On macOS
  inside a sandbox that blocks `atos`, an ASAN report hangs while
  symbolizing.

`just verify` runs the checks above, the oracle tests, the sweeps of the
dungeon, the levels, the replays and the bot's games, and the save, exchange
and ending comparisons, in six parts (`verify-checks`, `verify-oracle`,
`verify-levels`, `verify-replays`, `verify-games` and `verify-saves` in the
Justfile), which CI runs as a job each. A phase is marked done only after
`just verify` and `just linux verify` pass.

## Shim oracle smoke scenario

Run `just oracle-smoke`. It builds the stable `WANT_LIBNH=1` variant
and a small C driver in `reference/build/<lane>-libnh-5.0.1/`, then executes the
same new-game scenario twice and requires byte-identical JSON-lines traces.

The scenario uses:

- an Archeologist, human, male, lawful character named Oracle;
- `NETHACK_ORACLE_SEED=1` by default;
- an isolated home and playground, an empty system configuration, and no
  tutorial;
- the keystrokes in `oracle/scripts/smoke.keys` (`.`, `h`, `j`, `.`),
  followed by `script_end` when the driver asks for another character.

Each trace currently contains 194 events, including window lifecycle, text,
glyphs, status updates, and scripted input. Validation requires the lifecycle,
text, glyph, and completion event types and compares the complete traces
without normalization. Artifacts are written under `reference/oracle/`.

`oracle/patches/0001-oracle-libnh-compat.patch` is applied only to the shim
worktree. It adds the test-only seed override and defines `NOSTATICFN` in libnh builds
so that `staticfn` functions are external and in-process tests can call
them. The Linux hints already define it (`CRASHREPORT` turns it on), so this
changes only macOS, and only symbol visibility. The driver changes into the playground itself
because `SHIM_GRAPHICS` disables upstream `CHDIR`. Additional driver/build
workarounds cover the stable libnh archive's missing Unix services and link
inputs; none modifies the pristine reference checkout.

`oracle/patches/0002-oracle-rng-trace.patch` adds the RNG trace. Macros in
`extern.h` route `rn2`, `rnl`, `rnd`, `d`, `rne` and `rnz` through wrapper
functions that record `__func__`, so each argument is still evaluated once
and the caller is recorded without unsequenced side effects. In-process
tests set `nhrs_rng_trace_hook` to receive the same draws as calls instead of
file lines. Each oracle
build restores the files the patches touch to the pinned commit, then applies
every patch in `oracle/patches/` in order.

`oracle/patches/0006-oracle-lua-names.patch` gives every external name of
C's Lua 5.5.1 the prefix `nhrs_` (`nhlua/lua/src/nhrs_lua_names.h`, included
from `luaconf.h`), so that the oracle crates can link it into one program
with the port's Lua 5.5.1, which has the same names. The oracle build fails
if `libnh.a` defines a Lua name without the prefix, and the tests that call
C's Lua directly name its functions with it.

## Replay comparison

The shim oracle takes a keystroke script: `shim-oracle PLAYGROUND SCRIPT`,
where SCRIPT holds raw bytes used exactly as written (so a file must not end
in a stray newline). Besides the window trace (`startup.jsonl`), it writes
`state.jsonl`: one line each time the game asks for input, with the input
index, `svm.moves`, the hero's position and level, and hit points.
`just replay-compare [SCRIPT] [SEEDS...]` plays the script (default
`oracle/scripts/smoke.keys`) in the shim and in the Rust `replay` driver,
which feeds it to `HeadlessWindowPort` and writes the same three files in
the same formats. It compares the whole RNG trace first, then the window
trace, then the state lines.

### Scripted prompts

By default both sides answer every question with its default, every text
prompt with an empty line, and dismiss every menu. With `--prompts`
(`NETHACK_ORACLE_PROMPTS`) the keystroke script answers them instead, so
that a replay can use commands that ask for something. The answering rules
(`prompt_yn()`, `prompt_line()` and `prompt_menu()` in
`oracle/shim_oracle.c`) are repeated in `HeadlessWindowPort` and must be
kept in sync.

### Monster-free replays (Phase 7)

Phase 7's replays move the hero before monster movement is ported (Phase
8), so they run with no monsters at all. `compare-replay.sh --no-monsters`
sets `NETHACK_ORACLE_NO_MONSTERS`, and the shim oracle turns on
`iflags.debug_mongen` when the game calls `player_selection()`, just
before `newgame()`; the Rust driver sets the same flag from
`--no-monsters`. `--options O` adds O to `NETHACKOPTIONS` on both sides
(`NETHACK_ORACLE_OPTIONS`); the scenarios use `pettype:none`.

This is a test-only state: no real game can reach it. The plan called for
wizard-mode setup, but `debug_mongen` can only be set inside a running
wizard-mode game (the option parser refuses it at startup), and by then
level 1 has its monsters. With the flag on from the start, `makemon()`
returns at once, so level 1 is built without its monsters and its RNG
draws differ from a normal game's. Both sides take the same path, so the
comparison still covers every draw; it is not an RNG reset boundary.
Phase 8 ported the monsters, but the scripts under `oracle/scripts/` that
reach one feature each were made for maps without them, so `just move-sweep`
and `just item-sweep` still use the switch. The games below have monsters.

### Games the bot plays (Phase 8)

`just play-sweep [COMMANDS] [FIRST] [LAST]` lets the bot
(`crates/nethack-verification/src/bin/explore.rs`) play a game of COMMANDS
commands for every role and each seed from FIRST to LAST. It looks at the port's state to pick commands
that do something, and writes the keys down; `compare-replay.sh --prompts`
then gives the same keys to both engines. A game fails if anything differs,
and also if it reaches code that is not ported yet. Phase 8's exit is
`just play-sweep 5000 1 200`, which the x86-64 CI
workflow runs in four parts when it is started by hand.

`just monster-sweep` covers what such games seldom meet. With `--supplies
LIST` (`NETHACK_ORACLE_SUPPLIES`), a semicolon list, both engines give the
hero each thing in it, named as in a wish, and put each `@monster` next to
them when the first command is asked for, with the C functions that a
wizard-mode wish uses. The scenarios in `oracle/scripts/corpses` give one
corpse each and need its effect to show; then the bot plays games that start
with a line of `oracle/scripts/supplies.txt`. These reach code of Phases 9 to
11 soon, so there a game that stops at unported code is counted, but only a
difference fails. Like the monster-free switch, this is a test-only state,
the same on both sides, and not an RNG reset boundary.

### Games in unusual states (Phase 9)

A list of supplies may also name the hero's form, steed, level or experience,
and traps or terrain next to them; `OracleOptions::supplies` in
`crates/nethack-verification/src/oracle_startup.rs` lists the prefixes.

`just feature-sweep` replays the scripts in `oracle/scripts/wishes`, which use
wished-for items, and, in wizard mode, those in `oracle/scripts/wishes-wizard`,
which also go to Gehennom, the Quest, Vlad's Tower and the endgame. It fails if
one of the features it requires does not show.

`just supplied-sweep [COMMANDS] [FIRST] [LAST]` plays the bot's games with a
line of `oracle/scripts/supplies.txt` each, and fails at any difference; games
that stop at unported code are counted and listed. Phase 9's exit is
`just supplied-sweep 800 6801 7000`, which the x86-64 CI workflow runs in four
parts when it is started by hand. `scripts/play-sweep.sh --wizard` does the
same in wizard mode.

`compare-replay.sh` replaces the addresses that C prints (of light sources and
in the list of timers) on both sides, since they differ in each run.

## Level comparison

`just level-compare [SEEDS...]` compares level 1 of a new game.
`oracle/patches/0003-oracle-dump-level.patch` marks `mklev()` as the RNG
window `mklev` and appends each new level to `$NETHACK_ORACLE_LEVEL_DUMP`:
the non-empty cells (`typ`, `roomno`, `flags`, `lit`, `horizontal`,
`edge`), rooms and subrooms, doors, stairs and floor objects, one per line.
The `dump_level` binary writes the same format with
`nethack_verification::level_dump`. Both engines start level generation
from the game seed: `mklev()` reseeds from `NETHACK_ORACLE_SEED`, which
patch 0001 treats as a strong seed, so this needs no new reset boundary. The
RNG trace is compared first, then the dump. `just level-sweep [COUNT]` runs
seeds 1 to `COUNT`.

## In-process oracle

`crates/nethack-oracle-sys` links the patched `libnh.a` into Rust tests
([ADR 0001](adr/0001-porting-strategy.md), option B). It is a workspace
member that nothing in the `nethack-rs` package depends on, so `just check`
and the shipped binary never build or link the C engine. Run
`just oracle-test`: it builds the archive with `just oracle-lib`
(`scripts/build-shim-oracle.sh`), then lints and runs the crate's tests.

The build script completes the archive so that it links without the shim:
it adds `oracle/libnh_services.c` (the Unix services that the stable
`libnhmain.c` omits). The crate links libnh's own Lua 5.5.1,
`nhlua/lua/src/libnhlua.a`, with its names prefixed (patch 0006);
`nethack-rs` links the port's Lua 5.5.1. `NETHACK_LIBNH_DIR` overrides the
archive location. The C engine keeps its state in globals that cannot be reset, so
each test that drives C needs a process to itself. `just oracle-test` runs
the tests with `cargo nextest`, which starts one process per test, and every
oracle test calls `claim_process()` first, which panics if a second test
reaches C in the same process (as under plain `cargo test`). nextest must be
installed on the host (`cargo install --locked cargo-nextest`); the Linux lane
image pins a release binary and checks its published SHA-256.

The crate's bindings come from bindgen over `hack.h` at build time and cover
every item declared in NetHack's `include/` headers, with C names. C globals
(`u`, `flags`, `svl`, ...) are in a separate `globals` module, because
generated struct helpers have parameters named like some of them. Layouts
depend on the compile flags: libnh's `-DNOTTYGRAPHICS`, for example, removes
a field from `iflags`. So the oracle build records libnh's `-D` flags in
`nhrs-cflags.txt` next to `libnh.a`, and bindgen uses exactly those. bindgen
needs libclang: the Xcode command line tools provide it on macOS, and the
Linux lane image installs `libclang-dev`.

A test compares the generated sizes with libnh's own `critical_sizes[]`
(`version.c`), the `sizeof` values a save file header records, truncated to
one byte as C stores them. That table covers saved structs only; the shared
flags file is what keeps unsaved ones such as `iflags` in step.

`crates/nethack-oracle` is the test harness on top of the bindings.
`Oracle::new` runs the global-state steps of C `early_init()`, then
`init_objects()` and `vision_init()`, which object creation needs, and
selects the shim window port without a callback, so window calls are no-ops.
A test copies a Rust `Game` into the C globals (`Oracle::load_game`: the
dungeons' level counts, `svl.level.locations`, `svr.rooms`, `gs.subrooms`,
`gs.smeq`, `svd.doors`, `gs.stairs`, floor boulders and `u`), seeds both C
RNG streams, runs C under `Oracle::call`, which collects its draws through
the trace hook, runs the Rust port from the same state, and compares with
`assert_same_draws` and `assert_same_level`. They report the first differing
draw, with the C function and the Rust call site, and the first differing
cell, room, door, object or stairway. Only state the port models is mapped.
The free-rectangle list is not: C keeps it in `static` variables of
`rect.c`, so tests reset it with `init_rect()` and start from a new `Level`.
`Cell::occupied` is not compared either: C computes `occupied()` from traps
and terrain instead of storing it. Functions that C declares `staticfn`
have hand-written declarations in `nethack_oracle::staticfn`, and Rust
functions that a test compares are `pub`.

The comparisons, each over many seeds: the RNG streams (`rng.rs`);
`generate_stairs()` and hero placement with `u_on_upstairs()` on the first,
second and bottom levels (`generate_stairs.rs`); `create_room()`,
`add_room()`, `sort_rooms()` and random-room generation (`rooms.rs`); and
`join()` and `makecorridors()` (`corridors.rs`). They replace the unit tests
that used to hard-code values produced by C. Random-room generation
includes layouts with rooms of equal `lx`, whose order comes from the
platform's `qsort()` (UB-002, ADR 0007).

## Static tables

The constant C tables are Rust data in `crates/nethack-data/src/tables/`,
generated from the compiled C tables
([ADR 0006](adr/0006-static-tables.md)): `objects[]`
with the names from `obj_descr[]`, `mons[]`, `artilist[]`, `roles[]`,
`races[]`, `genders[]`, `aligns[]`, and the `drawing.c` and `symbols.c`
symbol tables (`defsyms[]`, `def_oc_syms[]`, `def_monsyms[]`,
`def_warnsyms[]`, `def_r_oc_syms[]`, `loadsyms[]`). Each keeps C's length,
including terminator and dummy entries, so indices match. `just gen-tables`
reads them from `libnh` after the global-state steps of `early_init()` and
before anything that changes them for a game (`init_objects()`,
`init_artifacts()`), and writes one entry per line. The oracle test
`tables_match_c` compares every field of every entry on each lane.
`artilist[]` is `static`, so `oracle/patches/0004-oracle-artifact-table.patch`
adds an accessor for it, and `0005-oracle-fixed-clock.patch` lets a test
set the time `getnow()` returns, so the calendar helpers can be compared
for any date. No patch changes what the game does: the one that did
(UB-067, `getdir()` reading before an array) went with the move to 5.0.1,
which fixes the bug. The named symbol sets in `dat/symbols` are data
files, loaded at run time, and are not part of these tables.

## Option and context defaults

`Game` holds C's `flags`, `iflags`, `svc.context` and `svm.moves`
(`src/flags.rs`, `src/action_context.rs`), with the same fields as C; object and
monster pointers become `ObjectId` and `MonsterId` ([ADR
0004](adr/0004-game-state-model.md)). A new `Game` starts from the values
C startup leaves before it reads any configuration: `just gen-tables` runs
the global-state steps of `early_init()`, chooses the window port as the
libnh `main()` does, runs `initoptions_init()` with `$TERM` unset and an
empty system configuration, and writes the result to
`src/option_defaults.rs`. The oracle test `new_game_state_matches_c_defaults`
compares every field. The window-port defaults in `iflags` are those of the
libnh oracle build, which has no tty port (`prevmsg_window`, for example,
is 0 there and `'s'` in the tty build), so the tty port (Phase 11) must
revisit them.

## Save and bones files

Save and bones files must be exchangeable with the pinned C build in both
directions ([ADR 0005](adr/0005-platform-lanes.md)). In 5.0.1:

- Saves and level files always use the `historical` backend: the struct-level
  binary writer (`create_savefile()` in `files.c` forces `do_historical`).
- Bones use `sysopt.bonesformat[0]`. `sys.c` sets it to `historical`, and
  nothing in sysconf or option parsing changes it, so bones are historical
  too. The field-level `exportascii` backend is only reachable through the
  `sfctool` conversion utility.
- Every file starts with a header that `uptodate()` checks before anything
  else is read: a one-byte format indicator, then a count and list of one-byte
  "critical sizes" (`critical_sizes[]` in `version.c`: `sizeof` of `short`,
  `int`, `long`, pointers and every saved struct), then `struct
  version_info`.
- `check_version()` requires:
  - `incarnation` from `VERSION_COMPATIBILITY` (5.0.0, `0x05000000`) up to
    the build's version number (`0x05000100`), so 5.0.0 files are read and
    5.0.1 files are written;
  - an equal `feature_set` outside `SCORE_ON_BOTL` (bit 19) and the `sfctool`
    bit. The other bits are `MAIL_STRUCTURES` (6), colour (17, always set) and
    `INSURANCE` (18);
  - an equal `entity_count`, which packs the artifact, object and monster
    counts as `(artifacts << 24) | (objects << 12) | monsters`.
- Saves converted by `sfctool` carry `SFCTOOL_BIT` and are accepted, with
  `gc.converted_savefile_loaded` set.

Saves write `svn.nhuuid` and bones write it as `ancestor-nhuuid`. In the
libnh oracle the UUID is always empty: `oracle/libnh_services.c` provides
`get_nhuuid()` but is compiled without libnh's `-DNHUUID`, so it does
nothing. The tty reference build fills in a random UUID (Foundation on
macOS, libuuid on Linux when the hints find it), which differs every game.
`just exchange-tty` therefore compares files that go back to the same file,
and so have the same UUID.

The Rust writer must therefore reproduce, per lane, the critical sizes,
`feature_set` and `entity_count` of that lane's **tty reference build**,
which is the drop-in target. Save and bones fixtures come from
`just reference-build`, not from the libnh oracle, which is a patched test
build.

## Platform scope

- Native macOS arm64 on the development host.
- Linux arm64 through the pinned Docker container (`just linux`).
- Linux x86-64 through the same container on a GitHub Actions runner.
- Windows only through WSL 2 using the Linux target (WSL 1, which translates
  system calls instead of running a Linux kernel, is not supported); native
  Windows is excluded. The `wsl` workflow, started by hand, tries it.

Where C sorts with `qsort()`, the order of elements that compare equal
comes from the platform's C library, and the port calls that same
`qsort()` ([ADR 0007](adr/0007-libc-qsort-order.md)).

C `char` is signed on macOS arm64 and Linux x86-64 but unsigned on Linux
arm64, so C code that compares or widens `char` values can behave
differently per lane; the port follows each lane's C where that happens.

The C reference and Rust implementation must use the same source, data,
configuration, seed, and scripted input for each differential scenario.
CPU architecture and save-format feature flags are part of each test lane's
baseline.

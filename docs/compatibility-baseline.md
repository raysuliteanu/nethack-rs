# Compatibility baseline

The initial port targets the released NetHack 5.0.0 source, not the moving
5.0.1 development branch.

## Source pins

| Component | Version | Commit |
| --- | --- | --- |
| NetHack | `NetHack-5.0.0_Release` | `16ff59115315917b93185d026aeefea06db9b0f4` |
| Lua | 5.4.8 | `6e22fedb74cf0c9b6656e9fce8b7331db847c605` |

Run `just reference` to create or verify a shallow checkout under
`reference/NetHack-5.0.0/`. The task is idempotent and fails rather than
changing an existing checkout that has local edits or an unexpected commit.
`reference/` is ignored by Git and lives outside `target/`, so `cargo clean`
leaves the checkout, the builds and the oracle playground in place. The build
directories are Git worktrees of the checkout; if they are ever moved, run
`git worktree repair` in the checkout and in its `submodules/lua`.

NetHack's `USE_ISAAC64` configuration selects its cross-platform ISAAC64 RNG.
On the supported 64-bit Unix targets, `init_isaac64()` converts an
`unsigned long` seed to bytes in little-endian order. The Rust RNG tests use
vectors generated directly from the pinned C `src/isaac64.c`.

Run `just reference-lua` to build the exact Lua 5.4.8 submodule in a separate
worktree under `reference/build/lua-5.4.8/`. Rust links this library directly;
it does not substitute a system Lua or another Lua version. `just check`
performs this step before running Rust checks. The initial `LuaEngine` loads
the actual `nhlib.lua` and `dungeon.lua`, implements the load-time `nh.rn2`
and `nh.random` callbacks, and verifies their results against C-generated
values. The full NetHack Lua API and sandbox are later work.

`DungeonTopology` transfers the Lua description into Rust dungeon, level,
and branch definitions and now completes C initialization. It makes inclusion
and `rn1()` level-count rolls in C order, places special levels with
backtracking, constructs ordered branches and depths, applies named-location
fixups, and generates the castle tune. Unit tests validate nine dungeons, 37
level definitions, seven branches, and the seed-1 counts and ledger offsets.

`Level` and `GameState` now own the active 80x21 terrain grid, rooms,
stairs, and hero position. The initial implementation covers C's
`generate_stairs` room selection, branch-aware upstairs fallback, and random
accessible-position fallback. Ordinary upstairs are used when present; level
1's random-position path is also covered. The `roomgen` module now also
handles free rectangles, random room creation, wall geometry, and room-number
topology. Full `make_rooms` produces sorted, topologized rooms. The `corridor`
module adds door placement, masks, connectivity labels, and `dig_corridor`
path carving. Three-room output matches all six C door positions and masks.
Themed-room and vault generation remain the next stages.

Run `just dungeon-compare` to build the C oracle and compare its complete
topology dump with `dump_dungeon` from Rust. The comparison covers 36 included
special levels, seven constructed branches, dungeon depths, named locations,
and the tune. The oracle resets both RNG streams at the start of
`init_dungeons` so the comparison begins at the same subsystem boundary as the
Rust test rather than depending on earlier character-initialization RNG calls.

The same run also compares RNG call traces, before the topology diff. With
`NETHACK_ORACLE_RNG_TRACE=PATH`, the oracle writes one `bound result caller`
line per core draw from C `RND()`, naming the calling C function, and marks
scenario windows with `# begin NAME` / `# end NAME` lines. `dump_dungeon
OUTPUT TRACE` writes the matching Rust trace from `GameRng::start_trace`, with
the Rust call site as the caller. `scripts/compare-rng-trace.py --window
init_dungeons` compares bound and result draw by draw and prints the first
divergence with both callers. Seed 1 currently gives 100 identical draws.

### RNG reset boundaries

Each reset that lines up a comparison hides every draw before it, so each one
is debt to remove once the code before it is ported
([ADR 0001](adr/0001-porting-strategy.md)):

| Boundary | Patch | Hides | Remove when |
| --- | --- | --- | --- |
| Start of `init_dungeons()` | `0001-oracle-libnh-compat.patch` | Draws before dungeon init, such as `role_init()` and seed setup | The new-game sequence before `init_dungeons()` is ported |

## Reference build profiles

The reference builds use:

- `sys/unix/hints/macos.500` on macOS;
- `sys/unix/hints/linux.500` on Linux;
- the tty window port and the configuration supplied by those hints;
- the pinned Lua 5.4.8 submodule through `GITSUBMODULES=1`.

Run `just reference-build` on macOS. It creates a separate worktree under
`reference/build/macos-NetHack-5.0.0/`, leaving the pinned source checkout
pristine, and builds the game, recovery tool, and runtime data. `USE_MANDOC=1`
uses the host's existing `mandoc`; the optional Guidebook target is not built.

The verified macOS binary is `reference/build/macos-NetHack-5.0.0/src/nethack`.
It reports NetHack 5.0.0 at the pinned commit and the `I32LP64` data model,
color, data-file compression, and the data librarian (DLB).

The Linux build lane has not been added yet.

## Shim oracle smoke scenario

Run `just oracle-smoke` on macOS. It builds the stable `WANT_LIBNH=1` variant
and a small C driver in `reference/build/macos-libnh-5.0.0/`, then executes the
same new-game scenario twice and requires byte-identical JSON-lines traces.

The scenario uses:

- an Archeologist, human, male, lawful character named Oracle;
- `NETHACK_ORACLE_SEED=1` by default;
- an isolated home and playground, an empty system configuration, and no
  tutorial;
- the inputs `.`, `h`, `j`, `.`, followed by `script_end` when the driver asks
  for another character.

Each trace currently contains 196 events, including window lifecycle, text,
glyphs, status updates, and scripted input. Validation requires the lifecycle,
text, glyph, and completion event types and compares the complete traces
without normalization. Artifacts are written under `reference/oracle/`.

`oracle/patches/0001-oracle-libnh-compat.patch` is applied only to the shim
worktree. It adds the test-only seed override and removes a duplicate
`after_opt_showpaths` definition. The driver changes into the playground itself
because `SHIM_GRAPHICS` disables upstream `CHDIR`. Additional driver/build
workarounds cover the stable libnh archive's missing Unix services and link
inputs; none modifies the pristine reference checkout.

`oracle/patches/0002-oracle-rng-trace.patch` adds the RNG trace. Macros in
`extern.h` route `rn2`, `rnl`, `rnd`, `d`, `rne` and `rnz` through wrapper
functions that record `__func__`, so each argument is still evaluated once
and the caller is recorded without unsequenced side effects. The build
applies every patch in `oracle/patches/` in order, skipping a patch that
already reverse-applies. That check only works while patches touch disjoint
files.

## Platform scope

- Native macOS on the development host.
- Linux through a pinned Docker container or `sbx` snapshot.
- Windows only through WSL using the Linux target; native Windows is excluded.

The C reference and Rust implementation must use the same source, data,
configuration, seed, and scripted input for each differential scenario.
CPU architecture and save-format feature flags are part of each test lane's
baseline.

# Moving the port to NetHack 5.0.1

Status: proposed on 2026-12-24. Nothing here is started. Tracked as NH-143.

The port matches NetHack 5.0.0 (commit `16ff59115`). Upstream released
5.0.1 on 2026-12-23 (tag `NetHack-5.0.1_Release`). This plan moves the port
to 5.0.1 outright: one pinned C source, one oracle, one baseline. It runs
between phases B and C of [refactoring stage 2](refactoring-plan-stage-2.md),
while every Rust function still follows one C function and the two can be
read side by side.

Release 0.2.0 is made first. It is the last version that matches 5.0.0.

## What 5.0.1 changes

Measured between the two tags, in `src`, `include` and `dat`.

| What | Size |
| --- | ---: |
| Files that differ | 368, of which 197 in their header line only |
| C functions that differ | 482 |
| changed, and covered by the port (`C:` markers) | 390 (3,118 changed lines) |
| changed, not covered | 11 |
| added | 68 |
| removed | 13 (10 covered; 9 are the glyph id cache) |

Of the 390, 138 change one or two lines, 128 three to six, 95 seven to
twenty, 25 up to sixty, and four more: `glyphs.c:parse_id()` (260),
`dothrow.c:throwit()` (138), `earlyarg.c:dump_enums()` (106) and
`zap.c:makewish()` (78). 69 lines are one rename with the same body
(`Maybe_Half_Phys` to `Maybe_Adjust_Phys`).

Beside the functions:

- **Saved files.** No struct layout changes. `PATCHLEVEL` is 1, a new
  `SAVEFILE_REVISION_LEVEL` is 0, and `VERSION_COMPATIBILITY` is now
  defined as 5.0.0, so 5.0.1 restores 5.0.0 saves and bones. `struct monst`
  uses one spare bit (`mtimed_sleep`), and `mstate` gains `MON_PARKED` and
  the `TERRAIN_FALLOUT_MASK` bits.
- **Tables.** Three wand probabilities (stasis 45 to 25, locking and
  probing 30 to 40); the enum-name tables get a third field; three
  explosion constants become enum members with the same values.
- **Data files.** 415 changed lines, nearly all in `quest.lua` (texts),
  `themerms.lua` and `tut-1.lua`.
- **Lua.** 5.0.1 carries Lua 5.5.1 in `nhlua/`, where 5.0.0 had Lua 5.4.8
  as a submodule; `nhlua.c` changes 148 lines.
- **Upstream bugs.** At least 14 of the 102 entries in
  [upstream-bugs.md](upstream-bugs.md) are fixed (issues 1802 to 1805, 1807
  to 1810, 1816, 1822 to 1824, 1831, 1843). The rest have not been matched
  against `doc/fixes5-0-1.txt` (about 288 items).

## Rules for this work

It is porting, not refactoring: behaviour changes, on purpose, to match
the new C.

- The oracle decides. An expected output, a baseline or a recorded trace
  changes only by being produced again from the 5.0.1 oracle, never by
  hand, and never to make one comparison pass.
- Every change to a Rust function follows a change to the C function its
  `C:` marker names. Added C functions get markers as they are ported;
  removed ones lose theirs with their code. `just port-coverage` is taken
  again against 5.0.1 at the start (the 5,392 changes) and must not fall
  after that.
- A fixed upstream bug loses its bug-compatible code and its `UB-NNN`
  comment, and its entry in `upstream-bugs.md` says "fixed in 5.0.1". A new
  bug found in 5.0.1 gets an entry, as before.
- A commit that changes what a player can notice is `feat` or `fix`, with
  a subject written for players: the 0.3.0 changelog is made from them.
  Moving the oracle, the pins and the tests uses the scope `oracle`,
  `test` or `ci`.
- The naming rules and the stage 2 rules on widths hold as they are.

## The order, and why

Once the oracle is 5.0.1, every comparison fails until the port has
caught up, and a failure in an early step of a game hides the later ones.
So the order follows the order in which a game uses the code, and each
phase has the comparison that turns green at its end.

### 0. Before the pin moves

1. Release 0.2.0.
2. **Keep 5.0.0 saves.** Record a corpus of save and bones files written
   by C 5.0.0 and by the port (the save sweeps' own games), outside
   `reference/`, with a manifest. After the pin moves nothing can make
   them again, and phase 5 needs them.
3. An ADR for the move: outright, what happens to 5.0.0 saves, Lua 5.5.1.

### 1. The oracle

The pinned commit in `scripts/prepare-reference.sh` and
`compatibility-baseline.md`; the Unix hints (`.500` to `.501`); the six
oracle patches rebased onto 5.0.1; the C build with its own Lua 5.5.1 on
macOS and both Linux lanes; `oracle-sys` and the shim oracle building.

Exit: the oracle's own smoke tests pass. Every comparison with the port is
run once and its result recorded: that list is the work.

### 2. Tables, data files and Lua

1. `just gen-tables` and `gen-enum-names` against 5.0.1; the hand-written
   types that the new constants need (`MON_PARKED`, the fallout mask).
2. The data files of `data/` and the checks that keep them equal to the C
   build's (`just check-data`).
3. Lua: `vendor/lua` to `v5.5.1`, compared with upstream's `nhlua/lua` for
   local changes; the port's bindings checked against the 5.4 to 5.5
   changes in the C API and the language; `nhlua.c`, `nhlsel.c`,
   `nhlobj.c`.

Exit: `just check-data`; the table tests; the Lua tests of the oracle
crate.

### 3. Making a level

`mkobj.c`, `makemon.c`, `mklev.c`, `mkroom.c`, `sp_lev.c`, `u_init.c`,
`o_init.c`, `dungeon.c`, and what they call.

Exit: `just level-sweep`, `just dungeon-sweep` and the startup comparison
are identical for every seed, as today.

### 4. Playing

The rest of the 390 functions, a task per group of C files, in parallel
where the files do not overlap:

| Group | C files (covered functions that changed) |
| --- | --- |
| Monsters | `mon` 16, `monmove` 3, `mcastu` 2, `muse` 4, `steed` 3, `vault` 3, `dog` 3, `dogmove`, `mhitm`, `mhitu`, `mthrowu` 3, `minion`, `priest`, `polyself` 6 |
| Traps and terrain | `trap` 17, `dig` 3, `ball` 4, `dbridge`, `fountain`, `engrave` 4, `dokick` 3, `region`, `light` |
| Magic | `zap` 14, `read` 6, `potion` 7, `spell` 5, `explode`, `artifact`, `timeout`, `music` |
| Things | `pickup` 14, `invent` 7, `apply` 9, `lock`, `dothrow` 4, `wield` 3, `weapon`, `worn`, `eat` 5, `objnam` 8, `do_name` |
| Shops | `shk` 8 |
| Moving and the turn | `hack` 4, `do` 6, `allmain` 7, `cmd` 13, `teleport` 3, `uhitm` 5, `end` 3, `detect` 9, `insight`, `sounds`, `pline`, `rumors`, `questpgr`, `iactions`, `getpos`, `pager` |
| The display | `display` 3, `glyphs` 12, `symbols` 4, `botl` 5, `utf8map`, `windows` 3, and `win/tty` |
| Options and files | `options` 21, `cfgfiles` 4, `files` 17, `earlyarg` 3, `version`, `sys`, `calendar`, `hacklib`, `mdlib`, `rnd` |
| Wizard mode | `wizcmds` 5 |

Each task: read the diff of each function, change the Rust, port what the
change adds, run the differential tests of that area.

Exit: `just replay-sweep`, `just play-sweep`, `just move-sweep`,
`just item-sweep`, `just monster-sweep` and `just replay-compare` are
identical for every game.

### 5. Saved files

`save.c`, `restore.c`, `bones.c`, `sfstruct.c`, `sfbase.c`: the version
words in the header, the monster's new bit, the steed and engulfer ids at
a checkpoint, and reading 5.0.0 files as C 5.0.1 does.

Exit: the three save sweeps; and each file of the 5.0.0 corpus restored by
C 5.0.1 and by the port to the same game.

### 6. Upstream bugs

Each of the 102 entries is checked against 5.0.1: fixed (the code and the
entry change), still there, or changed. The fixes list is read for
behaviour that no comparison exercises.

### 7. Exit

- `just verify` on macOS, Linux arm64 and x86-64, and CI.
- The fuzz corpora and the benchmarks' baselines made again.
- `README.md`, `compatibility-baseline.md`, `compatibility.md`,
  `porting-plan.md` ("Following upstream 5.0.1" becomes history),
  `ARCHITECTURE.md`, `install.md`, `oracle-workflow.md`.
- Release 0.3.0.

## Decisions to make first

1. **Where the work lives while comparisons fail.** From phase 1 to the
   end of phase 5, `just verify` cannot pass, so `main` would be red in CI
   if the work were pushed as it goes. Recommended: the work goes to a
   bookmark `nethack-5.0.1`, pushed for safety and for CI to build it, and
   `main` moves to it in one step at the exit. It is the one case for a
   branch in this repository. The alternative is to keep it local until
   the exit, which leaves days of work on one machine.
2. **5.0.0 saves.** Recommended: the port reads them exactly where C 5.0.1
   does, and writes 5.0.1 files only.
3. **Added functions the port has no use for** (other platforms' ports,
   configuration it does not read): recorded as coverage exceptions with
   the reason, as for 5.0.0.

## Size and risks

Three to five working days with subagents, a task per group in phase 4.

- **Lua 5.5.1** is the unknown: a change in the language or in the order
  of table traversal would show in every level. Phase 2 comes before any
  gameplay for that reason.
- **Masked failures.** Until level generation is identical, no game
  comparison says anything. Phases 2 and 3 are serial; only phase 4 runs in
  parallel.
- **The glyph id cache** (`glyphs.c`) was rewritten: 9 functions removed,
  9 added, `parse_id()` changed by 260 lines.
- **What no comparison exercises.** A fix that the sweeps never reach is
  ported from the diff alone. Phase 6 lists those, so they can get a test.

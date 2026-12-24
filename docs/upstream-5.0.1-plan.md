# Moving the port to NetHack 5.0.1

Status: done on 2026-12-24 ([ADR 0020](adr/0020-move-to-nethack-5.0.1.md));
the "as done" sections at the end record each phase.
Tracked as NH-143, with a task per step (NH-146 to NH-164, label
`upstream-5.0.1`).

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
   `reference/`, with a manifest: `oracle/saves-5.0.0/`, made by
   `just save-corpus` on macOS and Linux. Phase 5 uses them.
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

## Decided

1. The work goes to the bookmark `nethack-5.0.1`, pushed as it goes, and
   `main` moves to it in one step at the exit.
2. The port reads 5.0.0 saves exactly where C 5.0.1 does, and writes 5.0.1
   files only.
3. Added functions the port has no use for are coverage exceptions, with
   the reason.

The corpus of phase 0 is a convenience and not the only way back: the
0.2.0 tag builds the 5.0.0 port, and upstream's 5.0.0 tag the C game.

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

## Phase 1 as done

Done on 2026-12-24 (NH-161), on the bookmark `nethack-5.0.1`.

### What moved

- **The pin.** `scripts/prepare-reference.sh` fetches `NetHack-5.0.1_Release`
  (`08eef34d8`) into `reference/NetHack-5.0.1`; the builds are
  `reference/build/<lane>-NetHack-5.0.1` and `<lane>-libnh-5.0.1`. Every
  script, recipe and path constant that named the reference moved with it
  (`src/lib.rs`'s `REFERENCE_DAT_DIR`, `crates/nethack-verification`,
  `benches/game.rs`, `naming-check.py`, `port-coverage.sh`, the compare
  scripts). The hints are `macOS.501` and `linux.501`. The 5.0.0 tree and
  its builds stay on disk, unused. `reference/tty-playground` and
  `reference/oracle` are shared by both versions' builds.
- **Not moved, on purpose.** `scripts/source-notices.py` still reads the
  5.0.0 tree, and the notices still say 5.0.0, until the port matches
  5.0.1. `compare-fedora.sh` compares with Fedora's 5.0.0 package. The
  options and score lines that carry a version (`suppress_alert:5.0.0` in
  `compare-tty.py`, `exchange-tty.py` and `compare-arguments.sh`) are test
  input that follows the port's version. CI needs no change: no workflow
  builds the reference.
- **Lua.** The C builds use the Lua 5.5.1 in NetHack's tree
  (`nhlua/lua/src/libnhlua.a`); no submodule is fetched. The port keeps
  Lua 5.4.8. The oracle tests link libnh and the port into one program, and
  both Luas have the same names, so the new patch 0006 renames every
  external name of C's Lua to `nhrs_` plus the name (a header included from
  `luaconf.h`, made from `nm` of `libnhlua.a`). The oracle build fails if
  `libnh.a` defines a Lua name without the prefix. `nethack-oracle-sys`
  links `libnhlua.a` instead of the port's Lua, and the four tests that call
  C's Lua directly (`des_extra`, `lua_limits`, `lua_obj`, `nhcore`) use the
  `nhrs_` names. They pass.
- **Upstream build bugs**, worked around in `build-shim-oracle.sh`:
  UB-106 (`macOS.501` makes `recover` need the removed `lua_support`; the
  oracle no longer builds `recover`) and UB-107 (`linux.501` makes `libnh.a`
  from `lib/lua/liblua.a`, which 5.0.1 never builds; the script copies
  `libnhlua.a` there). Both hints now put `date.o` in `libnh.a`, so the
  script stopped adding it.
- **Bindings.** bindgen needed nothing. 5.0.1 turns `u_conduct.reserved4`
  into `failed_wishes`; the oracle maps the port's `reserved4` onto it. The
  shim's supply code asks `Is_pseudoobj()` instead of comparing with
  `hands_obj`, which became `pseudoobj[pseudo_hands]`.

### The patches

| Patch | What it needed |
| --- | --- |
| 0001 libnh compat | 5.0.1 disables libnhmain.c's copy of `after_opt_showpaths()` itself (`#if 0`): that hunk went. The seed override and `NOSTATICFN` stay. |
| 0002 RNG trace | `RND()` now takes the remainder in `rng_mod()`, and `newgame()` opens with the reroll variables: both hunks re-made around them. |
| 0003 dump level, 0004 artifact table, 0005 fixed clock | applied as they were. |
| 0006 direction out of range | dropped: 5.0.1 takes the signs of a queued direction in `getdir()` (UB-067 fixed), so C no longer reads `dirchars[-1]`. |
| 0006 Lua names (new) | the `nhrs_` prefix for C's Lua, above. |

### The inventory

Run once on macOS against the 5.0.1 oracle. On Linux arm64,
`reference-build`, `oracle-lib` and `oracle-smoke` pass and the oracle
crates build; `just linux oracle-test` stops at the same first failure as
macOS. The x86-64 lane was not run.

| Command | Result |
| --- | --- |
| `just oracle-smoke` | passes (194 events; 196 with 5.0.0) |
| `just check` | fails at its first step, `naming-check`. Its other steps, run by hand, pass: fmt, clippy, `cargo test --all-targets`, the crates' tests, `source-notices.py`, shellcheck. |
| `just naming-check` | 38 problems. 9 name nothing in 5.0.1: `hands_obj` (4 places), `glyphid_cache`, `default_menu_cmds`, `MENU_FIRST_PAGE`, the macro `Maybe_Half_Phys`, and the macro `M` (no longer in `amiconf.h`). 29 are words that 5.0.1 now uses as C identifiers: `clip` 8, `probe` 6, `ref` 5, `usable` 4, `cheapest`, `clamp`, `justify`, `seq`, `xt`, `yt`. No exception was added. |
| `just check-data` | `nhdat`, `data/symbols` and `data/sysconf` (as a file and as generated) differ, then it stops: `fatal: path 'submodules/lua' does not exist in 'HEAD'` (the Lua pin check reads C's submodule; phase 2 replaces it). |
| `just gen-tables` | runs. `commands.rs` 126 lines (`#saveoptions` gone, `#wizthrowranges` added, the indexes after them move), `ids.rs` +3 (`BURNING_OIL`, `MON_EXPLODE`, `TRAP_EXPLODE`), `objects.rs` the three wand probabilities, `option_defaults.rs` `nap` false to true (the `timed_delay` option: `macOS.501` defines `TIMED_DELAY`). Restored for phase 2. |
| `just oracle-test` | clippy passes; nextest stops at the first failure. With `--no-fail-fast`: 114 tests, 74 pass, 40 fail: `makedog` 13, `vision` 6, `mkobj` 5, `makelevel` 4, `u_init` 3, `objnam` 2, `tables` 2, `cmd`, `objects`, `role`, `state`, and `nethack-oracle-sys` `layout` 1 each. |
| `just level-sweep 5` | fails for seeds 1 to 5. Seed 3: window 8, draw 9, C `rn2(8)` in `rndmonst_adj`, Rust `rn2(3)` at `species_choice.rs:304`. |
| `just dungeon-sweep 5` | passes: identical RNG traces and topology for 5 seeds of each role. |
| `just replay-compare` | fails: identical RNG traces (2,828 draws), window traces differ from event 15, the first map glyphs. |
| `just play-sweep 300 1 1` | fails the same way: seed 1, identical RNG traces (2,745 draws), window traces differ from event 15. |
| `just save-sweep 250 1 1` | fails in its first step, the same replay as `play-sweep`. |
| `just port-coverage` | fails: 10 markers name functions 5.0.1 removed: `earlyarg.c:dump_glyphids`, `glyphs.c:` `add_glyph_to_cache`, `dump_all_glyphids`, `fill_glyphid_cache`, `find_glyph_in_cache`, `find_glyphid_in_cache_by_glyphnum`, `init_glyph_cache`, `wizcustom_glyphids`, `muse.c:m_next2m`, `options.c:map_menu_cmd`. Counted without that check: 4,815 of 5,453 C functions (88.3%), 564 excepted, 74 missing, which are exactly the 74 functions 5.0.1 adds. 3 exceptions name removed functions: `cfgfiles.c:clear_ignore_errors_on_unmatched` (now `..._unmatch`), `glyphs.c:free_glyphid_cache`, `glyphs.c:glyphid_cache_status`. With 5.0.0 it was 4,825 of 5,392, 567 excepted, none missing. |

The first failures of the oracle tests, by file:

- `makedog`, `vision` (Arc, Pri, Wiz), and `makelevel` (special and all
  levels): C draws `rn2(2)` in `noncoalignment` where Rust draws `rn2(3)` or
  `rn2(100)` in `src/dungeon/init.rs`.
- `u_init` (Mon, Pri, Wiz): C draws `rn2(1000)` in the new
  `mkobj_otyp_from_oclass`.
- `mkobj`: `start_corpse_timeout` draws more; `mkobj(WAND_CLASS)` picks
  other wands (the probabilities).
- `vision` (Val, Sam, and `redraws_match_c`): glyph numbers differ.
- `objnam`: tin names ("tin of soup made from rothe meat") and
  `readobjnam("/")`.
- `tables`, `objects`, `role`: `objects[415]` (stasis); `ids.rs` is stale.
- `state`: `flags.nap`, on now that `macOS.501` defines `TIMED_DELAY`.
- `cmd`: `#saveoptions` has no key in C 5.0.1.
- `layout`: `critical_sizes[]` has the new `savefile_revision_level`.

### For the phases after this one

- Phase 2: when `vendor/lua` moves to 5.5.1, the two Luas could become one
  build again, which would make patch 0006 and the `nhrs_` names in the
  tests unneeded; keeping them costs nothing. `check-data`'s Lua check must
  compare versions, since C no longer pins a commit.
- Phase 4: the port's `Conduct::reserved4` is C's `failed_wishes`; the
  `#therecmdmenu` throw now throws (UB-067); `macOS.501` turns
  `TIMED_DELAY` on, which `macos.500` left off, so the macOS game gets the
  `timed_delay` option, on by default, as Linux already had.
- Phase 4 also clears the naming problems above, the 10 stale markers and
  the 3 stale exceptions, and gives the 74 added functions markers or
  exceptions.
- Phase 7: `README.md`, `install.md` (`just reference`, the hints' names),
  `CONTRIBUTING.md`, `ARCHITECTURE.md` and the issue template still say
  5.0.0 where they mean the reference; `compare-make-install.sh` installs
  where `linux.500` did, and `dirs-perms.501` may put it elsewhere.

## Phase 2 as done

Done on 2026-12-24 (NH-148 tables, NH-149 data files, NH-150 Lua).

- **Tables.** `just gen-tables` against 5.0.1: the three wand probabilities;
  `BURNING_OIL`, `MON_EXPLODE` and `TRAP_EXPLODE` from the generated ids in
  place of `explode.rs`'s own; `timed_delay` on by default, since both
  `.501` hints define `TIMED_DELAY`; `#saveoptions` gone (5.0.1 builds it
  only with `SAVECONFIG`, which fixes UB-098) and `#wizthrowranges` in the
  command table. `MON_PARKED`, `TERRAIN_FALLOUT_MASK` and the
  `mtimed_sleep` bit came in as constants and a field only, for the phases
  that use them. `--dumpenums` prints what 5.0.1 prints, with the third
  field of the enum tables (`just gen-enum-names`).
- **Data files.** The members of the 5.0.1 C build's `nhdat` and its
  `symbols` and `sysconf`: the Tourist quest retold, the Monk's locate
  level, a themed room of meat, two tutorial lessons, Fort Ludios and
  Medusa fixes, typos in the encyclopedia and the history; otherwise header
  comments and the build options. The port accepts sysconf's new
  `MAX_REROLL_RATE`. C 5.0.1 has no Lua submodule, so `check-data` compares
  the version in `lua.h` instead of a commit.
- **Lua.** `vendor/lua` builds Lua's tag `v5.5.1` (`7579fc9d`) into
  `target/lua-5.5.1`. C's `nhlua/lua` is the same release; its only local
  changes make `lua_error()` noreturn and reorder an include, which changes
  nothing Lua does. The bindings follow the 5.5 headers: `lua_newstate()`
  takes a seed, which C and the port set to 0 so that `pairs()` keeps C's
  order; `lua_Debug` and `LUA_REGISTRYINDEX` changed, and a test pins the
  layout. `nhlua.c`'s changes followed: the version from the headers (the
  first `#version` of a game no longer draws two random numbers), the `u`
  table's coordinates read as `int16`, and the tutorial's note on AC. The
  gitlink of `vendor/lua` still names `v5.4.8`, since jj cannot move it;
  `build-lua.sh` refuses the old checkout until it moves.

## Phase 3 as done

Done on 2026-12-24 (NH-162), in five commits.

- **The dungeon's alignment.** `init_dungeon_dungeons()` stores it, and
  `align_shift()` and `sp_amask_to_amask()` use it: random monsters, altars
  and temples follow it. Fixes UB-008, UB-016 and UB-018.
- **Objects.** `mkobj()` picks a type first with the new
  `mkobj_otyp_from_oclass()`; corpses turn tainted at 100 turns, not 50;
  Riders revive later; statues and corpses that level scripts name with a
  gendered monster keep the gender. `des.object()` no longer returns an
  object that merged into a monster's inventory (UB-010 fixed), so
  `stack_object()` returns the stack the object ended in.
- **Special levels.** The way out of a closed level, a temple's altar, and
  flipped long worms, as `sp_lev.c` and `mkroom.c` now do.
- **Monsters on liquids.** The new `maybe_set_terrain_effects()` and
  `terrain_effects()`: a shapeshifter that takes a form unable to cross
  water or lava meets it at the monsters' next move. The oracle tests of
  special levels found it (a vampire on Baalzebub's level).
- **New games.** `ini_inv()` picks a random item's type without making the
  object, `newgame()` limits rerolls by `MAX_REROLL_RATE`, and the status
  lines wait until there is something worth saving.

## Phase 4 as done

Done on 2026-12-24, a task per group of the table above, in parallel
workspaces, then joined.

| Group | Task | What changed for a player, in short |
| --- | --- | --- |
| Monsters | NH-151 | Forms undone mid-change, timed sleep against blinding light, fewer summoned insects, fleeing monsters hemmed in by others, pyrolisk eggs, zombie corpses refused by pets, the parked vault guard, revived monsters on water or lava, digestion, catching while unconscious, erinyes' level, shapeshifters killed by changing back |
| Traps and terrain | NH-152 | Boxes known untrapped, the exploding chest's death, Sokoban's rolling boulders, iron shoes on a steed, lava burning up to four items in use, the iron ball and regions, drawbridges and long worms, vanishing engravings, swarmed trees, an exploding bag of holding |
| Magic | NH-153 | Wish counting (`tally_wish()`, the conduct's `failed_wishes`), wands destroyed mid-zap, probing eggs, "your" pet, revived ghosts' names, a new T-shirt text, long worms of a given length in wizard mode, spellbooks destroyed mid-study, level gain while polymorphed, explosions' names |
| Things | NH-154 | New wish spellings, container names in looting, tipping and stashing prompts, throwing ranges (`calc_othrow_ranges()`), the aklys's tether, stethoscopes on mimics, the shopkeeper's "my", lock picks, naming artifacts, zombie corpses' rot, corpses told apart by gender, objects that merge on landing |
| Shops | NH-155 | Entering an untended shop keeps the shop you were in, item symbols in the pay menu, price changes look through shopkeepers one at a time, the deaf hero's "signs" |
| Moving and the turn | NH-156 | The conduct screen's failed wishes, the menu of what to do at a spot, rebinding keys, the magic portal's unset destination, wizard-mode level teleport by file name, `quest.lua` loaded once a game, silent monsters, Minetown's extent, swapping with a pet, checkpoints only after something worth saving |
| The display | NH-157 | Glyph names for `SYMBOLS` (the glyph id cache gives way to a name index), the aklys's tether drawn only where seen, status highlights, symbol sets, the dumplog's file creation, menu keys, and the terminal's resizing, messages and colors |
| Options and files | NH-158 | The version 5.0.1 everywhere a player sees it (not yet in saved files), `--dumpglyphnames`, `--showpaths` naming the commit, opening the player's files with the player's rights (`hackperm.c`), `timed_delay` on, `mention_decor` read again after the tutorial, `menu_tab_sep` in more menus |
| Wizard mode | NH-159 | `#wizthrowranges` (it panicked before), `#wizcustom`'s columns, `#wizloadlua` and `#wizloaddes` file names, `#wizmakemap` |

Upstream bugs fixed by 5.0.1, whose bug-compatible code went where the
port had any: UB-006, UB-007, UB-029, UB-034, UB-035, UB-041, UB-046,
UB-066 (for the hero), UB-067, UB-068, UB-069, UB-075, UB-077, UB-091,
UB-096, UB-099, UB-101 and UB-103, half of UB-072, and the comparison of
UB-028. New in 5.0.1, and
ported faithfully: UB-108 to UB-112.

The groups added two ports each of `says()`, `my_your()` and
`strsubsti()`, joined into one each when the groups came together. Then
NH-164 cleared what the phase 1 inventory listed for this phase: the
naming problems (renamed, no exception added), the 10 stale markers and 3
stale exceptions, and markers or exceptions for the functions 5.0.1 adds.
It also ported `savelev_core()`'s purge of dead monsters when a level is
only freed (entering the endgame just after a kill reported a
`dmonsfree` error), and `add_menu_cmd_alias()`'s table of menu keys. New
item scenarios reach on 5.0.1 what the 5.0.0 ones no longer reach, since a
seed now gives another first level and starting kit; the old ones stay.

The checks at the end of the phase, on macOS only (the Linux lanes were
not run):

| Command | Result |
| --- | --- |
| `just level-sweep`, `just dungeon-sweep` | identical for every seed |
| `just replay-sweep`, `just look-sweep`, `just move-sweep` | identical |
| `just monster-sweep` | 87 of 87 |
| `just play-sweep` | 598 of 598 |
| `just item-sweep` | every group identical |
| `just feature-sweep` | the supplied play 1,365 of 1,365, after the purge in `savelev_core()` |
| `just endings` | 88 of 88 |
| oracle tests | all but `layout` (`critical_sizes[]` gains the save revision, phase 5) |
| `just check-data` | passes (phase 2's exit) |
| `just port-coverage` | 4,879 of 5,453 C functions (89.5%), 567 excepted; the 7 missing are save functions, for phase 5 |

## Phase 5 as done

NH-163. What C 5.0.1 does with 5.0.0 files, found in the code
(`version.c:check_version()`, `patchlevel.h`) and by experiment: saves and
bones are accepted silently, since `VERSION_COMPATIBILITY` is 5.0.0 and the
critical bytes are equal. The port does the same and writes 5.0.1 files.

- The version word is `0x05000100` (`--version:dump` prints `05000100`), and
  the last critical byte is the new save revision level, 0. `revision.c`
  converts structs from an older revision; there is none yet, so it is a
  coverage exception.
- A level keeps the time it was left across save and restore (the one byte
  of a saved level that differed), and what is counted from it: a level's
  stasis and a pet's hunger.
- `getlev()` places the floor's objects after the monsters (UB-047 fixed;
  it brought UB-115), the hero's name is read through a local buffer
  (UB-081 fixed), monsters from bones start with no movement, the codec
  carries `mtimed_sleep`, and a checkpoint writes the steed's and the
  engulfer's ids.
- `dosave0()` now names the save file again, which drops the `.e` of a
  panic save (UB-114, ported faithfully).
- `just restore-corpus`, part of `verify-saves`: each restore point of
  `oracle/saves-5.0.0` is restored by C 5.0.1 and by the port, and the two
  games compared.

## Phase 6 as done

NH-160. Each of the 112 entries of `upstream-bugs.md` was checked against
5.0.1: 79 are still there, 29 are fixed (3 of them in part: UB-028, UB-066,
UB-072), UB-100 changed, 3 had been withdrawn. The port reproduces no bug
that 5.0.1 fixed. Of the 281 lines of `doc/fixes5-0-1.txt`, 124 concern
code the port has and are ported, 153 do not apply (other window ports,
build, documentation, code compiled out), and 4 were save code, done in
phase 5. The move found UB-106 to UB-116 in 5.0.1 itself.

## Phase 7 as done

NH-164. The notices of the Rust files are written from the 5.0.1 sources,
and the documents and the scripts' test input say 5.0.1 and Lua 5.5.1.
`compare-fedora` is parked: Fedora still packages 5.0.0.

Three differences showed only once the whole of `just verify` ran:

- A mimic the hero has looked at closely keeps a flag in its appearance,
  which `#chat` and `#untrap` did not mask off as C's `M_AP_TYPE()` does;
  5.0.1's message for silent monsters made it show.
- On Linux, where C writes a dumplog, a wizard's death sent one more status
  update than the port: `loot_xname()` sets `something_worth_saving` again
  (UB-116), and 5.0.1's `bot()` asks for it.
- A seed chosen on macOS for a wand scenario did not reach its message on
  Linux; `shock.Val-1` does not depend on the starting kit.

`just verify` on the last commit of the work, 2026-12-24:

| Lane | Result |
| --- | --- |
| macOS arm64 | passes: oracle tests 115 of 115, save sweeps 130 of 130 three times, 12 of 12 games exchanged, 84 of 84 restore points, 88 of 88 endings |
| Linux arm64 (Docker) | passes: the same, with 80 of 80 restore points |
| Linux x86-64 (kidoni, Podman) | passes |

`just port-coverage`: 4,881 of 5,453 C functions (89.5%), 572 excepted,
none missing.

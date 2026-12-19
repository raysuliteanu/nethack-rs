# Porting checklist

The work items of the [porting plan](porting-plan.md), one line each. The
plan has the details, the reasons and the verification for every item; read
the linked phase before starting an item.

## How to use this file

- **IDs** are `phase.item` or `phase.item.subitem` and match the numbered
  lists in the plan: `3.4` is Phase 3, item 4; `0.1.2` is Phase 0, item 1,
  subitem 2. IDs never change. A new item is appended at the end of its list
  here and in the plan; a dropped item keeps its line, struck through, with
  the reason.
- **States**: `[ ]` to do, `[x]` done. While an item is being worked on, add
  `(in progress: <branch or change id>)` at the end of its line, and remove
  it if the work is abandoned.
- **Done** means the item's verification in the plan passes. Tick the box in
  the same commit as the work.
- **Exit items** (`N.exit`) are ticked only when the phase's exit criterion
  passes on every lane. The Linux x86-64 lane runs only in CI, so until CI
  has passed, write `(awaiting x86-64 CI)` instead of ticking.
- **Order**: work through phases in order unless the plan's
  [dependencies](porting-plan.md#phase-dependencies) allow otherwise. Within a
  phase, items can be done in any order that their dependencies allow.

## [Phase 0: Verification infrastructure](porting-plan.md#phase-0-verification-infrastructure)

- [x] 0.1 In-process oracle harness
  - [x] 0.1.1 Patched libnh as a test-only static library
  - [x] 0.1.2 `bindgen` bindings for the needed C headers
  - [x] 0.1.3 One process per oracle test (`cargo nextest`)
  - [x] 0.1.4 Helpers to set up C state from `Game`, call C, compare state and RNG trace
  - [x] 0.1.5 Existing hard-coded C vectors come from the harness
- [x] 0.2 Level comparison
  - [x] 0.2.1 `dump_level` oracle hook (patch 0003)
  - [x] 0.2.2 Rust `dump_level`, `just level-compare`, `just level-sweep`
- [x] 0.3 Replay comparison (keystroke scripts, window and RNG traces, state dumps)
- [x] 0.4 Quality tooling
  - [x] 0.4.1 `just check-miri`
  - [x] 0.4.2 `just check-asan`
  - [x] 0.4.3 Pinned nightly for Miri and ASAN
  - [x] 0.4.4 `proptest` invariants in `just check`
- [x] 0.5 `just verify`, and the x86-64 CI workflow runs it
- [x] 0.exit Harness reproduces `generate_stairs` from C state; `just verify` passes on every lane

## [Phase 1: Core primitives and static data](porting-plan.md#phase-1-core-primitives-and-static-data)

- [x] 1.1 Integer semantics: `rn2(i32)`, `Coordxy`/`XInt8`/`XInt16` aliases
- [x] 1.2 Remaining `rnd.c`: `rnl`, `rne`, `rnz`, display RNG helpers, `shuffle_int_array`
- [x] 1.3 Static tables (ADR 0006 first)
  - [x] 1.3.1 `objects[]`
  - [x] 1.3.2 `mons[]`
  - [x] 1.3.3 Artifacts, roles, races, genders, alignments, symbol sets
- [x] 1.4 `hacklib.c`, `strutil.c`, `calendar.c` helpers
- [x] 1.5 `decl.c` state groups in `Game`: `flags`, `iflags`, `context`, `moves`
- [x] 1.6 Id allocation: `next_ident()`
- [x] 1.7 Reproduce each lane's `qsort()` order for tied comparisons (UB-002, ADR first)
- [x] 1.exit Every table entry matches C; `rnd.c` fully covered

## [Phase 2: New-game prelude](porting-plan.md#phase-2-new-game-prelude)

- [x] 2.1 `o_init.c:init_objects()`
- [x] 2.2 `role.c`: `role_init()` and its checks
- [x] 2.3 `newgame()` steps before `init_dungeons()`, in C order
- [x] 2.4 Oracle and Rust driven from `NETHACK_ORACLE_SEED`
- [x] 2.5 Remove the `init_dungeons` RNG reset (patch 0001, reset table)
- [x] 2.exit `dungeon-sweep` with no reset: 13 roles × 200 seeds

## [Phase 3: Object and monster model](porting-plan.md#phase-3-object-and-monster-model)

- [x] 3.1 Id-keyed stores and intrusive lists (`nobj`, `nexthere`, `cobj`, `nmon`)
- [x] 3.2 `struct obj` and `struct monst`, with recorded C layouts
- [x] 3.3 `mondata.c`
- [x] 3.4 `mkobj.c`
- [x] 3.5 `makemon.c`
- [x] 3.6 `worn.c` (creation-time needs)
- [x] 3.7 Lua object references (`nhlobj.c`)
- [x] 3.exit `mksobj`, `mkobj`, `makemon` match C for every object class and monster

## [Phase 4: Complete level generation](porting-plan.md#phase-4-complete-level-generation)

- [x] 4.1 Ordinary levels
  - [x] 4.1.1 `makelevel()` paths, themed rooms, `makerooms()` with Lua callbacks
  - [x] 4.1.2 Vaults, niches, iron-bar walls
  - [x] 4.1.3 Special rooms (shops, zoos, temples, and the rest)
  - [x] 4.1.4 Fill: traps, fountains, sinks, altars, graves, gold, boulders, objects, monsters
  - [x] 4.1.5 Themed rooms that need other subsystems: buried objects and containers (Buried treasure, Buried zombies), gas clouds (Cloud room), `obj.new()` by name (Water-surrounded vault)
- [x] 4.2 Mazes and maps (`mkmaze.c`, `mkmap.c`)
- [x] 4.3 Special levels
  - [x] 4.3.1 `des.*` API, one script group at a time:
    - [x] `minefill`
    - [x] `oracle`
    - [x] `bigrm-*`
    - [x] `soko*`
    - [x] `minetn-*`
    - [x] `castle`
    - [x] `medusa-*`
    - [x] `valley`
    - [x] Quest levels
    - [x] Gehennom levels
    - [x] Planes
    - [x] Tutorial
  - [x] 4.3.2 Selections (`nhlsel.c`, `selvar.c`)
  - [x] 4.3.3 Special-level post-processing
- [x] 4.4 `level_finalize_topology()`
- [x] 4.5 Lua memory and instruction limits
- [x] 4.6 `goto_level` without play, to build a full dungeon
- [x] 4.exit `level-sweep` passes for every special level and depth, 200 seeds

## [Phase 5: A complete new game](porting-plan.md#phase-5-a-complete-new-game)

- [x] 5.1 `u_init.c`
- [x] 5.2 `attrib.c` and `exper.c` init
- [x] 5.3 `artifact.c` init
- [x] 5.4 Persistent Lua state and `nhcore.lua` (ADR 0008 first)
- [x] 5.5 Starting pet, welcome messages, vision and display init
  - [x] 5.5.1 `newgame()` sequence through `mklev()` and `u_on_upstairs()`
  - [x] 5.5.2 Starting pet (`makedog()`)
  - [x] 5.5.3 RNG sequence and state to the first keystroke
  - [x] 5.5.4 Vision init and `vision_recalc()`
  - [x] 5.5.5 The first map: glyphs, `newsym()`, `docrt()`, `flush_screen()`
  - [x] 5.5.6 Messages, the legacy text and the status line
- [x] 5.6 `WindowPort` covers every call up to the first input
- [x] 5.exit Replay matches to the first keystroke for every role, race and alignment

## [Phase 6: Display, vision and messages](porting-plan.md#phase-6-display-vision-and-messages)

- [x] 6.1 `vision.c`
- [x] 6.2 `display.c` and `glyphs.c`
- [x] 6.3 `pline.c`
- [x] 6.4 `botl.c`
- [x] 6.5 `windows.c` and `getpos.c`
- [x] 6.6 `objnam.c` text
- [x] 6.exit Replay matches for look (`:`, `;`) and inventory (`i`) scripts, every role (moving is 7.1)

## [Phase 7: The move loop and the hero's actions](porting-plan.md#phase-7-the-move-loop-and-the-heros-actions)

- [x] 7.1 Loop and movement (`allmain.c`, `cmd.c`, `hack.c`, `do.c`)
- [x] 7.2 Time (`timeout.c`, `light.c`, `region.c`, `track.c`)
- [x] 7.3 Inventory and objects (`invent.c`, `pickup.c`, `do_name.c`, `engrave.c`)
- [x] 7.4 Using items
  - [x] 7.4.1 `do_wear.c`, `wield.c`, `worn.c`
  - [x] 7.4.2 `eat.c`, `potion.c`
  - [x] 7.4.3 `read.c`, `write.c`, `spell.c`
  - [x] 7.4.4 `zap.c` (hero side)
  - [x] 7.4.5 `apply.c`, `weapon.c`
- [x] 7.5 Hero state (`attrib.c`, `exper.c`, luck, alignment)
- [x] 7.exit Monster-free replay scenarios pass for each milestone

## [Phase 8: Monsters and combat](porting-plan.md#phase-8-monsters-and-combat)

- [x] 8.1 `mon.c`
- [x] 8.2 `monmove.c`
- [x] 8.3 Combat: `uhitm.c`, `mhitu.c`, `mhitm.c`, `mthrowu.c`
- [x] 8.4 `muse.c`, `mcastu.c`, `steal.c`
- [x] 8.5 Pets: `dog.c`, `dogmove.c`
- [x] 8.6 Special monsters: `shk.c`, `priest.c`, `vault.c`, `minion.c`, `wizard.c`, `worm.c`, `were.c`, `mplayer.c`
- [x] 8.7 Generation over time
- [x] 8.8 Replays that eat monsters: the powers and other effects ported
  in 7.4.2 that no monster-free replay reaches
- [x] 8.exit Long replays match for 200 seeds × every role

## [Phase 9: Everything else in the game](porting-plan.md#phase-9-everything-else-in-the-game)

- [x] 9.1 Traps and terrain: `trap.c`, `dig.c`, `lock.c`, `dbridge.c`, `fountain.c`, `sit.c`
- [x] 9.2 Physical actions: `dokick.c`, `dothrow.c`, `ball.c`, `steed.c`, `teleport.c`, `explode.c`
- [x] 9.3 Self and divine: `polyself.c`, `pray.c`, `artifact.c`, `music.c`, `sounds.c`
- [x] 9.4 Information: `detect.c`, `pager.c`, `insight.c`, `rumors.c`, `quest.c`, `questpgr.c`
- [x] 9.5 Wizard mode: `wizcmds.c`
- [x] 9.6 Replays that use wished-for items: what 7.4.5 ported that no
  level 1 map has
- [x] 9.exit Every gameplay file fully covered; replays cover Gehennom, quest and endgame;
  2,600 games with unusual items and monsters match on fresh seeds

## [Phase 10: Persistence and end of game](porting-plan.md#phase-10-persistence-and-end-of-game)

- [x] 10.1 ADR 0009: codec design
- [x] 10.2 Save file header and version checks
- [x] 10.3 Save and restore
  - [x] 10.3.1 `sfstruct.c`, `sfbase.c`
  - [x] 10.3.2 `save.c`, `restore.c`
  - [x] 10.3.3 `files.c`
- [x] 10.4 Bones
- [x] 10.5 Save and bones fixtures, all four directions
- [x] 10.6 End of game: `end.c`, `rip.c`, `topten.c`, livelog, dumplog
- [x] 10.exit All fixture directions pass; C/Rust alternating replay matches

## [Phase 11: The drop-in binary](porting-plan.md#phase-11-the-drop-in-binary)

- [x] 11.1 Unix startup sequence
- [x] 11.2 Configuration: `options.c`, `cfgfiles.c`, `sys.c`
- [x] 11.3 DLB data files and `HACKDIR`
- [x] 11.4 tty window port (ADR 0010 first)
- [x] 11.5 Mail: record the `NOMAIL` decision
- [x] 11.6 `just install`
- [x] 11.exit Rust binary runs in a C 5.0.0 playground with no visible difference

## [Phase 12: Hardening and release](porting-plan.md#phase-12-hardening-and-release)

- [x] 12.1 Fuzzing
- [x] 12.2 Long-run differential soak
- [x] 12.3 Benchmarks against C
- [x] 12.4 tty byte stream comparison
- [x] 12.5 Documentation
- [x] 12.6 Unsafe audit
- [ ] 12.7 Release (awaiting the push and the v0.1.0 tag)
- [x] 12.8 A separate playground for variable files (`VAR_PLAYGROUND`)
- [x] 12.9 Directories in the configuration (`NOCWD_ASSUMPTIONS`)
- [ ] 12.10 A standalone build: `git clone` and `just install`, without `reference/` (awaiting the standalone CI job)

# Porting plan

This plan covers the work left after the initial groundwork: dungeon
topology, part of `mklev()`, the RNG, the Lua engine core and the `Game`
context. It follows the C dependency order. Each phase ends with a comparison
against the pinned C engine that must pass on every lane (macOS arm64, Linux
arm64 and Linux x86-64; [ADR 0005](adr/0005-platform-lanes.md)) before the
next phase depends on it.

Progress is tracked in [porting-checklist.md](porting-checklist.md). Its item
IDs follow the numbered lists here (`3.4` is Phase 3, item 4), so new items
are appended at the end of a list, never inserted, and nothing is
renumbered.

Related documents:

- [ADR 0001](adr/0001-porting-strategy.md): clean-room rewrite with a C
  oracle.
- [ADR 0005](adr/0005-platform-lanes.md): what "drop-in" covers, and the
  platform lanes.
- [ADR 0004](adr/0004-game-state-model.md): the `Game` context and
  id-linked stores.
- [compatibility-baseline.md](compatibility-baseline.md): pins, oracle
  recipes and RNG reset boundaries.
- [upstream-architecture.md](upstream-architecture.md): the C engine
  layout this plan follows.

## Where the port stands

All 12 phases are complete; what remains is listed under
[After parity](#after-parity).

| Area | State |
| --- | --- |
| RNG (`rnd.c`) | Done; both streams, call tracing, matches C |
| Static tables and helpers | Done; `objects[]`, `mons[]`, roles and races, `hacklib.c`, `strutil.c`, `calendar.c`; each lane's `qsort()` order |
| New-game prelude | Done; `init_objects()`, `role_init()` and dungeon topology, no RNG reset, 13 roles × 200 seeds |
| New game | Done; `newgame()` to the first input request: hero, inventory, skills and spells, artifacts, the starting pet, vision, the first map, the welcome and legacy texts and the status line; every role, race, gender and alignment matches C (`just replay-sweep`) |
| Objects and monsters | Done; id-keyed stores, `mksobj`, `mkobj`, `makemon` with inventories and worn armor, `mondata.c` |
| Lua engine | Sandbox with C's memory and instruction limits, the whole `des.*` API, `selection.*`, the `obj` API and the `nh.*` functions level scripts use; each dungeon's themed-room state kept between levels; the persistent `nhcore.lua` state (ADR 0008) |
| Level generation | Done; every level of every dungeon matches C for 200 seeds: 15,556 levels made one at a time (every role's quest), and a whole dungeon built in one game by `goto_level()`'s level-building half (`just level-sweep`) |
| Game state | `Game` with the RNG, topology, level, hero, options, default key bindings, object and monster types and stores, migrating monsters and objects, timers, light sources and artifacts; freeing a level as `savelev()` does |
| Display, vision and messages | Done; `vision.c`, `display.c` with the glyph map and the built-in symbol sets, `pline.c`, `botl.c`'s status line, `objnam.c`'s names, `getpos.c`; the commands that take no time (`:`, `;`, `i`) match C for every role, race, gender and alignment (`just look-sweep`); option-driven parts are left to Phase 11.2 |
| Monsters and combat | Done; monster turns, combat both ways and between monsters, missiles, item use, spells, theft, pets, shops, priests, vault guards, worms, shapechangers and random generation match C in 5,000-command games of a bot for 200 seeds × 13 roles, and in fixed scripts (`just play-sweep`, `just monster-sweep`); what is left to later phases is listed under Phase 8 |
| The hero's actions | Done; the move loop, movement, travel and stairs, timers, inventory and containers, and wearing, eating, drinking, reading, casting, zapping and using tools match C in scripted replays (`just move-sweep`, `just item-sweep`); what each milestone left to later phases is listed under Phase 7 |
| Everything else in the game | Done; traps, digging, liquids, kicking, throwing, riding, punishment, prayer, offerings, artifacts, instruments, detection, lookups, enlightenment, the quest, the endgame and wizard mode match C in games of a bot that start in unusual states, for 200 seeds × 13 roles, and in fixed scripts that visit Gehennom, the Quest and the endgame (`just supplied-sweep`, `just feature-sweep`); what is left to later phases is listed under Phase 9 |
| Persistence and end of game | Done; saves, bones, level files and score files in C's formats (ADR 0009), compressed with each lane's program; games and bones move both ways between Rust and the C tty game (`just exchange-tty`), long games that C and Rust take turns to play match C's (`just save-sweep`, `just long-save-sweep`), and so do the ways to end a game (`just endings`); what is left to later phases is listed under Phase 10 |
| Window port | `WindowPort` with menus, `yn_function` and `getlin`, a headless capture that ends the run when its input does (ADR 0011), and C's tty port on ncurses (ADR 0010) |
| The program | Done on macOS arm64, Linux arm64 and Linux x86-64; startup, the command line, the options file, `NETHACKOPTIONS` and `sysconf`, the data archive, hangups and failures, mail on Linux, and `just install` into a C playground; the C tty game and the port show the same screens under the same seeds, with saves restored across them, on macOS and Linux arm64 (`just compare-tty`) |
| Oracle | In-process oracle (`crates/nethack-oracle`, one process per test), process-level shim oracle for replays, level and replay comparison, `just verify` on macOS arm64, Linux arm64 and Linux x86-64 (CI) |
| Hardening | The options parser, the save and bones readers and the Lua API are fuzzed (`just fuzz`); bot games on new seeds every night (`just soak`); benchmarks against C (`just bench-compare`); the terminal output matches C's byte for byte (`just compare-tty --bytes`, ADR 0014); C's `VAR_PLAYGROUND` and `NOCWD_ASSUMPTIONS` layouts, Homebrew's and Fedora's packages and a stock `make install` (`just compare-tty-var`, `just compare-nocwd`, `just compare-fedora`, `just compare-make-install`); the unsafe code audited ([unsafe-audit.md](unsafe-audit.md)); `just install` from a clone, with no C build (ADR 0015, the `standalone` CI job) |
| Coverage | 4,825 of 5,392 C functions of the game and the Unix tty build have markers, and the other 567 need none, with the reason for each (`just port-coverage`) |

The port covers about 250,000 lines of C in `src/`, plus about 9,500 lines
of Unix and tty code in `sys/unix` and `win/tty`, and runs the 131 Lua
scripts in `dat/` unchanged.

## Rules that apply to every phase

- **Order is behaviour.** Port functions in C evaluation order, including
  argument evaluation, list walks and early returns. Every ported function
  gets a `/// C: file.c:function()` marker.
- **A comparison passes only when both the state and the RNG trace match**
  (ADR 0001). A new comparison scenario gets a `just` recipe and a seed sweep.
- **The reset table shrinks and never grows silently.** Any new RNG reset
  boundary in an oracle patch is added to the table in
  `compatibility-baseline.md` together with its removal condition.
- **Save layout is designed when a struct is ported, not later.** When a
  struct that C saves (`struct obj`, `struct monst`, `struct rm`,
  `struct you`, `struct flag`, and so on) is first ported, record its C layout
  (size, field offsets, padding) and add an in-process test that checks it
  against the C `sizeof`. The codecs themselves come in Phase 10.
- **Data stays C-shaped.** Fixed capacities (`MAXNROFROOMS`, `ROWNO`,
  `COLNO`, `BUFSZ`, inventory letters) and integer widths follow C (review
  §4.5 and §4.6).
- **Text is not cleaned up.** Messages, pluralization and prompts are ported
  byte for byte.
- **New architecturally significant choices get an ADR.** Those expected are
  listed in the phase that needs them.
- **Every lane stays green.** Run the phase's comparisons natively and with
  `just linux`, try them with `just linux-x86` before pushing, and add them to
  the x86-64 CI workflow, before marking a phase done.

## Phase 0: Verification infrastructure

Goal: every later phase can compare a C function and its port from the same
state, in one process, and can compare whole levels and whole games.

1. **In-process oracle harness** (ADR 0001, item 2):
   1. Build the patched libnh as a static library for tests only (a
      `nethack-oracle-sys` crate or a test-only feature). It must never be a
      dependency of the shipped binary.
   2. Generate bindings for the C headers the tests need (`bindgen` over
      `include/hack.h`). The generated layouts also give the struct sizes
      and offsets that the save rule above checks.
   3. Isolate C global state per test. libnh cannot be re-initialized safely,
      so run each oracle test in its own process. `cargo nextest`'s
      process-per-test model is the simplest option.
   4. Add helpers that seed both RNGs, set up C state (`svl.level`, `u`,
      `svr.rooms`) from a Rust `Game`, call one C function, then compare state
      and the RNG trace with the Rust port.
   5. Port the existing unit tests that hard-code C-generated vectors (stairs,
      `create_room` bounds, door masks) to draw their expected values from the
      harness, so the expected values have a recorded source.
2. **Level comparison** (review item 10):
   1. Add a `dump_level` oracle hook (patch 0003) that writes `svl.level`
      terrain, flags, rooms, doors, stairs, and later objects, monsters and
      traps, in a stable text format.
   2. Add a matching Rust `dump_level` binary, plus `just level-compare` and
      `just level-sweep` recipes that compare the RNG trace first and the
      dump second.
3. **Replay comparison** for later phases: drive both engines with the same
   seed and keystroke script, and compare the window-port event trace, the RNG
   trace and periodic state dumps. Extend `oracle/shim_oracle.c` to accept a
   script file, and add a Rust driver that uses `HeadlessWindowPort`.
4. **Quality tooling**. Miri and ASAN are slow and need a
   nightly toolchain, so they are separate recipes that `just check` does not
   run:
   1. `just check-miri`: Miri over the pure-Rust modules (rng, level,
      roomgen, corridor). Miri cannot run code that calls into Lua, so those
      tests are skipped under `cfg(miri)`.
   2. `just check-asan`: AddressSanitizer over the Lua FFI tests
      (`-Zsanitizer=address`; without `-Zbuild-std`, whose ASAN binaries
      crash on aarch64 Linux with the pinned nightly).
   3. Both use a nightly pinned by date (for example `nightly-2026-11-15`)
      with the `miri` and `rust-src` components, named in the recipes, so
      `rust-toolchain.toml` keeps pinning the stable toolchain that
      `just check` uses.
   4. Add `proptest` for invariants that do not need the oracle: rectangle
      splitting, `somexy` bounds, terrain predicates. These run in
      `just check`.
5. **CI-equivalent recipe**: `just verify` runs `check`, `check-miri`,
   `check-asan`, then the comparisons: `dungeon-sweep`, `oracle-test`,
   `level-sweep` (from Phase 4, which builds every level), `oracle-smoke`
   and `port-coverage`. The x86-64 CI workflow
   switches to `verify`, and its image adds the pinned nightly. Locally,
   `just check` stays the fast loop; `just verify` and `just linux verify` run
   the full set before a phase is marked done.

Exit: the harness reproduces one existing Rust test (`generate_stairs`) from C
state on every lane, and `just verify` passes on every lane.

## Phase 1: Core primitives and static data

Goal: the base layer that everything else uses is exact.

1. **Integer semantics** (review §4.5): decide on `rn2(i32)` with C's
   non-positive behaviour, and add type aliases `Coordxy`, `XInt8` and
   `XInt16` for `coordxy`, `xint8` and `xint16` (5.0.0 has no `xchar`).
   Record the decision as an inline Y-statement, or as an
   ADR if it changes many signatures.
2. **Remaining `rnd.c`**: `rnl` (luck-adjusted), `rne`, `rnz`, the display
   RNG helpers (`rn2_on_display_rng`), and `shuffle_int_array`.
3. **Static tables**:
   1. `objects[]` (`objects.h` and `objclass.h`): about 450 entries with
      names, descriptions, classes, probabilities, weights, materials and
      oc_* flags.
   2. `mons[]` (`monst.h` and `permonst.h`): about 380 entries with
      attacks, resistances and M1/M2/M3 flags.
   3. Artifacts (`artilist.h`), roles, races, genders and alignments
      (`role.c` tables), and the `drawing.c` and `symbols.c` default symbol
      sets.

   **ADR 0006: how static tables are produced.** The options are to
   hand-transcribe the tables, or to generate them at build time from the
   pinned headers. Either way, an oracle test compares every field of every
   entry with the C tables through the bindings.
4. **`hacklib.c` and `strutil.c`**: string helpers (`an`, `s_suffix`,
   `upstart`, `makeplural` belongs to `objnam.c` but is often needed early),
   `dist2`, `distmin`, `sgn`, `isok`, and the calendar helpers in
   `calendar.c` (phase of the moon, Friday the 13th, night). The calendar
   helpers take an injectable clock so tests are deterministic.
5. **`decl.c` state**: fill out `Game` with the `flags`, `iflags`,
   `context` (`svc.context`) and `gm.moves` groups. Leave their defaults as
   `options.c` sets them, and leave the parsing to Phase 11.
6. **Id allocation**: `next_ident()` (`context.ident`), which objects and
   monsters share.
7. **C library `qsort()` order** (upstream bug UB-002): comparators such as
   `mkroom_cmp()` can tie, and C leaves the order of equal elements to each
   lane's `qsort()`. Decide in an ADR how the port reproduces it per lane
   (for example by porting each libc's algorithm), list every `qsort()`
   call that can tie, and remove the tie skip from `make_rooms_matches_c`.

Exit: table comparisons pass for every entry, and `rnd.c` coverage is 15 of
15.

## Phase 2: New-game prelude

Goal: remove the `init_dungeons()` RNG reset, so the C and Rust traces match
from the first draw of `newgame()`.

1. `o_init.c:init_objects()`: description shuffling, gem and probability
   setup, and `oc_name_known` defaults. Most early RNG draws are here.
2. `role.c`: `role_init()`, `rigid_role_checks()`, the alignment and race
   constraints, and quest leader and nemesis selection.
3. The pieces of `newgame()` before `init_dungeons()`: `init_mvitals`,
   `init_objects`, `role_init`, and the context id setup, in C order.
4. The oracle seed path: drive both engines from `NETHACK_ORACLE_SEED`
   (`init_random`/`reseed_random`) instead of the dungeon-only seed.
5. Delete the init_dungeons reset from patch 0001 and the reset table.
   `dump_dungeon` becomes a `newgame` prelude driver.

Exit: `dungeon-sweep` passes with no reset for all 13 roles × 200 seeds.

## Phase 3: Object and monster model

Goal: the stores and lists from ADR 0004, plus creation of objects and
monsters.

1. **Stores**: `ObjectId`/`MonsterId`, an id-keyed store for each, and
   intrusive links that mirror `nobj`, `nexthere`, `cobj` and `nmon`.
   Floor object chains per location (`level.objects[x][y]`), `fobj`, `fmon`,
   the migrating lists, `invent`, and deferred removal of dead monsters
   (`dmonsfree`).
2. **`struct obj` and `struct monst`**: every field, with C widths. Record
   their layouts for Phase 10.
3. **`mondata.c`**: monster predicates and data accessors, which are mostly
   pure. The functions that need parts of the game ported later wait for
   them:
   - The hero, vision or combat: `can_blnd`, `can_blow`, `can_chant`,
     `can_track`, `levl_follower`, `pronoun_gender`, `raceptr`,
     `resist_conflict`, `give_u_to_m_resistances`, `monstseesu`,
     `monstunseesu`, `max_passive_dmg` (Phases 5 to 8).
   - Worn items and artifact powers: `can_be_strangled`, `defended`,
     `resists_blnd`, `resists_blnd_by_arti`, `resists_drli`,
     `resists_magm` (Phases 7 and 8).
   - Traps: `mons_see_trap` (Phase 4).
   - Plurals from `objnam.c`'s `makesingular()`: `name_to_monclass` (with
     the wish parser).
4. **`mkobj.c`**: `mkobj`, `mksobj`, `mksobj_init`, corpse and statue
   creation, container contents, `weight()`, splitting and merging, and the
   object-placement helpers (`place_object`, `remove_object`, `obj_extract_self`).
5. **`makemon.c`**: `makemon` (with `NO_MM_FLAGS` paths first), `m_initweap`,
   `m_initinv`, group generation, `rndmonst`, and `adj_lev`.
6. **`worn.c`**: what monsters wear, as far as `m_dowear` needs it at
   creation.
7. **Lua object references** (`nhlobj.c`): `obj` userdata with ids
   rather than pointers, gc behaviour, and the `obj.*` API that level scripts
   use.

Exit: in-process tests compare `mksobj`, `mkobj`, and `makemon` output
(including inventory and list order) with C for random seeds and every object
class and monster index.

## Phase 4: Complete level generation

Goal: every level the game can generate is identical to C. This is the
largest self-contained block (about 19,000 lines of C plus every `dat/*.lua`
level script).

1. **Ordinary levels** (`mklev.c`, `mkroom.c`):
   1. `makelevel()` path selection, themed rooms through `themerms.lua`, and
      `makerooms()` with the Lua `themerooms` callbacks.
   2. Vaults, niches (`makeniche`, trapdoor niches) and the iron bars of
      inaccessible niches (5.0.0 has no separate `make_ironbarwalls`), with
      what they need: engravings, the Fort Ludios portal and branch
      placement (`place_branch`).
   3. Special rooms (`mkroom`): shops (`mkshop`, which needs `shknam.c`
      for stocking), zoos, temples, beehives, barracks, graveyards, swamps,
      morgues, leprechaun halls and cockatrice nests.
   4. Fill: `mktrap` (the creation part of `trap.c`), `mkfount`, `mksink`,
      `mkaltar`, `mkgrave`, gold, boulders, random objects and monsters.
   5. Themed rooms that need other subsystems, split from item 1: buried
      objects (`bury_an_obj`, `dig.c`) and `des.object` containers for
      Buried treasure and Buried zombies, gas clouds (`region.c`) for the
      Cloud room, and `obj.new()` by name (`readobjnam`, `objnam.c`) for
      the water-surrounded vault. The ordinary-level sweep
      (`makelevel_matches_c`) skips games that reach them; this item
      removes that skip.
2. **Mazes and maps** (`mkmaze.c`, `mkmap.c`): `makemaz`, `walkfrom`,
   `wallification`, `fixup_special`, `place_lregion`, bubbles and clouds for
   the Planes, and `mkmap` cave generation for the Mines filler.
3. **Special levels** (`sp_lev.c`, `nhlsel.c`, `selvar.c`):
   1. Port the `des.*` API function by function, in the order the level
      scripts use them. Make one script pass at a time: `minefill`,
      `oracle`, `bigrm-*`, `soko*`, `minetn-*`, `castle`, `medusa-*`,
      `valley`, the quest levels, the Gehennom levels, the Planes, and the
      tutorial.
   2. Selections (`selection.*`), including flood fill, `grow`, `filter`,
      `gradient` and `iterate`, which must keep C's iteration order.
   3. Post-processing: `link_doors_rooms`, `remove_boundary_syms`,
      `fill_rooms`, random flips (`flip_level_rnd`), `check_ransacked`,
      and `count_features`.
4. **`level_finalize_topology()`**: `bound_digging`, `mineralize`, wall
   state, and room topology.
5. **Lua limits**: port the memory and instruction limits from `nhl_init()`
   (review item 8). Scripts that exceed them must fail the same way C fails.
6. **Level transitions without play**: `goto_level` far enough to build every
   level in the dungeon with `savelev` stubbed out, so the sweep can generate
   a full dungeon.

Exit: `just level-sweep` passes for every special level and for ordinary
levels at every depth, for 200 seeds, on every lane. `mklev.c`, `mkroom.c`,
`mkmaze.c`, `mkmap.c` and `sp_lev.c` reach full marker coverage of the
functions that make levels, including the `des.*` functions no shipped
script calls. Their other functions go with the phases that call them:

- Display (Phase 6): `cmap_to_type` and `flip_visuals`.
- The move loop and arrival on a level (Phase 7): `movebubbles`,
  `water_friction`, `maybe_adjust_hero_bubble`, `set_wportal` and
  `fumaroles`; `search_special` and `mkundead`; and the invocation,
  `mkinvokearea`, `mkinvpos` and `mkinvk_check_wall`.
- Wizard-mode commands (Phase 9): `lspo_reset_level`,
  `lspo_finalize_level` and `flip_vault_guard`; and `get_trapname_bytype`
  for the `nh.gettrap` Lua API.
- Saving and restoring (Phase 10): `save_rooms`, `save_room`, `rest_rooms`,
  `rest_room`, `save_waterlevel`, `restore_waterlevel` and
  `unsetup_waterlevel`.

Some have no counterpart: `mklev_sanity_check` and `chk_okdoor` only
report problems when sanity checking or the fuzzer is on; `remove_room`,
`remove_rooms`, `sel_set_wallify` and `sp_code_jmpaddr` are never called,
nor is `m_bad_boulder_spot`, which sits behind UB-017's dead condition;
and `alloc_doors` and `mapfrag_free` manage memory the port's types
manage.

## Phase 5: A complete new game

Goal: the full `newgame()` sequence matches C, and the port shows the first
screen through a window port.

1. `u_init.c`: hero attributes, starting inventory per role (with
   `ini_inv` knowledge rules), skills, spells and starting intrinsics.
2. `attrib.c` and `exper.c`: attribute init, `rnd_attr` and experience
   levels.
3. `artifact.c` init: `init_artifacts`, artifact naming and the existence
   bookkeeping.
4. The persistent Lua state: `l_nhcore_init()`, `nhcore.lua` callbacks and
   the `nh_lua_variables` storage. This adds a long-lived `LuaEngine` to
   `Game`.

   **ADR 0008: persistent Lua state ownership.** ADR 0004's `LuaEngine<'g>`
   borrows `&mut Game`, so it cannot be a field of `Game`. Decide whether
   the persistent state is stored outside `Game`, or as a raw `lua_State`
   that each call wraps in a short-lived borrowing engine.
5. Starting pet (`dog.c:makedog`), the welcome messages, `u_on_upstairs`,
   and the vision and display initialization calls, in order. In parts that
   follow `newgame()`'s order:
   1. **The sequence up to level 1.** `Game::new_game()` runs C's steps from
      `init_artifacts()` through `u_init_misc()`, `l_nhcore_init()`,
      `mklev()` and `u_on_upstairs()`; the replay driver starts a real game
      and the level sweep's stand-ins for `u_init` are removed. Verified by
      the replay's RNG trace matching C through `mklev()`, and by
      `just level-sweep`.
   2. **The starting pet.** `dog.c:makedog()` with `pet_type()`,
      `initedog()` (C `MM_EDOG` in `makemon()`), Knights' saddled ponies,
      and `mnexto()` for a monster on the up stairs. Verified by an oracle
      test of `makedog()` for every role.
   3. **The rest of the RNG sequence.** The starting inventory and
      attributes, `check_special_room()`, the skills and discoveries,
      `welcome()`'s non-display parts and `moveloop_preamble()`
      (`rndencode`, `set_wear()`, `pickup(1)`, `seer_turn`, `initrack()`,
      `encumber_msg()`). Verified by the replay's RNG trace and state line
      matching C to the first keystroke for every role, race and
      alignment; the window trace is not compared yet.
   4. **Vision.** `vision.c`: `vision_init()`, `vision_reset()`, the clear
      tables and `vision_recalc()`, which Phase 6.1 extends. Verified by an
      oracle test comparing the could-see and in-sight arrays after a new
      game.
   5. **The first map.** Glyph numbers and the default symbols, the
      remembered-glyph memory (kept apart from the terrain, §13.10 of the
      upstream architecture), `newsym()` and `map_background()` for what a
      new hero sees, `docrt()` and `flush_screen()`'s glyph buffer.
      Verified by the replay's `print_glyph` events matching C.
   6. **Text and the status line.** The `pline()` path to the message
      window, `welcome()`'s message, `com_pager("legacy")` from
      `quest.lua`, and `bot()`'s `status_update` calls. Verified by those
      events in the replay's window trace matching C, with the text of each
      status field, which the shim oracle records for the comparison.
6. Window port: grow `WindowPort` to every `window_procs` entry that
   `newgame()` and `moveloop` startup call. Then compare the Rust headless
   trace with the oracle-smoke trace up to the first input request. When
   the replay's script runs out, the driver writes its traces and ends the
   run at that request, as the shim oracle does (ADR 0011).

Exit: for every role, race and alignment combination, the replay comparison
from Phase 0 matches up to the first keystroke: RNG trace, window trace and
state dump.

## Phase 6: Display, vision and messages

Goal: what the player sees is identical, at the window-port boundary.

1. `vision.c`: `vision_recalc` and the clear and could-see tables. Vision
   feeds monster AI, so it must be exact before Phase 7.
2. `display.c` and `glyphs.c`: `newsym`, `map_background`, remembered
   glyphs (`levl[x][y].glyph`), hallucination via the display RNG, and the
   `glyph` to symbol mapping. Terrain stays separate from the display
   (upstream-architecture §13.10).
3. `pline.c`: `pline`, `You`, `Norep`, message history, and `verbalize`.
4. `botl.c`: status fields, the `status_update` calls, and highlight
   options at their defaults.
5. `windows.c`: shared wrappers, `getlin`/`yn_function` fallbacks, and the
   menu helpers. `getpos.c` for positional input.
6. `objnam.c` text: `xname`, `doname`, `makeplural`, `makesingular`, and
   `an`/`the`, which messages need from here on.

What each item leaves to later phases, which the port marks where it
stops:

- `display.c`: only `glyphinfo_at()` (built only with
  `UNBUFFERED_GLYPHINFO`) and `type_to_name()`/`error4()` (only with
  `WA_VERBOSE`) are left, and neither is compiled in the reference build.
  `glyphs.c`'s glyph customization from options and symbol set files, and
  `symbols.c`'s symbol set loading, go with the options in Phase 11.2.
- `botl.c`: the status highlight options (parsing, menus and rules) are
  Phase 11.2; `do_statusline1/2()`, used only without a window port's status
  support and by the dumplog, are Phase 10.6.
- `windows.c`: the hangup window procedures and the window port chain are
  Phase 11.4, the dumplog window Phase 10.6, and `choose_classes_menu()`
  (object class menus) Phase 7.3.
- `objnam.c`: the wish parser's remaining helpers stay with wishing
  (Phase 9), and shop names (`paydoname()` and shopkeepers' ownership in
  `shk_your()`) with shops (Phase 8.6).
- `pager.c` (farlook): describing other monsters and objects under the
  cursor needs monster names (`do_name.c`, Phase 7.3) and stays with
  farlook in Phase 9.4; describing map symbols, the hero and the dark and
  unexplored is ported here.

Exit: the replay comparison (RNG trace, window trace and state lines)
matches for scripted sessions that look (`:`, and `;` with the getpos
cursor moved by every getpos key) and open the inventory (`i`), for every
role, race, gender and alignment (`just look-sweep`), on every lane. These commands take no game time, so no turn passes and no
monster moves. The parts of `invent.c` (`ddoinv`), `look.c`/`pager.c`
(`dolook`, `doquickwhatis`) and `cmd.c` (dispatching a free command) that
they reach are ported here, and the rest of those files stays in Phases 7
and 9.

Scripts that move the hero are not part of this exit. One step runs a full
turn: `moveloop_core`, `domove` and every monster's move, including the
starting pet's (`dog_move`, Phase 8). Movement is verified by Phase 7.1's
replay scenarios on a monster-free level instead.

## Phase 7: The move loop and the hero's actions

Goal: the hero can play a monster-free game identically to C. This phase is
large (about 68,000 lines of C), so it is split into milestones, each with its
own replay scenarios.

1. **Loop and movement**: `allmain.c:moveloop` and `moveloop_core`
   (movement points, `gm.moves`, regeneration, hunger ticks, `encumber_msg`),
   `cmd.c` dispatch and the key bindings, `hack.c` (`domove`, `test_move`,
   `spoteffects`, running and travel), and `do.c` (stairs, `goto_level` with
   level caching in memory). Its replays are the first that move the hero
   (moved here from Phase 6's exit); they run without a starting pet
   (`pettype:none`) on a level with no monsters, since monster movement is
   Phase 8.
2. **Time**: `timeout.c` (timers, `nh_timeout`, eggs, figurines, burning
   lights), `light.c` (light sources), `region.c` (gas clouds) and
   `track.c`.
3. **Inventory and objects**: `invent.c` (inventory letters, `getobj`,
   menus, the rest of `ddoinv` beyond Phase 6's), `pickup.c` (pickup,
   containers, `#loot`, and `windows.c`'s `choose_classes_menu()`),
   `do_name.c` (naming and `#call`, and monster names), and `engrave.c`.
4. **Using items**:
   1. `do_wear.c`, `wield.c` and `worn.c`.
   2. `eat.c` and `potion.c`.
   3. `read.c`, `write.c` and `spell.c`.
   4. `zap.c` (wands and rays, which need monsters, so damage to monsters is
      done in Phase 8).
   5. `apply.c` (tools) and `weapon.c` (skills).
5. **Hero state**: `attrib.c` (exercise and abuse), `exper.c`
   (level gain), and luck and alignment updates.

Exit: replay scenarios per milestone. They run on fixed seeds on a
monster-free level, and both C and Rust must accept them. The level is
made monster-free by a test-only switch rather than wizard mode, since
`debug_mongen` cannot be set before the game starts (see
[compatibility-baseline.md](compatibility-baseline.md#monster-free-replays-phase-7)).

A replay that matches C shows nothing about a feature it never reaches:
the first stairs script matched on ten seeds without the hero ever finding
the down stairs. Nor do more heroes mean more maps: every role gets the same
map for a seed. So an item is ticked only when `scripts/replay-scenarios.py`
shows each feature it covers happening, on several seeds. For 7.1
`just move-sweep` requires opening doors, pushing boulders, finding hidden
doors and passages, running along corridors, travel, the stairs both ways
and back to a kept level, and reading engravings.

What 7.3 leaves to later items: naming monsters (`x_monnam()` and the
rest of `do_name.c`), whose first user is Phase 8; `choose_classes_menu()`,
which only the options menu calls (11.2); `identify_pack()`, with the
scroll that calls it (7.4.3); shops' part of picking up, dropping and
containers (8.6); trapped and locked containers (9.1); a bag of holding
exploding (8.3); and the `menustyle` option's other styles (11.2).

What 7.1 leaves to later items, which the port panics at: traps and
trap doors (Phase 9.1), water and ice (9.1), digging and cutting webs
(9.1), falling down the stairs (7.5), and poison gas (7.5). The special-room and empty-shop entry messages are ported, but
no replay reaches one yet: level 1 of 400 seeds has none.

What 7.4.2 leaves to later items: dying of food, drink or illness (10.6);
polymorph, lycanthropy and what polymorphed heroes eat (9.3); detecting
things and enlightenment (9.4); monsters out of bottles and eggs, and waking
monsters (8); fountains, sinks, pools and rings dropped down sinks (9.1); and
dipping into polymorph (7.4.4) and burning oil (8.3).

Ported in 7.4.2 but not reached by any replay, because a monster-free level
has only human corpses and a few weak monsters' tins: most of what eating a
monster does (`cprefx()`, `cpostfx()` and `givit()`: resistances, telepathy
and other powers, levels from wraiths, stunning, hallucination and cures).
Phase 8 must cover it once fights leave corpses, and its checklist says so.

What 7.4.3 leaves to later items: genocide, and scrolls and spells that make,
tame or scare monsters once there are any (8); teleportation, and the
explosions of fire (9.2); balls and chains, and losing gold to a book (9.1);
detection, magic mapping, clairvoyance and novels (9.4); mail (11.4); spells
that work as wands do (7.4.4); and jumping (7.4.5).

What 7.4.4 leaves to later items: what wands and rays do to monsters,
reviving corpses, animating statues and golems from polymorphed piles (8);
traps, drawbridges, iron bars, water, ice and fountains, digging down, and
balls and chains (9.1); explosions and teleporting the hero (9.2); polymorph
(9.3); probing oneself and enlightenment (9.4); dying (10.6); and wishing
(11.3).

What 7.4.5 leaves to later items: what tools do to monsters, pets' leashes
and whistles, figurines and djinn (8); fighting skill (8.3); locks, digging,
setting off a trap badly set and saddles (9.1, 9.2); wands exploding when
broken (9.2); instruments (9.3); crystal balls and a stethoscope on oneself
(9.4); and the Bell of Opening (10.5).

Ported in 7.4.5 but not reached by any replay, because no level 1 map found
has the item within reach: the grappling hook, the horn of plenty, unicorn
horns, royal jelly, the candelabrum, setting land mines and bear traps, and
tinning a corpse. Wishing (Phase 9.5) reaches them: item 9.6.

What 7.2 leaves to later items: eggs hatching, zombies rising, and what
monsters do with light, regions and the hero's track (8); globs and melting
ice (9.1); and turning to stone or slime (10.6). Replays do not reach
figurines coming to life or corpses rotting while carried.

What 7.5 leaves to later items: poison (`poisoned()`, 9.1 for traps and 8 for
monsters), experience for kills (8.3), attributes changed by polymorph (9.3)
and where intrinsics come from (9.4). Replays do not reach losing a level or
passing out from exertion: the hero is too healthy without monsters.

The same seed can make a different map on another lane, because ties in a
`qsort()` fall differently. A script that depends on its map can then walk
astray there and end up at a command not ported yet, which is not a
divergence. Pin scripts that pass on both macOS and Linux, and give each
feature more maps than it needs.

## Phase 8: Monsters and combat

Goal: monster turns and every fight match C. Monster order (`fmon`
walks with deferred removal) and `mcalcmove` speed randomization are the main
risk.

1. `mon.c`: `movemon`, `mcalcmove`, `m_detach`, death, corpses,
   `dmonsfree`, and `mon_regen`.
2. `monmove.c`: `dochug`, `m_move`, `m_digweapon_check`, door and boulder
   handling, and fleeing.
3. Combat: `uhitm.c` (hero attacks), `mhitu.c` (monster attacks on the
   hero), `mhitm.c` (monster on monster), and `mthrowu.c` (ranged attacks).
4. Monster item use and spells: `muse.c`, `mcastu.c`, and `steal.c`.
5. Pets: `dog.c` and `dogmove.c` (taming, eating, following across levels).
6. Special monsters: `shk.c` (shopkeepers, billing, which is large and
   text-heavy), `priest.c`, `vault.c` (guards), `minion.c`, `wizard.c`
   (the Wizard's tactics), `worm.c` (long worms and their segments),
   `were.c`, and `mplayer.c`.
7. Generation over time: random spawns in `moveloop`, and `makemon` paths
   with `MM_*` flags not covered in Phase 3.

Exit: long replays (thousands of turns, with fixed keystroke scripts and a
random-input bot that produces the same keys for both engines) match on RNG,
window trace and state for 200 seeds × every role.

Games this long reach code planned for later phases, such as hero traps (9.1)
and dying (10.6). The exit test is not loosened for that: whatever those
replays reach is ported as part of Phase 8, and a replay that stops at
unported code does not count as a match.

The exit is `just play-sweep 5000 1 200`: 2,600 games of the bot, half of
them longer than 1,000 turns. `just monster-sweep` adds a fixed script of up
to 3,000 turns for every role, race, gender and alignment, a replay for each
effect of eating a monster, and games that start with items and monsters
that ordinary games seldom meet.

Reaching those games' ends meant porting parts of later phases: most of
hero traps, digging and locks (9.1), explosions, teleporting and being
thrown (9.2), polymorph (9.3), and dying, graves and the final disclosure
(10.6). Those items stay open for what no such game reaches.

What Phase 8 leaves to later items: jousting, and throwing things to or at
shopkeepers and pets (9.2); asking what a shop charges, detecting long
worms, rival adventurers on the Astral Plane, and what happens when the
Planes are too crowded (9.4); the accessibility messages about monster
movement (11.2); and saving monsters' extensions (10.3.2). A supplied game of
`just monster-sweep` may stop at unported code, which it counts and lists.

## Phase 9: Everything else in the game

Goal: every C file in `src/` that is part of gameplay is ported.

1. Traps and terrain: `trap.c` (triggering and escape), `dig.c`,
   `lock.c`, `dbridge.c` (drawbridges), `fountain.c` and `sit.c`.
2. Physical actions: `dokick.c`, `dothrow.c`, `ball.c` (punishment),
   `steed.c` (riding), `teleport.c`, and `explode.c`.
3. Self and divine: `polyself.c`, `pray.c`, `artifact.c` (invoke and
   special attacks), and the `music.c` and `sounds.c` (speech) modules.
4. Information: `detect.c`, `pager.c` (`/`, the rest of `;`'s
   descriptions, of other monsters and objects, and the database lookup),
   `insight.c` (enlightenment and conduct), `rumors.c` (rumors and oracles
   read through DLB), `quest.c` and `questpgr.c` (quest text from
   `quest.lua`).
5. Wizard mode: `wizcmds.c`, which the replay scenarios already rely on for
   setup.
6. Replays that use wished-for items: what 7.4.5 ported that no level 1 map
   has.

Exit: `just port-coverage` lists no gameplay file below full coverage, and
the long-replay sweeps also cover the Gehennom, quest and endgame levels
through wizard-mode level teleports.

The exit also needs games in unusual states, which the bot's ordinary games
seldom reach: in Phase 8 all 2,600 of those matched while bugs remained in
what a swallowed, changed or hallucinating hero does.

- Each item adds lines to `oracle/scripts/supplies.txt` whose items and
  monsters reach what it ports (being underwater, riding or praying, say).
- At least 2,600 games that start with those lines, on seeds not played
  before, match C on every lane. A game that stops at unported code fails
  too, unless this plan leaves that code to Phase 10 or 11.

That exit is `just supplied-sweep 800 6801 7000`. `just feature-sweep` replays
the scripts for item 6 and those that visit Gehennom, the Quest and the
endgame.

Full coverage has exceptions: `scripts/port-coverage-exceptions.txt` lists the
C functions that need no counterpart, or whose phase is still to come, with
the reason for each.

What Phase 9 leaves to later items: leaving the dungeon, by the stairs, by
ascending or in celestial disgrace, and Schroedinger's cat at the end (10.6);
reading bones and telling of them (10.5); `#version` and the version in `?`'s
menu (11.1); the list of options, commands that set them, and what options
other than the replays' change, such as `menustyle`, `mention_decor` and
`number_pad` (11.2); the tutorial's callbacks (11.2); mail (11.4); and fuzz
testing in wizard mode (12.1).

## Phase 10: Persistence and end of game

Goal: saves, bones and score files are exchangeable with the C 5.0.0 tty
build in both directions (ADR 0005).

1. **ADR 0009: codec design.** The historical format is the C struct memory
   image, so the codecs serialize each struct field by field to the
   per-lane layout recorded as each struct was ported. They do not use `repr(C)`
   transmutes, and the layouts are checked against the oracle's bindings.
2. **Header**: the format byte, the critical sizes, and `version_info`
   with `incarnation`, `feature_set` and `entity_count` as described in
   `compatibility-baseline.md`. Port `uptodate()` and `check_version()`,
   including the `SFCTOOL_BIT` and `SCORE_ON_BOTL` exceptions.
3. **Save and restore**:
   1. `sfstruct.c` and `sfbase.c` (the struct writer and reader).
   2. `save.c` and `restore.c`: game state, levels, objects and monsters
      (with id fixups), timers, light sources, regions, the Lua state
      (`save_luadata`), message history and the level chain.
   3. `files.c`: lock files, the per-level temporary files, and save file
      names.
4. **Bones**: `bones.c`, covering `can_make_bones`, `savebones`,
   `getbones`, object and monster cleanup, and the bones file name and
   format from `sysopt.bonesformat`.
5. **Fixtures**: generate saves and bones with the tty reference build
   (`just reference-build`) for each lane, and test four directions: C→Rust
   restore, Rust→C restore, Rust save → Rust restore, and a C save that is
   restored and saved by Rust and must match the original byte for byte
   where C would also write it identically.
6. **End of game**: `end.c` (`done`, `really_done`, disclosure),
   `rip.c`, `topten.c` (`record` and `xlogfile` formats and locking),
   livelog, and dumplog (with `botl.c`'s `do_statusline1/2()` and
   `windows.c`'s dump window, left by Phase 6). Score files are appended
   alongside C binaries on the same playground.

Exit: all four fixture directions pass on every lane, and a game moved
back and forth between the C and Rust binaries every few hundred turns
during a long replay still matches the C-only replay.

That exit is `just long-save-sweep 1 12` and `just exchange-tty 1 60`. The tty
game's random numbers cannot be fixed, so the long replays use the oracle, and
the exchanges with the tty game compare what each program saves right after it
has restored the same file.

C writes a dumplog only when `sysconf` sets `DUMPLOGFILE`, and only on the Linux
lanes: `linux.500` defines `DUMPLOG` and `macos.500` does not. There,
`just endings` and the save sweeps make both programs write one for each game
that ends, and compare them. When 11.2 reads `sysconf`, it must ignore
`DUMPLOGFILE` on macOS, and 11.1 must add the build date to the dumplog's first
line, which the comparison leaves out.

Both programs also write the live log in those sweeps, on every lane. C has it
everywhere, since `NHL_SANDBOX` turns it on, for what `LIVELOG` in `sysconf`
names.

What Phase 10 leaves to later items: reading `DUMPLOGFILE` and `LIVELOG` from
`sysconf` (11.2; until then `--dumplog` and `--livelog` set them);
`nethack -s`, choosing among saved games, recovering a game after a panic
(`recover_savefile()`) and the version commands (11.1); and saving when the
terminal hangs up (11.4).

## Phase 11: The drop-in binary

Goal: the Rust binary replaces the C `nethack` in an existing 5.0.0
installation with no visible difference (ADR 0005).

1. **Startup**: `sys/unix/unixmain.c` order: `early_init`,
   `choose_windows`, early arguments (`earlyarg.c`), options, player
   identity, locking (`getlock`), signal handling, DLB, restore or
   `newgame`, then `moveloop`.
2. **Configuration**: `options.c` (about 10,000 lines: every option, its
   default, parser, `O` menu and error text), `cfgfiles.c` (`.nethackrc`,
   `NETHACKOPTIONS`, include files), and `sys.c` and `sysconf` parsing,
   with the parts of Phase 6's files that options drive: `botl.c`'s status
   highlights, `glyphs.c`'s glyph customization, and `symbols.c`'s symbol
   set files.
3. **Data files**: the DLB reader for `nhdat`, `HACKDIR` resolution, and
   reading the installed 5.0.0 data in place.
4. **tty window port** (`win/tty`, `sys/unix/unixtty.c`), with
   `windows.c`'s window port choice and chain and its hangup procedures
   (left by Phase 6): terminal
   setup, the termcap and terminfo paths, the message line, `--More--`,
   menus, and the status lines. The tty byte stream is a later surface in
   ADR 0005. Until then, the tty port only needs to match the window-port
   trace.

   **ADR 0010: terminal library.** Decide whether to link `ncurses` as C
   does, or use a Rust terminal crate. Byte-for-byte output later favours
   using the same terminfo database as C.
5. **Mail**: `mail.c` is compiled out with `NOMAIL` in the reference
   build. Record that, and port it only if the lane enables it.
6. **Install**: a `just install` recipe that drops the binary into a C
   playground, with documentation for playground permissions.

Exit: an installed C 5.0.0 playground runs the Rust binary with the user's
existing options file, saves, bones and score files. A side-by-side session
under the same seed shows the same screens.

## Phase 12: Hardening and release

1. **Fuzzing**: `cargo fuzz` targets for the option parser, the save and
   bones readers (malformed files must fail cleanly, not panic), and the Lua
   API with hostile scripts. Failing cleanly means ending as C ends: with
   C's own `error()` or `panic()` message where C gives one (the targets
   allow only those, `nethack_fuzzing::EXPECTED_FAILURES`), and by refusing the file
   where C would use a value from it unchecked, which is undefined behaviour
   in C. Inputs that only reach bugs of C itself are skipped (UB-102,
   UB-104). `just fuzz-all` runs every target; the nightly `fuzz` job runs
   it on both Linux lanes, and each failure found is kept in
   `fuzz/regressions/`, which `cargo test` replays.
2. **Long-run differential soak**: nightly random-bot replays across seeds,
   roles and difficulty levels, with the first divergence reported by the
   RNG trace.
3. **Benchmarks**: turn throughput, level generation and
   save/restore time against the C build, with Criterion benchmarks and a
   `just bench-compare` recipe.
4. **tty byte stream** (ADR 0005, "later"): compare raw terminal output with
   the C tty under a fixed terminal type.
5. **Documentation**: an architecture guide for the Rust
   crate, a build and install guide, and the oracle workflow guide.
6. **Unsafe audit**: review every `unsafe` block, which should all be in
   the Lua FFI. Confirm that `check-asan` covers every module with `unsafe`
   code; `check-miri`, run by hand, cannot run the FFI tests.
7. **Release**: tag a version, write release notes listing any known
   divergence as a bug, and update the README. Do it after items 8, 9 and
   10.
8. **A separate playground for variable files** (C's `VAR_PLAYGROUND`):
   packagers such as Homebrew build C with `-DVAR_PLAYGROUND=<dir>`, which
   keeps the game, `nhdat` and `sysconf` in `HACKDIR` and puts saved games,
   level files, bones, scores, locks and `paniclog` in `<dir>`
   (`sys/unix/unixmain.c:chdirx()`; only when the game runs from its own
   `HACKDIR` and writes to it). The port takes the directory at build time,
   as it takes `NETHACK_HACKDIR`, and `just install` gains a way to give it.
   Homebrew also patches C's compression of save files when the two
   directories differ (NetHack PR 1629, commit `4a04a897`). Find out whether
   the pinned 5.0.0 gets that wrong, record it in `upstream-bugs.md` if so,
   and decide which behaviour the port follows. Verification: a C reference
   build with the same `VAR_PLAYGROUND`, and the save, endings and
   `compare-tty` checks on that layout. The port restores and goes on with a
   game that Homebrew's C saved in place.
9. **Directories in the configuration** (C's `NOCWD_ASSUMPTIONS`): a C build
   with it reads `HACKDIR`, `LEVELDIR`, `SAVEDIR`, `BONESDIR`, `DATADIR`,
   `SCOREDIR`, `LOCKDIR`, `CONFIGDIR` and `TROUBLEDIR` from `sysconf` and the
   options file (`cfgfiles.c:adjust_prefix()`). Other ports check at start-up
   that each directory they write can be written
   (`files.c:validate_prefix_locations()`); the Unix one never calls it, so a
   directory that cannot be written shows when the game writes there.
   The Unix hints leave it off, so the port ignores those lines today
   (`configuration.rs`). The port turns it on with a build setting. Verification:
   a C reference build with `NOCWD_ASSUMPTIONS`, and the options, save and
   endings checks with each directory moved, including the errors for a
   directory that cannot be written.
10. **A standalone build**: a player who builds from source, and does not
    work on the port, runs `git clone` and `just install` and gets a working
    game, with no `reference/` tree, C build or oracle. Today the build
    links the Lua 5.4.8 that `just reference-lua` builds from C's
    submodule (`build.rs`), and `just install` copies `nhdat`, `license`,
    `symbols` and `sysconf` from the C build of `just reference-build`. The
    port gets its own copies:
    - Lua 5.4.8 as the port's own git submodule of the official Lua
      repository (`github.com/lua/lua`), at the commit C's submodule pins
      (`6e22fedb`, tag `v5.4.8`). `just install` runs
      `git submodule update --init`, so a plain `git clone` is enough, and
      the build no longer needs `just reference-lua`. A submodule keeps the
      exact source C links and can move to another tag when the port follows
      5.0.1 (see [Following upstream 5.0.1](#following-upstream-501));
    - the game's data files: either the C build's `nhdat`, `license`,
      `symbols` and `sysconf` checked in, or C's `dat/` sources with the
      port building `nhdat` from them as C's `makedefs` and `dlb` do.
      Record the choice in an ADR. NetHack's General Public License, which
      covers these files, goes with them.

    `just install` with no directory installs into a default playground,
    which the item chooses, and building needs only the Rust toolchain,
    `just`, a C compiler and ncurses. The oracle, comparisons and other
    development recipes still use `reference/`. A check that runs when
    `reference/` exists keeps the port's copies equal to the C build's, so
    they cannot drift from the pinned C. Verification: in CI, a fresh clone
    without `reference/` runs `just install` and then plays, saves and
    restores a game; the check confirms the copies match the C build's.
    `README.md` and `install.md` describe the build without the reference
    tree.

## After parity

Work deferred until the port matches C, when behaviour no longer has to
mirror C's structure:

1. **Naming** (done): similarly named function pairs are merged or told
   apart (phase 4 of [refactoring-plan.md](refactoring-plan.md)), and the C
   constant families are newtypes and flag types (its phase 5).
2. **Module structure** (done): the modules are grouped into directories
   (its phase 2), and the code that only compares the port with C is in
   crates of its own (its phase 1). Taking `Game` apart is stage 2 of that
   plan.
3. **A musl lane**: Alpine packages NetHack 5.0.0 built on musl. The port
   already calls the C library where C's behaviour depends on it (`qsort()`
   order, ADR 0007; local time; regular expressions), so the work is a lane:
   an Alpine image, the C reference and oracle built on musl, the port built
   for a `*-unknown-linux-musl` target with Lua and ncurses, and every sweep
   run there. musl's `qsort()` orders ties differently from glibc's, which
   the sweeps would show. Struct layouts follow the CPU, so saves should
   match the glibc lane of the same CPU.
4. **Pre-built binaries**: a game to download for each lane, and
   `cargo binstall nethack-rs`, so that players need not build it. What it
   takes:
   - **Finding the playground**: the binary has its playground built in
     (`NETHACK_HACKDIR`), as C has `HACKDIR`. A binary built elsewhere needs
     a fixed conventional path, or a way to find its playground at run time
     (next to the executable, or made on the first run), which differs from
     C and needs its own decision.
   - **The data files**: `nhdat`, `license`, `symbols` and `sysconf` go with
     it: in an archive that holds a ready playground, or built into the
     program and written out when the playground is made.
     `cargo binstall` installs only the executable (into `~/.cargo/bin`), so
     it needs the second.
   - **Linking**: Lua is linked in already; ncurses is not. A macOS release
     links the system's ncurses, not Homebrew's. A Linux release builds on an
     old glibc, or links statically, which the musl lane (item 3) makes
     possible.
   - **Signing**: macOS quarantines a downloaded program unless it is signed
     and notarized with an Apple Developer ID.
   - **The layout**: `VAR_PLAYGROUND` and `NOCWD_ASSUMPTIONS` are chosen when
     the game is built, so a release picks one layout, or offers several.
   - **Releasing**: a workflow that builds each lane when a version is
     tagged and attaches the archives and their checksums to the GitHub
     release (cargo-dist can generate it), and
     `[package.metadata.binstall]` in `Cargo.toml` naming those archives,
     with the crate published on crates.io or installed with `--git`.
   - **The license**: NetHack's General Public License goes with each
     binary, with where its source is (its paragraph 3), and so does Lua's
     MIT notice, since Lua is built into the program.

## Following upstream 5.0.1

The port is pinned to the 5.0.0 release ([compatibility-baseline.md](compatibility-baseline.md)).
Upstream's `NetHack-5.0` branch is 5.0.1 work in progress, which
[upstream-architecture.md §14](upstream-architecture.md#14-comparison-with-the-later-501-wip-snapshot)
compares with 5.0.0. Nothing from it goes into the port before 5.0.1 is
released and the port moves its pin, but when it does, this is known to
change:

1. **Lua 5.5.1**: 5.0.1 drops the Lua 5.4.8 submodule and carries Lua 5.5.1
   in `nhlua/lua`, copied from Lua's release tarball by
   `nhlua/nhlua-update.sh` (`nhlua/README_NHLUA`). Upstream may make local
   changes to Lua there. The port moves its Lua submodule (item 12.10) to
   tag `v5.5.1`, diffs that against `nhlua/lua` to find any local change,
   and carries those changes, or copies `nhlua/lua` as upstream does if
   they are many. The port's Lua bindings (`src/lua.rs`, `src/lua/`) are
   checked against the Lua 5.4 to 5.5 changes in the C API and the
   language, and every Lua-driven sweep (levels, replays, endings) must
   still match the 5.0.1 oracle.
2. **The pins**: the NetHack commit and Lua version in
   `compatibility-baseline.md` and `scripts/prepare-reference.sh`, the Unix
   hints (`.500` becomes `.501`), the oracle patches, and the data files of
   item 12.10.
3. **Gameplay**: the fixes in 5.0.1's `doc/fixes5-0-1.txt`, ported as a
   phase of their own with the oracle checking each one.
4. **Saves**: 5.0.1 enables `VERSION_COMPATIBILITY` for 5.0.0, so it
   restores 5.0.0 saves and bones; the port must do the same.

## Phase dependencies

```text
0 ─► 1 ─► 2 ─► 3 ─► 4 ─► 5 ─► 6 ─► 7 ─► 8 ─► 9 ─► 10 ─► 11 ─► 12
                     │              └──── 8 needs 6 (vision) ─┘
                     └─ 4 can start its non-object parts (themed-room shapes,
                        mazes, selections) before 3 finishes
```

Some work can run in parallel:

- Phase 6 items 3, 4 and 6 (messages, status, object names) do not depend
  on Phase 5 and can start after Phase 3.
- Parsing in Phase 11 item 2 is independent of gameplay. It can start any
  time after Phase 1, as long as its option defaults stay exactly those from
  Phase 1.
- Phase 10 header and codec work can start as soon as Phase 3 records the
  `obj` and `monst` layouts.

## Size by phase

These counts are lines of C in the pinned `src/` and give a rough
weighting, not a schedule.

| Phase | Main C files | C lines |
| --- | --- | ---: |
| 1 | `objects`, `monst`, `decl`, `drawing`, `hacklib`, `strutil`, `calendar`, `rnd` | ~4,500 |
| 2 | `o_init`, `role` | ~4,200 |
| 3 | `mkobj`, `makemon`, `mondata`, `worn` | ~9,600 |
| 4 | `mklev`, `mkroom`, `mkmaze`, `mkmap`, `sp_lev`, `nhlsel`, `selvar` (plus 131 Lua scripts) | ~19,000 |
| 5 | `u_init`, `allmain`, `nhlua`, `nhlobj`, `artifact` | ~9,100 |
| 6 | `display`, `vision`, `glyphs`, `botl`, `pline`, `windows`, `symbols`, `getpos` | ~18,200 |
| 7 | `cmd`, `hack`, `do`, `pickup`, `invent`, `objnam`, `timeout`, item use | ~68,600 |
| 8 | `mon`, `monmove`, combat, pets, shopkeepers, special monsters | ~41,200 |
| 9 | traps, digging, physical actions, prayer, information | ~46,200 |
| 10 | `save`, `restore`, `bones`, `sfstruct`, `sfbase`, `files`, `topten`, `end` | ~14,500 |
| 11 | `options`, `cfgfiles`, `earlyarg`, `sys`, `dlb`, `sys/unix`, `win/tty` | ~24,200 |

## Risks

| Risk | Mitigation |
| --- | --- |
| C global state blocks in-process tests that run in one process | Process-per-test (Phase 0); keep the process-level oracle for whole-game replays |
| A divergence shows up thousands of draws after its cause | Compare the RNG trace before state, and keep in-process tests per function |
| `LuaEngine<'g>` cannot live in `Game` for the persistent state | [ADR 0008](adr/0008-kept-lua-states.md): states own a game cell and are kept as `LuaThemes`; `nhcore.lua` in Phase 5 uses the same mechanism |
| Save layout drifts from C, which is found only in Phase 10 | Record and check layouts against the bindings when each struct is ported |
| Phase 7 and 8 are too large to land in one piece | Milestones with their own replay scenarios; wizard-mode setup to isolate features |
| `options.c` text and parsing differences | Port the parser and error text verbatim, and compare option dumps (`#optionsfull`) with C |
| Scope creep into ports that are out of scope | ADR 0005 excludes curses, X11, Qt and native Windows; code for those is not ported |

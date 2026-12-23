# Refactoring plan

The port matches C ([porting-plan.md](porting-plan.md), all 12 phases). This
plan restructures it without changing what it does, in Fowler's sense of
refactoring: a change to the internal structure of software that makes it
easier to understand and cheaper to modify without changing its observable
behaviour. It replaces items 1 and 2 of "After parity" in the porting plan.

Status: approved on 2026-12-22. Each numbered item below
is a Tracker task in `nethack-rs`, labelled `refactor`.

## Where the code stands

Measured on 2026-12-22:

| What | Now |
| --- | --- |
| Top-level modules in `src/` | 195 files and 5 directories (and `bin/`), 214,000 lines |
| `Game` | about 315 fields; 233 `impl Game` blocks in 175 files |
| Functions | about 6,600: 2,234 `pub`, 1,067 `pub(crate)`, 3,247 private |
| Integer constants | about 2,200 outside `src/tables/`, and more in the generated `src/tables/ids.rs`, in C's macro families (`D_*`, `W_*`, `MM_*`, `G_*`, `BL_*`, ...) |
| Integer `as` casts | about 3,960 |
| Files over 3,000 lines | 9 (`object_names.rs` has 5,084) |
| Verification code in the game package | 5 drivers in `src/bin/`, `StartupOptions` and the fixed clock (`startup.rs`), the RNG trace (`rng.rs`), `HeadlessWindowPort`, and `input_hook`, `end_hook`, `prompt_waits`, `supplies` and `saved_description` on `Game` |

## Goals

1. The game package holds the game and nothing that exists only to compare
   it with C ([ADR 0013](adr/0013-separate-compatibility-verification.md)).
2. A reader finds code by subject: a module tree in place of 195 flat files.
3. The crate's public surface is what its users need, and no more.
4. Types say what a value is: enums and flag sets for C's constant families,
   newtypes for indices and coordinates, `Option` for C's "none" values.
5. After that, in stage 2, the structure the game should have in Rust, free
   of C's.

Not goals: new features, fixes to bugs kept from C
([upstream-bugs.md](upstream-bugs.md)), a new save format, faster code.
A failure even if everything compiles: any difference from C that `just
verify` or a nightly sweep can see, and any comparison weakened or baseline
changed to make a refactoring pass.

## The two stages

**Stage 1 keeps the correspondence to C.** Function bodies keep their
statements and their order, functions stay methods on `Game`
([ADR 0004](adr/0004-game-state-model.md)), and every `C:` marker stays on
the function that covers it. What changes is where code lives, what it is
called, what can see it, and the types of its values. Stage 1 is planned in
detail below.

**Stage 2 lets the correspondence go.** `Game` is taken apart, functions are
reshaped and the game may be split into crates. Stage 2 is outlined at the
end; its plan is written when stage 1 is done, from the code as it is then.

## Rules for every task

- **Behaviour is fixed.** The expected outputs, the baselines, the oracle
  patches and the sweeps' seeds do not change in a refactoring commit. If a
  comparison fails, the commit is wrong.
- **One kind of change per commit**: a move, a rename, a visibility change or
  a type change, never two. A move commit changes paths and `mod`/`use`
  lines only, so that its diff shows as renames. The one exception: a commit
  that splits a file may make an item `pub(super)` when the split puts it
  and its caller in different submodules.
- **Verification per commit**: `just check`, then the sweep nearest the
  change (for example `just save-sweep` for a type that is saved,
  `just level-sweep` for level generation).
- **Verification per phase**: `just verify` on macOS arm64, and on Linux
  arm64 and x86-64 (`just linux`, `just linux-x86`, CI), before the phase's
  exit task is ticked.
- **Markers are conserved in stage 1.** `just port-coverage` reports the same
  counts (4,825 of 5,392 with markers) before and after every commit. It
  reads `src/` only, so a function that leaves the game package in phase 1
  takes its marker out of the count: such a commit names each marker it
  moves and says which function in `src/` still covers that C function.
- **Same integers.** A newtype or enum wraps the integer type the field has
  now. No width or signedness changes in stage 1: they change overflow and
  comparison results.
- **A type must hold every value C can put there.** A constant family
  becomes an `enum` only if C never stores a value outside it (including in
  a damaged or old save, and in the bugs kept from C). Otherwise it becomes
  a newtype over the integer with associated constants, which holds any bit
  pattern.
- **Saved layouts do not move.** Conversions between a new type and its
  saved integer are explicit, at the codec (`save_layout.rs`), and a value
  that does not convert is a `SaveError`.
- **No compatibility shims.** When a path or name changes, every user
  changes with it (the oracle crates, fuzz targets, benches, scripts and
  docs); no `pub use` at the old path.
- **Commits** are `refactor:` (or `docs:`, `test:`, `chore:`), so the
  changelog shows nothing, as it should. Each names its Tracker task.
- **The working copy is shared.** Moves touch many files. A phase 2 move is
  made when no other session has uncommitted work in the files it moves.

## Who does the work

One session orchestrates: it picks the next task, briefs a subagent, reviews
what comes back, runs the phase's verification and commits to `main`.
Subagents do the implementation, each in its own `jj` workspace. Most of the
work is serial, because moves and renames touch the same files; where tasks
touch separate files (the directories of phase 3, some families of phase 5)
up to five subagents work at once. The global `AGENTS.md` says how to clean
up after a workspace so that the Linux lanes still build.

## Tools

RustRover's MCP server is used where it can do the job:

| Job | Tool |
| --- | --- |
| Renames (items, fields, modules) | `rename_refactoring`, then `build_project`; never search and replace |
| Who uses an item, for visibility and for the verification inventory | `search_symbol`, `get_symbol_info` and `search_text`. `analyze_calls` finds no Rust symbol (0.3 tried every form of name), so callers come from text search and are confirmed by the compiler |
| Problems after an edit | `get_file_problems`, `lint_files` |
| Moving files | The server offers no move refactoring. Files move with `jj`, and `mod` and `use` paths are fixed from the compiler's errors and checked in the IDE |
| The whole module graph | The server has no export of it, and `execute_tool` offers nothing more than the listed tools. 0.2 used rust-analyzer's SCIP index (`rust-analyzer scip`), which resolves method calls, and small scripts to read it; `cargo-modules` sees only paths, not calls on `Game` |

## Stage 1

### Phase 0: baseline and analysis

- **0.1 Baseline.** Run `just verify` on the three lanes at the starting
  change and record the change ID, the `just port-coverage` counts and the
  `just bench-compare` figures in this file. Performance is not behaviour,
  but each phase exit reports it.
- **0.2 Dependency graph.** Build the graph of which module uses which
  (calls, types, constants) and add a section to this file with: the leaf
  modules, the cycles, each module's fan-in and fan-out, and the methods of
  `Game` that most modules call. It is used to check the tree in phase 2
  against the code (a directory whose members hardly use one another is the
  wrong grouping), to find the candidates for separate crates in stage 2,
  and to order the visibility work.
- **0.3 Verification inventory.** With the IDE's usage search, list every
  item of the game package whose only users are the drivers, the oracle
  crates, the fuzz crate or the benches, and every field and branch that
  exists for them. The list is the scope of phase 1.
- **0.4 Rules in `AGENTS.md`.** Add the rules above that outlast this plan
  (one kind of change per commit, renames through the IDE) under a
  "Refactoring" heading.

### Phase 1: verification out of the game (ADR 0013)

The target is the ADR's: the game package has no oracle-only fields,
functions, binaries or `cfg` branches, and verification packages depend on
the game, never the other way round.

- **1.1 A verification package for the drivers.** Create
  `crates/nethack-verification` (unpublished, a workspace member, not a
  default member): a library for what the drivers share, and the programs
  `replay`, `explore`, `dump_level`, `dump_levels` and `dump_dungeon`.
  `nethack-oracle` and `nethack-fuzzing` stay packages of their own and
  depend on it where they need the shared pieces. `data_archive` stays in
  the game: `just install` uses it. Update the scripts and recipes that
  build the drivers (`compare-*.sh`, `play-sweep.sh`, `bench-compare.sh`,
  `linux-x86-games.sh`, the `cargo build --bins` recipes), add the package
  to `just check` (which lints and tests the root and `nethack-fuzzing`
  only), and correct ADR 0011's recorded location.
- **1.2 Oracle startup.** `StartupOptions` is used by the drivers, the
  oracle and fuzz crates, the benches, and the game's own unit tests
  (`save_header.rs`, `lua.rs`), which cannot use a package that depends on
  the game. So it is split. A constructor for a seeded game with given
  options stays in the game, with no mention of the oracle (my call). The
  `NETHACK_ORACLE_*` handling, the shim oracle's argument parsing, its
  defaults (the player "Oracle", the fixed clock) move to the verification
  library. `give_supplies()` moves too: `Game::read_input()` calls it now,
  between the input hook and the key read, so the driver calls it at the
  end of its input hook, and `Game::supplies` goes. The task shows that the
  supplies arrive at the same point (`just supplied-sweep`,
  `just item-sweep`).
- **1.3 The RNG trace.** The game itself places the trace's marks
  (`"begin newgame"` and the dungeon marks in `Game::new_game_prelude()`,
  `"begin mklev"` and `"end mklev"` in `level_change.rs`). They become
  C-agnostic events of the game ("a new game begins", "a level is being
  made"), which an observer may listen to; ADR 0013 allows such interfaces
  (my call). `GameRng` keeps a C-agnostic way to observe draws. The trace's
  storage, the mapping of events to the oracle's labels and the C format
  (`RngDraw`, the formatter) move out. The draws themselves must not change:
  `just verify-oracle` and `just replay-sweep` after this task.
- **1.4 Window capture.** The game keeps one headless port, because its own
  unit tests, `Game::new()` and the dumplog (`Game::open_dump_log()` uses
  one as a placeholder) need a port that is not a terminal (my call; the ADR
  moves "oracle-only window capture", and this one is not oracle-only). The window trace in the shim oracle's format, and anything
  in the port that exists only for the comparison, move out.
- **1.5 Hooks and save description.** `input_hook` and `end_hook` are
  C-agnostic and stay ([ADR 0011](adr/0011-blocking-input.md));
  `prompt_waits`, which the game sets and only `explore` reads, is part of
  that hook's protocol: it stays, or becomes an argument of the hook.
  `saved_description` stops being a field of `Game`: the save codec gives
  it to a caller that asks.
- **1.6 Dump formats and the rest of the inventory.** Move the level and
  dungeon dump formatters (`Level::dump()`, `Game::dump_level()`) and
  whatever else 0.3 listed. They read fields from outside the game once
  moved; the task lists what they read, so that 3.3 keeps those readable.
- **1.7 Exit.** No item of the game package mentions the oracle except in
  prose about C's behaviour (the Oracle of Delphi does not count). Update
  `ARCHITECTURE.md` ("Crates and programs", "Hooks for verification") and
  `oracle-workflow.md`. `just verify` on the three lanes.

### Phase 2: the module tree

The tree below is the proposal as 0.2's graph changed it (see "Dependency
graph"). Inside a directory
the prefix goes (`monster_movement.rs` becomes `monster/movement.rs`), as
`AGENTS.md` asks for members of a type. Each directory is one task and one
or more move-only commits. `scripts/source-notices.py`, the doc links and
the users in `crates/`, `fuzz/` and `benches/` (130 `use` lines) change in
the same commit as the move. So does `gen_tables`
(`crates/nethack-oracle`), which writes `src/option_defaults.rs` and the
tables by path. A module with a directory of its own (`terminal/`,
`status_line/`) moves with it.

| Directory | Modules that move there |
| --- | --- |
| top level (stay) | `game`, `game_loop`, `flags`, `option_defaults`, `action_context`, `timer`, `rng`, `end_of_game`, `rumors`, `tributes` |
| `support/` | `util`, `string_util`, `c_qsort`, `calendar`, `regular_expression` |
| `program/` | `program_start`, `startup`, `unix`, `playground`, `configuration`, `system_options`, `version`, `mail`, `data_library` |
| `options/` (exists) | unchanged: `options.rs` is its root already |
| `interface/` | `window`, `window_helpers`, `terminal`, `message`, `status_line`, `menu_styles`, `pick_position`, `key_bindings`, `colors`, `dump_log` |
| `display/` | `display`, `vision`, `light`, `symbols`, `glyph_customization` |
| `command/` | `command`, `command_help`, `context_menus`, `item_actions`, `look`, `look_lists`, `enlightenment`, `chronicle`, `wizard_commands`, `wizard_reports` |
| `hero/` | `new_hero`, `hero_selection`, `role`, `attributes`, `hero_movement`, `hero_teleport`, `hero_liquids`, `hero_traps`, `hurtling`, `polymorph`, `polymorph_abilities`, `prayer`, `spell`, `ball_and_chain`, `sitting`, `petrification` |
| `combat/` | `hero_attack`, `hero_form_attacks`, `attack_effects`, `combat_damage`, `weapon`, `monster_attack`, `monster_fight`, `monster_missiles`, `hero_throwing`, `engulfing`, `seduction`, `theft`, `explosions`, `rays`, `artifact_hits` |
| `monster/` | `monster`, the other 17 `monster_*` modules, `slime_cures`, `shapechange`, `worm`, `player_monster`, `minions`, `wizard_of_yendor`, `revival`, `genocide`, `level_followers`, `pet`, `pet_attitude`, `pet_movement`, `priest`, `vault`, `steed`, `lycanthropy` |
| `shop/` | `shopkeeper`, `shop_dealings`, `shop_goods` |
| `object/` | `object`, `object_types`, `object_creation`, `object_names`, `discoveries`, `naming`, `erosion`, `container`, `inventory`, `pickup`, `worn`, `wishing`, `terrain_wishes`, `artifact`, `artifact_invocation`, `artifact_powers` |
| `action/` | `apply`, `tools_on_monsters`, `eat`, `eat_non_food`, `potion`, `thrown_potion`, `read`, `write`, `zap`, `wand_effects`, `wear`, `wield`, `engrave`, `music`, `lock`, `kicking`, `digging`, `invocation`, `stairs_and_dropping`, `fountain`, `untrap`, `detect`, `detection` |
| `dungeon/` | `dungeon`, `dungeon_init`, `level`, `level_change`, `teleport`, `trap`, `holding_traps`, `statue_traps`, `mines_and_boulders`, `drawbridge`, `ice`, `elemental_planes`, `region`, `sounds`, `dungeon_overview`, `quest`, `quest_text` |
| `level_generation/` | `level_generation`, `room_generation`, `corridor`, `cave_generation`, `maze_generation`, `special_level`, `special_rooms`, `rogue_level` |
| `lua/` (exists) | unchanged: `lua.rs` is its root already |
| `persistence/` | `save`, `restore`, `save_header`, `save_layout`, `save_structs`, `bones`, `score_file` |
| `tables/` (exists) | unchanged |

- **2.1 to 2.17**: one task per directory that receives modules. The
  directories depend on one another in a cycle, so the order is by how many
  outside modules name a directory's items by path, fewest first:
  `persistence/`, `shop/`, `level_generation/`, `program/`, `combat/`,
  `action/`, `hero/`, `display/`, `command/`, `interface/`, `support/`,
  `monster/`, `object/`, `dungeon/`. The tasks for `options/` (2.4),
  `text/` (2.7) and `lua/` (2.8) are cancelled: 0.2 left them nothing to
  move.
- **2.18 Split the largest files.** Split each file over 3,000 lines into
  submodules along its groups of C functions (`object_names.rs`, `zap.rs`,
  `hero_movement.rs`, `apply.rs`, `display.rs`, `potion.rs`,
  `monster_creation.rs`, `eat.rs`). Move-only, but for the `pub(super)`
  exception above.
- **2.19 Exit.** `ARCHITECTURE.md` describes the tree; `just naming-check`
  and `just port-coverage` pass with unchanged counts; `just verify` on the
  three lanes.

### Phase 3: visibility

After phase 1 the library's outside users are the program, the verification
packages, the fuzz crate and the benches.

- **3.1 Narrow `pub`.** One task per directory of phase 2. Each `pub` item
  with no user outside the crate becomes `pub(crate)`, and with none
  outside its directory `pub(super)` or private. The IDE's usage search
  gives the users; the compiler confirms.
- **3.2 Dead code.** Narrowing makes the compiler report items nothing
  uses. List them. An item with a `C:` marker is ported C that nothing
  reaches yet: it stays, with an `#[expect(dead_code)]` and the reason, so
  the marker counts hold. Anything else unused is removed.
- **3.3 Fields of `Game`.** ADR 0004 makes fields public within the crate,
  and stage 1 keeps that. Fields that are `pub` and need only `pub(crate)`
  are narrowed; the verification packages get accessors for what they
  observe.
- **3.4 Exit.** `just verify` on the three lanes.

### Phase 4: names

- **4.1 The deferred pairs.** The function pairs that the first naming
  cleanup left for after parity (`make_room_grave()` and `make_grave()`, `make_level_corridors()`
  and `Level::make_corridors()`, `set_terrain_of()`, `level_terrain_at()`):
  merge each pair if the bodies allow it without reordering anything
  random, otherwise name the two for their difference.
- **4.2 Names after the move.** With the tree in place, review each
  directory for names that repeat their path or no longer say what they
  hold (`stairs_and_dropping`, `mines_and_boulders`, `detect` beside
  `detection`). One task per directory, done at the same time as its 3.1
  task or after it.
- **4.3 C's integer aliases.** `Coordxy`, `XInt8` and `XInt16` (`lib.rs`)
  are replaced by the newtypes of phase 5 or by the plain integer. It needs
  those newtypes, so it is done in phase 5, before 5.4.
- **4.4 Exit.** Every naming item deferred to post-port is done or moved to
  phase 5, and the document that listed them (`naming-cleanup-questions.md`)
  is deleted.

### Phase 5: types

One task per family or type, smallest and least saved first. Each task
states which rule above it follows (enum, or newtype over the integer) and
why. Most of the families are in `src/tables/ids.rs`, which `gen_tables`
writes from the compiled C tables: there the generator changes, so that it
writes the typed constants and the table data that uses them, and the diff
of the generated files is reviewed like any other (my call).

- **5.1 Flag sets.** The bit-mask families become flag types: `W_*` (worn
  slots), `MM_*` (`makemon()` flags), `G_*` (generation flags), `M1_*` to
  `M3_*`, `MR_*`, `SPFX_*`, `ALLOW_*`, `SUPPRESS_*`, `PARANOID_*`. The first
  task decides between the `bitflags` crate and a hand-written newtype
  (I recommend `bitflags`: no proc macro, and its types hold unknown bits)
  and records it as a Y-statement.
- **5.2 Enumerations.** The families of alternatives become enums or
  newtypes with constants: `D_*`, `BL_*`, `LR_*`, `MIGR_*`, `MS_*`,
  `STRAT_*`, `CORPSTAT_*`, `TT_*`, `HL_*`, `MENU_*`, `LOG_*`, `P_*`, then
  `AD_*` and `AT_*`. Game-vocabulary names (`PM_*`, `ART_*`, object names,
  `S_*`) keep their spelling; they become constants of an index newtype in
  5.3, not enums.
- **5.3 Index newtypes.** Indices into the static tables and stores get the
  types `ObjectId` and `MonsterId` already have: the monster species
  (`PM_*`), the object type, the glyph, the artifact, the skill, the room
  number. `seen_levels` is keyed by `LevelAddress`, not `(i16, i16)`.
- **5.4 Coordinates.** `Coord` replaces `x, y` pairs in signatures (about
  590 sites) where the C passes both together. Bodies keep their
  arithmetic.
- **5.5 `Option` for "none".** Fields and returns that use a sentinel
  (`NON_PM`, `-1`, id `0`) become `Option` of the newtype, where C tests
  only "is it none". Where C does arithmetic on the sentinel or stores
  other out-of-range values, it stays an integer, with a comment that says
  so.
- **5.6 Exit.** The count of integer constants outside the tables and of
  `as` casts, before and after, goes into this file; `just verify` on the
  three lanes; `just bench-compare` shows no slowdown beyond noise.

### Phase 6: the end of stage 1

- **6.1** Update `README.md`, `ARCHITECTURE.md`, `CONTRIBUTING.md` and
  "After parity" in the porting plan.
- **6.2** Review stage 1 against the goals, and write the stage 2 plan from
  the dependency graph, rebuilt on the new tree.

## Baseline (0.1)

The starting change is `ksruyuqu` (`main` on 2026-12-22, git `f6a008c`).

- `just verify` passes there on macOS arm64 (run locally), and the `linux`
  workflow passed on it for Linux arm64 and x86-64.
- `just port-coverage`: 4,825 of 5,392 C functions (89.5%), 567 excepted.
- `just bench-compare` on macOS arm64, mean times of C and of the port:

  | Work | C | Rust | Rust is faster by |
  | --- | --- | --- | --- |
  | Levels | 107 ms | 54.1 ms | 1.98 |
  | Turns (1,000 commands) | 45.5 ms | 12.4 ms | 3.66 |
  | Save and restore | 19.7 ms | 7.5 ms | 2.65 |

Working in `jj` workspaces has two limits, found in 1.1. The comparisons
that play sessions (`save-sweep`, `long-save-sweep`, `endings`,
`exchange-tty`) fail from a workspace whose path is long, because C ignores
an environment value over 128 characters; and `build-shim-oracle.sh` rebuilds
the shim oracle when the root path changes, so a workspace must not share
the main checkout's `reference/` for that. So subagents run `just check` and
the short comparisons in their workspace with a `reference/` of their own,
and the orchestrator runs the sweeps in the main checkout.

## Dependency graph (0.2)

Built on 2026-12-22 from rust-analyzer's SCIP index of `src/` (`bin/`,
`main.rs` and `#[cfg(test)]` code left out): an edge from module A to B for
each resolved reference in A to an item defined in B, method calls on
`Game` included. 193 modules, 6,450 edges, 140,246 references. Five
functions' callers were checked against the IDE's search and matched. The
scripts and the edge lists are in `tmp/dependency-graph/` (not in version
control), for 6.2 to run again and for phase 3 (`symbol_users.tsv` lists
each item's users).

- **One knot.** 182 of the 193 modules are one strongly connected
  component, and still 150 when only edges of three or more distinct
  symbols count. No order of moves and no grouping removes that: it is what
  `impl Game` across 175 files means, and stage 2's question.
- **Leaves**: `tables`, `rng`, `c_qsort`, `calendar`, `regular_expression`,
  `system_options`, `data_library`, the crate root, and `util` and
  `string_util` above it. They could be a crate today.
- **A root**: nothing in the library uses `program_start`.
- **Most used** (modules using it): `game` 177, `tables` 165, `message`
  152, `display` 148, `level` 147, `rng` 135, `object` 133, `vision` 132,
  `flags` 129, `monster` 129, `object_names` 128.
- **Hubs by accident**: `teleport`, `vision` and `hero_movement` are widely
  used because they hold general queries (`is_on_map()`,
  `monster_at_position()`, `hero_at()`, `is_pool()`, `blind()`, `deaf()`,
  `terrain_at()`), not for their subject. Phase 4's reviews move such
  functions to the module of their subject.
- **Cohesion** of the proposed directories (share of a directory's
  references that stay inside it, the 20 hub modules left out):
  `persistence` 0.54, `shop` 0.30, `monster` 0.27, `program` 0.23,
  `interface` 0.23, `combat` 0.22, `dungeon` 0.16, `hero` 0.14, `action`
  0.13, `command` 0.11, `object` 0.10, `level_generation` 0.09, `display`
  0.06. `action/` and `combat/` use much and are used little, which suits
  them. `text/` had one internal reference and is dropped.
- **Modules the graph moved**: `colors` and `key_bindings` to `interface/`,
  `dungeon_overview` to `dungeon/`, `steed`, `lycanthropy` and
  `monster_weapons` to `monster/`, `quest_text` beside `quest`,
  `option_defaults` to the top level beside `flags`, `rumors` and
  `tributes` to the top level. Kept against the numbers, for their subject:
  `quest` in `dungeon/` (it leans to `hero/`, 46 references to 17),
  `symbols` and `glyph_customization` in `display/`, `region` in
  `dungeon/`.
- **Crate candidates for stage 2**: the leaves above; `program_start` into
  the program; `persistence/` (24 outside modules use it, through 120
  references, 44 of them `dungeon_overview` to `save_layout`); `lua/` with
  `level_generation/` (399 references in). The other ten directories are
  the knot.

## Verification inventory (0.3)

What phase 1 moves, splits or keeps, found with the IDE's search and `rg` on
2026-12-22. It corrects phase 1 above where the two differ.

**1.1 Drivers.** The five drivers have no `C:` markers. `replay.rs` already
holds the shim-format window trace (`window_trace`, `shim_event`), and
`dump_level.rs` and `dump_dungeon.rs` each have a copy of the trace
formatter; these go to the verification library. Besides the recipes and
scripts named in 1.1, these change: `replay-sessions.py` and
`exchange-tty.py` (`target/debug/replay`), `compare-all-levels.sh`,
`compare-dungeon.sh`, the stand-in `cargo` of `linux-x86-games.sh` (it
accepts only the exact arguments used now), `naming-check.py` and
`source-notices.py` (both read `src/` only, and must cover the new
package). `cargo build --bins` builds default members only, so each recipe
names the package. Docs that name the drivers: `ARCHITECTURE.md`,
ADR 0011, `oracle-workflow.md`, `compatibility-baseline.md`.

**1.2 Startup.** No Rust code reads `NETHACK_ORACLE_*`; the oracle's part is
`from_args()`, the defaults, `start()`, the shim's `NETHACKOPTIONS` assembly
and the supplies. Users of `StartupOptions`: the drivers, the benches, six
fuzz entry points, the oracle library and 18 of its test files, and five
library unit tests (`startup.rs`, `save_header.rs`, `lua.rs`), which need
the constructor that stays. The supplies call that moves into the drivers'
hooks must skip when `prompt_waits` is set, as `read_input()`'s place does
now. `give_supplies()` uses six `pub(crate)` items (`set_terrain_if_allowed`,
`make_schroedingers_box`, `connect_fort_ludios`, `terrain_at`,
`alignment_to_mask`, `AM_SANCTUM`), which become `pub`. The markers `C:
plname`, `C: align` and `C: flag.h:wizard` exist only on `StartupOptions`
fields: they move to the `Game` fields that hold those values.

**1.3 RNG trace.** `trace_mark()` is called from game code in five places
(labels "begin newgame", "begin init_dungeons", "end init_dungeons", "begin
mklev", "end mklev"); `start_trace()` 45 times in 21 oracle test files. The
nine `#[track_caller]` attributes in `rng.rs` exist for the trace's call
site: they stay, and the draw observer receives the `Location`. Two library
unit tests (`game.rs`, `rng.rs`) read the trace and are rewritten against
the observer.

**1.4 Window.** The headless port and its events stay whole: its name
(`"shim"`), capabilities and prompt defaults are the shim oracle's, the game
compares `window.name()` in `options.rs` and `inventory.rs`, and the replays
depend on it. The shim-format trace is in `replay.rs` already. What is left
of 1.4 is wording, and a decision recorded here: the port keeps the name
`"shim"`, because changing it changes what the comparisons see.

**1.5 Hooks.** `input_hook` and `end_hook` are used by the program too
(`program_start.rs`: the exit, and refreshing `Game::now`), so they stay;
`ARCHITECTURE.md` says otherwise and is corrected. `saved_description` is
set by `save.rs` and `bones.rs` in the middle of play, where no caller can
ask for it: it becomes the argument of a C-agnostic "file written" hook.
The codec's tracking of which bytes carry meaning stays, as the codec
describing itself.

**1.6 Dumps and the rest.** Move: `Level::dump()` (reads `cells`, which is
`pub(crate)`, the rooms, doors, stairs and objects), `Game::dump_level()`,
`DungeonTopology::render()` (only `dump_dungeon` uses it) and
`ObjectStore::object_trees()`/`tree()` (only oracle tests). Stay:
`Game::goto_new_level()` (no game caller, but a unit test, the benches and
the fuzz crate make levels with it), `Game::now` and
`GameRng::uses_system_seeds` (an injectable clock and seed; only their doc
wording changes), `REFERENCE_DAT_DIR` (NH-114: `Game::new()` defaults to
it, which puts a build-tree path in the shipped program). None of the
moving items has a `C:` marker. The game has no `cfg` branch for the
drivers.

## Phase 1 as done

The game package now has no oracle-only field, function, program or `cfg`
branch. `crates/nethack-verification` holds the five drivers and a library:
`rng_trace`, `oracle_startup`, `level_dump`, `dungeon_dump` and
`object_trees`. The oracle and fuzz crates depend on it; the game does not.
What the game offers in their place, none of it naming the oracle:

- `GameRng::set_observer()`: an observer of the core stream's draws and of
  the game's phases (`GamePhase`: a new game begins, the dungeon is laid
  out, a level is made), which the five trace marks became.
- `Game::saved_file_hook`, called with a file's description when a save or
  a bones file has been written, in place of `Game::saved_description`.
- `startup::StartupOptions`, reduced to the properties of a game (seed,
  name, role, clock, options); the shim's command line, defaults, fixed
  clock and supplies are `oracle_startup::OracleOptions`. The drivers give
  the supplies from their input hooks; `Game::supplies` is gone.
- Made `pub` for the moved code: `LEVEL_NAMES`, `lua::des` and
  `alignment_to_mask()`, `AM_SANCTUM`, and `Game::set_terrain_if_allowed()`,
  `make_schroedingers_box()`, `connect_fort_ludios()` and `terrain_at()`.
  Phase 3 keeps these, and the fields the dumps read, readable.

Left as they were, by decision: the headless port with the name `"shim"`
(1.4), `input_hook`, `end_hook` and `prompt_waits` (the program uses the
hooks), the save codec's description of its own bytes, and comments that
say where C or a comparison explains a choice.

## Phase 2 as done

`src/` went from 195 flat modules to 16 directories with their roots, 12
files that stay at the top level, and `tables/`: 266 files in all. Each
directory is one move-only commit, and each of the nine files over 3,000
lines one split commit; `ARCHITECTURE.md` has the tree.

- Dropped prefixes left some names twice, as siblings by subject:
  `monster/names` and `object/names`, `monster/creation` and
  `object/creation`, `monster/trap` and `dungeon/trap`, `monster/sounds`
  and `dungeon/sounds`. Every user names them by their full path. Phase 4
  reviews them.
- Kept against the prefix rule: `monster/monster_type` (`type` is a
  keyword), `shop/shopkeeper`, `program/program_start`.
- Split: `object/names`, `lua/des`, `action/zap`, `hero/movement`,
  `action/apply`, `display`, `action/potion`, `monster/creation` and
  `action/eat`. `options/table.rs` (3,930 lines) is one table and stays
  whole. A check of each split found every line of the old file in the new
  ones.
- Visibility widened by moves and splits, for phase 3 to settle:
  `interface::menu_styles` (a private module, now `pub(crate)`), and 69
  private items that a split parted from their callers (`pub(super)` or
  `pub(in crate::lua)`), 53 of them the callbacks of the two dispatchers in
  `lua/des.rs` and `action/apply.rs`.
- Nothing that depends on a source path reaches the game's output. The
  RNG observer's caller location does change, and the comparisons ignore
  it.

Verified with `just verify` on macOS arm64 after each batch and on Linux
arm64 at the end; `just port-coverage` unchanged throughout. The x86-64
lane runs in CI only (`just linux-x86` cannot build its image here, NH-115),
so the exits of phases 1 and 2 are ticked when CI has passed on a push.

## Phase 3 as done

One analysis computed, from a rust-analyzer index of the whole workspace,
the narrowest visibility of every item in `src/` that compiles; a script
applied it directory by directory, in the order the directories depend on
one another (`tmp/visibility/`, not kept in the repository).

- 3,649 of 6,454 items narrowed. `pub` functions outside `src/tables/` went
  from 2,224 to 394; what stays `pub` is what the program, the oracle
  crates, the fuzz crate and the benches use.
- **3.2 went into the 3.1 commits.** `just check` denies warnings, so a
  commit that narrows must settle the dead code it exposes; each commit's
  body lists it. 45 items of ported C that nothing calls yet stay, with
  `#[expect(dead_code, reason = ...)]`; 7 that only tests use are
  `#[cfg(test)]`; 5 functions with no marker and no user were removed
  (`Game::is_room_floor`, `monster_in_temple`, `is_room_terrain`,
  `is_unpaid_in_pack`, `MonsterStore::is_empty`).
- **3.3 without accessors.** 95 fields of `Game` and 9 of `Level` became
  `pub(crate)`. The fields of `Hero`, `Flags`, `Monster` and `Object` stay
  `pub`: the oracle library copies those structs field by field, and
  accessors would have meant about 420 of them.
- The generated tables stay `pub`: narrowing them would tie the generator
  to who uses each constant today.
- A narrower item can make a call resolve to another item of the same name
  without an error. Marking every narrowed item deprecated in the trees
  before and after, and comparing all 48,500 uses, found no such change.

## Phase 4 as designed

The review (`tmp/naming/`) found that most changes cross directories, so the
work is ordered by kind, not by directory, and the per-directory tasks are
closed against the commits that touch each directory:

1. **Merge duplicates**: functions with identical bodies become one (the
   terrain getters and setters of 4.1, seven copies of `plural`, and
   others). A merge is its own kind of commit; `just port-coverage` must
   not change. Pairs that are only probably the same stay apart.
2. **Relocate** functions that sit in a module for C's reasons (map queries
   out of `dungeon/teleport.rs`, hero properties out of `display/vision.rs`,
   inventory and wielding out of `hero/new_hero.rs`). A function that moves
   between files does not show as a rename, so each such commit is checked
   by script: every line removed reappears unchanged. It may widen an item
   to `pub(super)` or `pub(in ...)` where the move parts it from a caller,
   as a split may.
3. **Module changes**: `stairs_and_dropping` splits into `stairs` and
   `drop`; `mines_and_boulders` dissolves into the trap-effect modules;
   renames such as `action/detect` to `search`.
4. **Item renames**, through the IDE.

Not done: `get_` and `do_` prefixes (clear enough, high churn); the pair
`Level::make_corridors()` and `Game::make_level_corridors()` keeps its
names, since the two differ and no shorter pair of names says how.

## Phase 4 as done

99 commits in the order above: 16 merges of duplicates, 54 moves of
functions to the module they belong in, 14 module changes (12 renames, the
split of `stairs_and_dropping`, the end of `mines_and_boulders`), then 13
commits of item renames through the IDE and two that settle the first
naming cleanup's leftovers (`docs/naming-cleanup-questions.md` is gone; the
exceptions list is regrouped).

- `just port-coverage` did not change in any commit: a merge keeps every
  `C:` marker of the functions it joins.
- Each move between files was checked by script: every line it removes
  reappears unchanged.
- Left for stage 2, since each needs a decision about meaning and not only
  a name: pairs that are probably but not provably the same
  (`visible_control`/`visible_char`, the alignment and stoning pairs,
  `report_monster`/`report_form`, `use_up_food`/`use_up_offering`);
  constant prefixes not expanded (`TT_*`, `ACH_*`, `LR_*`); `PLNMSG_*`
  and `G_GONE`, each defined in several files.

Verified with `just verify` on macOS arm64 after the structural commits and
again after the renames, on Linux arm64 at the end, and on x86-64 by CI.

## Phase 5 as designed

A design record per family is in `tmp/types/`. What it changed in the plan:

- **The field's width wins.** Where constants and the field that holds
  them disagree (`AT_*`/`AD_*` are `i32` constants in `u8` fields), the type
  wraps the field's integer.
- **Enums only where nothing is saved.** The rule above stands: a family
  that reaches a save file becomes a newtype, since a damaged save can hold
  any value. `MS_*` becomes an enum; the others newtypes.
- **Typed constants stay module-level** (`pub const MM_ANGRY:
  MonsterCreationFlags`), so users' `use` lines hold.
- **Left as integers**, each with a comment saying why: `D_*` (one of
  eight meanings of C's `rm.flags`, compared by order), `MIGR_*` (stored
  inside the worn mask), `CORPSTAT_*` (in `spe`), `HL_*` (packed with a
  colour), `MR_*` (built by shifting property indices), skill levels and
  glyphs (arithmetic throughout). Their duplicate definitions are merged.
- **Order**: duplicates and the generator first; then the families outside
  the generator; then the generated ones in a chain, species last among the
  indices; `W_*` alone; then 5.5 and 5.4.

## Phase 5 as done

65 commits. What the code has now, each type over the integer its field
had, with the save codec reading and writing the same bytes:

- **Flag sets** (`bitflags`, every bit kept): `StepPermissions`,
  `NameSuppression`, `ChronicleEvents`, `ParanoidConfirmations`,
  `MonsterCreationFlags`, `ArtifactEffects`, `GenerationFlags`,
  `SpeciesStatus`, `MonsterFlags1` to `3`, `MonsterStrategy`, `WornSlots`.
- **Newtypes**: `Species`, `ObjectTypeId`, `SkillKind`, `ArtifactNumber`,
  `AttackKind`, `DamageType`, `LevelRegionKind`, `MenuStyle`, `HeroHold`.
- **One enum**: `MonsterSound`, the only family that is never saved.
- **`Coord`** holds ten stored positions (a monster's, an object's, the
  hero's previous position and travel goal, and others) and is passed to
  102 functions.

| | before | after |
| --- | ---: | ---: |
| integer constants outside the tables | 1,101 | 948 |
| integer constants in the tables | 1,629 | 382 |
| `as` casts to an integer type outside the tables | 4,335 | 3,512 |

Where it came out smaller than planned:

- **5.4**: 104 of 517 `x, y` pairs became a `Coord`, not the 200 to 250
  expected. A signature changed only where about half its callers already
  hold the point as one value; `hero_at`, `terrain_at`, `is_pool` and their
  like are called from loops with separate variables and stay as they are.
- **5.5**: three conversions (`shapeshifter_of()`, `mix_type()`, the empty
  slots of the artifact discoveries), not some forty. The species fields
  are compared by order against `LOW_PM`; two are saved wider than
  `Species`; and the 24 id fields are compared with ids that a restored
  game may hold as 0, so `None` would change those results. Each has a
  comment at its definition.
- The rule that the codec rejects nothing it accepted ruled out the range
  checks the design records proposed; NH-116 tracks them as a bug to fix
  on its own.

The `W_*` commit, whose rewrite was scripted, was read hunk by hunk by a
second reviewer (415 hunks, no difference).

Exit (5.6): `just verify` passes on macOS arm64 after each batch and on
Linux arm64 at the end; x86-64 is CI's. `just bench-compare` shows no
slowdown: the port is 1.94, 3.70 and 2.62 times faster than C for levels,
turns and saves (1.98, 3.66 and 2.65 at the start; C's own times moved by
more than that between the two runs).

## The graph at the end of stage 1 (6.2)

Rebuilt as in 0.2 (`tmp/dependency-graph-stage1-end/`).

| | 0.2 | now |
| --- | ---: | ---: |
| modules | 193 | 207 |
| edges | 6,450 | 6,470 |
| largest strongly connected component | 182 | 191 |
| the same, edges of three or more symbols | 150 | 154 |

- The knot is unchanged, as expected: stage 1 moved code, not calls.
- The hubs by accident shrank: modules using `teleport` went from 121 to
  49, `vision` from 132 to 106, `hero/movement` from 93 to 81.
- **A step back**: `tables` and `support/util` are no longer leaves. The
  types `WornSlots`, `SkillKind`, `MonsterCreationFlags`,
  `MonsterStrategy`, `SpeciesStatus` and `Coord` are defined in game
  modules and used by the tables (293 references). Moving them down is the
  first phase of stage 2.
- Cohesion by directory is within 0.04 of 0.2's, except `interface` (0.23
  to 0.30).

Reviewed against the goals: 1 (verification out of the game), 2 (a module
tree) and 3 (the public surface) are met as planned. 4 (types) is met for
the constant families and indices, and only in part for coordinates and
"none" values, for the reasons in "Phase 5 as done". The stage 2 plan is
[refactoring-plan-stage-2.md](refactoring-plan-stage-2.md); the summary of
stage 1 is [refactoring-stage-1-summary.md](refactoring-stage-1-summary.md).

## Stage 2 (outline)

Superseded by [refactoring-plan-stage-2.md](refactoring-plan-stage-2.md),
written at the end of stage 1 from the rebuilt graph. The outline as it
stood when stage 1 began:

Stage 2 begins with an ADR that supersedes the parts of
[0004](adr/0004-game-state-model.md) and of the porting rules that keep
bodies in line with C. Matching C's behaviour, draw for draw and byte for
byte, stays the rule; only the shape of the code is freed. What it is
expected to cover:

- **`Game` taken apart** into subsystems that own their state (the hero,
  the level, the stores, messages, the dungeon), with functions that borrow
  what they use and not the whole game.
- **Crates** where the graph has real boundaries: the tables and plain
  types, the engine, the tty port, the program.
- **Functions reshaped**: long C functions split, `goto`-shaped control flow
  and output parameters replaced, iterators over the id-linked lists in C's
  order.
- **Errors**: `Result` with `thiserror` types where C returns codes, and
  where the port panics on what cannot happen.
- **Tests**: unit tests of the subsystems, which a single `Game` makes
  hard now.

Decisions it has to make: what becomes of the `C:` markers,
`just port-coverage` and `just naming-check` once bodies no longer line up
with C; how a divergence is traced back to C without them; and whether C's
fixed capacities and integer widths stay inside the game or only at the
save codec.

## Open points

- 1.2 keeps a constructor for a seeded game in the game package, for its
  tests and benches.
- 1.3 adds C-agnostic events to the game where it places the oracle's trace
  marks today.
- 1.4 keeps a headless window port in the game package.
- 5 changes the table generator so that the generated constants are typed.
- 3.2 keeps ported functions that nothing calls, to conserve markers.
- 5.1 recommends the `bitflags` crate, a new dependency.
- The directory names in phase 2 are proposals.

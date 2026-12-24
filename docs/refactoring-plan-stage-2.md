# Refactoring plan, stage 2

Status: approved on 2026-12-23. Phases A and B are done (2026-12-23); see
"Phases A and B as done". Phases C to G are not started.

[Stage 1](refactoring-plan.md) reorganised the code and kept every function
in line with the C function it ports
([summary](refactoring-stage-1-summary.md)). Stage 2 gives the game the
structure it should have in Rust. The rule that does not change: the game
matches C NetHack (5.0.1 since [ADR 0020](adr/0020-move-to-nethack-5.0.1.md),
5.0.0 before), draw for draw and byte for byte, and `just verify`
on every lane says so. The rules for every task in the stage 1 plan hold
here too, except where a decision below replaces one.

## What the measurements say

The dependency graph was rebuilt at the end of stage 1 (the method of
[0.2](refactoring-plan.md#dependency-graph-02); scripts and results in
`tmp/dependency-graph-stage1-end/`, not in version control).

- **The knot is as it was.** 191 of 207 modules are one strongly connected
  component (182 of 193 before), 154 when only edges of three or more
  symbols count (150). Stage 1 moved code to where a reader looks for it;
  it did not change who calls whom, and was not meant to.
- **`Game` cannot be borrowed in parts yet.** `Game` has 150 fields, which
  fall into 14 groups (hero, stores, level, dungeon, RNG, options, context,
  display, interface, the discoveries, time, program, level generation,
  Lua). Of 4,602 `impl Game` functions, 31% name fields of one group only
  and 13% of none; but counted with everything they call, 70% reach four
  groups or more, and only 14% stay within one. The call graph has one
  cycle of 2,108 functions.
- **Messages are the widest thread in that cycle.** `print_message()` is
  called 657 times from inside it, and 150 modules use `interface/`
  through 7,177 references. A function that only reports what happened
  takes the whole game to do it.
- **The RNG and the stores come next**: 1,021 functions draw, 2,035 touch
  the object or monster store, 1,986 the hero. Hero with stores is the
  closest pair of groups (they are used together in a third of the
  functions that use either).
- **Real boundaries, small ones:**
  - the tables, the RNG and `support/` would be a crate after five edges
    are cut (293 references). Stage 1 added them: the types `WornSlots`,
    `SkillKind`, `MonsterCreationFlags`, `MonsterStrategy`, `SpeciesStatus`
    and `Coord` are defined in game modules and used by the tables.
  - `interface/terminal`, the tty port, is used through 4 references, all
    from `program/`. It uses 646, of which 462 are the window layer.
  - `program/command_line` is a root.
  - `persistence/` is used by 23 modules through 118 references, and
    `lua/` with `level_generation/` by 46 through 352. Both use the rest of
    the game thousands of times, so neither is a crate before `Game` is
    apart.
- **Function shape**: 123 functions are over 150 lines and 17 over 300
  (`report_powers` 648, `make_monster` 438, `go_to_level` 427). 59
  functions have integer or boolean `&mut` out-parameters. 281 return
  named integer codes, 193 of them the `ECMD_*` command results.
  Non-test code has 708 `.expect()`, 74 `panic!` and 14 `unreachable!`.

## Decisions to make first

All four were decided as recommended, on 2026-12-23, and are ADRs
[0016](adr/0016-stage-2-frees-structure.md),
[0017](adr/0017-c-markers-many-to-many.md),
[0018](adr/0018-c-widths-stay-in-stage-2.md) and
[0019](adr/0019-three-crates.md).

1. **What stage 2 frees.** An ADR that supersedes the parts of
   [0004](adr/0004-game-state-model.md) that make `Game` one struct, and
   the porting rule that a body follows its C function. Recommendation:
   free the shape of state and of functions; keep C's order of effects
   wherever it shows (RNG draws, messages, list order, save bytes).
2. **The `C:` markers.** Once a C function is spread over several Rust
   functions, or several are one, what do the markers,
   `just port-coverage` and `just naming-check` mean? Recommendation: keep
   the markers as a many-to-many index (a Rust function lists every C
   function it carries part of), keep `port-coverage` as "every C function
   is named somewhere", and drop nothing: tracing a divergence back to C
   is what they are for, and stage 2 makes divergences more likely, not
   less.
3. **C's widths and capacities.** Do `i16` coordinates, `i8` skill ids and
   fixed array sizes stay in the game's types, or only at the save codec?
   Recommendation: leave them in stage 2. Changing a width changes
   overflow, and C's overflow is behaviour the comparisons check. Revisit
   per type, with a proof for each, after the structure is done.
4. **How far to split crates.** Recommendation: three for now (plain data;
   the engine; the tty port and program), and more only where the graph
   shows a boundary after phase C.

## Phases

Ordered so that each makes the next one smaller, and each ends with the
same measurements taken again.

### A. The data crate

Move the six types named above to where the tables can use them without
the game (a move-only commit each), then make the tables, the RNG,
`support/` and the plain types a crate. Exit: the crate builds alone; the
graph shows no edge from it to the game.

Small, mechanical, and it removes the step back that stage 1 made.

### B. Group `Game`'s fields

Turn the 14 groups into structs that `Game` holds (`game.hero_state`,
`game.world`, `game.session`, names to be reviewed), without changing any
function's receiver. Each group is one commit of field moves: paths
change, nothing else. The groups come from the measured co-use, not from
C's `struct you`, `context` and `flags`.

Exit: every field of `Game` is in a group; the save codec lists the same
fields in the same order.

### C. Functions that borrow what they use

The core of stage 2, and the long part.

1. **Messages first.** Give message output a receiver that is not the
   whole game: either a `Messages` subsystem borrowed beside the others,
   or a queue of events that the caller drains. The order of messages and
   of the display flushes between them is behaviour, so this is the step
   most likely to show in a comparison. It needs its own design record
   and a spike before the plan for it is fixed.
2. **Then the RNG**, which is already one field: pass `&mut GameRng`.
3. **Then leaf functions by group.** A function that, with its callees,
   touches one group becomes a method of that group's struct; then those
   touching two take two borrows. Work from the leaves of the call graph
   inwards, a module at a time. The measurement to watch is the share of
   functions that reach one or two groups with their callees: 24% today.
4. **Stop where it stops paying.** Functions that are the game's
   orchestration (a turn, a command, an attack) will still take the game.
   The plan does not set a target for that share before step 1 has shown
   how far the cycle opens.

Exit: the measurement, the list of what still takes `&mut Game` and why.

### D. The tty port and the program as crates

After C.1, `interface/terminal` needs only the window layer. Move the
window port's trait and the types it names to the engine's public surface,
and the tty port and `program/` to their own crates. Exit: the engine has
no terminal code and builds without ncurses.

### E. Function shape

In the modules that phase C has reached, and not before (reshaping a
function that is about to change receiver is work done twice):

- the `ECMD_*` and `ATTACK_*` codes become types (a flag set and an enum,
  by the stage 1 rules: neither is saved);
- out-parameters become return values, 59 functions;
- the 17 functions over 300 lines are split along the phases their C
  comments already name, each split checked by the sweep nearest it;
- iterators over the id-linked lists, in C's order, replace hand-written
  walks.

### F. Errors

Sort the 796 panicking sites into three kinds: cannot happen (stays, with
its reason), a damaged file (becomes an error from the save codec, which
is where NH-116 belongs), and C's own `panic()` and `impossible()` (stay,
they are behaviour). `Result` with `thiserror` types where C returns a
status that callers test.

### G. Tests

Unit tests of the subsystems that phase C made borrowable. They are the
reason to do C at all, beyond readability: today a test of one rule needs
a whole game.

## Phase A as designed

Seven tasks, serial (each changes `use` lines across the tree).

1. `WornSlots` from `object/worn.rs` to `tables/mod.rs`, beside `Species`
   and the other types the tables already define.
2. `SkillKind` from `hero/new_hero.rs` to `tables/mod.rs`.
3. `MonsterCreationFlags` and `MonsterStrategy` from `monster.rs` to
   `tables/mod.rs`.
4. `SpeciesStatus` from `game.rs` to `tables/mod.rs`.
5. `Coord` from `dungeon/level.rs` to a new `support/coord.rs`.
6. The crate: `tables/`, `rng.rs` and `support/` become
   `crates/nethack-data`. The table generator writes there. The game's 220
   files that name `crate::tables`, `crate::rng` or `crate::support`, and
   the 32 in the other crates, name the new crate.
7. Exit: the crate builds and tests alone; the graph, rebuilt, has no edge
   from it to the game; `just verify` on every lane; `just gen-tables`
   reproduces the generated files byte for byte.

Each of 1 to 5 is a move-only commit, with its constants and `impl`
blocks. The generator's source printers name the types by path, so they
change in the same commit, and `just gen-tables` must reproduce the
regenerated files.

**Decided (6), 2026-12-23:** the game's files name the new crate; no
re-export. The reasoning: the "no `pub use` at the old path" rule says the game's
files name `nethack_data::tables` and not `crate::tables`. That is the
recommendation: about 250 files change one line each, mechanically, and
the code then says where a thing lives. The alternative, re-exporting the
three modules from the game's crate root, changes nothing else and hides
the boundary.

## Phase B as designed

Approved on 2026-12-23, with the three recommendations below.

What a group struct buys: a function that uses several fields of one group
can become a method of that group, borrowing nothing else. Rust already
lets two fields of `Game` be borrowed apart, so a field that is a
subsystem by itself gains nothing from a wrapper. The proposal therefore
leaves the busiest single fields where they are and groups what sits
around them.

| Struct (name proposed) | Fields | Holds | Functions that name it today |
| --- | ---: | --- | ---: |
| stay at the top of `Game` | 8 | `hero`, `level`, `objects`, `monsters`, `rng`, `flags`, `topology`, `window` | 1,616 / 827 / 1,286 / 1,026 / 1,019 / 354 / 289 / 240 |
| `LevelGeneration` | 18 | the state of a level being made: maze bounds, the map origin, the current room, the Lua slots | 91 |
| `LuaCore` | 4 | the kept Lua state and its callbacks | 13 |
| `Program` | 13 | the playground, data files, lock and process facts, exit status | 116 |
| `Clock` | 5 | the move counter, the time of day, the game's start, play time | 163 |
| `Interface` | 10 | the windows, status lines, message state, hooks | about 110 without `window` |
| `Display` | 11 | vision, what the map shows, symbols, glyph buffers | 498 |
| `Options` | 11 | instance flags, the options table, key bindings, system options | about 420 without `flags` |
| `Context` | 17 | the loop's and the current action's state (C's `context`, `gm`, `gn`) | 647 |
| `Catalog` | 9 | what the game knows of types: monster and object types, vitals, artifacts, fruits | 680 |
| `DungeonState` | 4 | seen levels, level info, the oracle's offsets | about 25 without `topology` |
| `LevelExtras` | 9 | what belongs to the current level beside the map: lights, timers, stair destinations | about 60 without `level` |
| `Party` (or in `Hero`) | 26 | what belongs to the hero beside C's `u`: worn items, inventory, role, race, the spellbook, names, the track | about 700 without `hero` |
| `Travellers` | 4 | migrating monsters and objects, the bill, following pets | about 45 |

Order: the groups few functions use first (`LuaCore`, `LevelGeneration`,
`Program`, `Clock`), which try the method where a mistake is cheap; the
hero's group last. One commit per group: the fields move, every
`game.field` becomes `game.group.field`, nothing else. The save codec
names fields one by one and keeps its order.

**Decided, as recommended:**

1. Whether the eight busiest fields stay at the top (recommended), or
   every field goes into a group for uniformity. Moving them would rewrite
   several thousand lines for no borrow that is not possible today.
2. The names. `Party`, `Travellers`, `LevelExtras` and `DungeonState` are
   placeholders for groups that have no word in the game's vocabulary.
3. Whether the hero's 26 satellite fields should instead move into `Hero`
   itself. `Hero` is C's `struct you`, which the save codec and the oracle
   copy field by field, so they would have to be told apart there.
   Recommended: a separate struct.

The field list per group is in
`tmp/dependency-graph-stage1-end/game_fields.out`; the design record for
each commit is written from it when the grouping is approved.

## Phases A and B as done

Done on 2026-12-23, in 28 commits. The measurements were taken again on
the result (`tmp/dependency-graph-stage2-ab/`, not in version control).

### Phase A

Tasks 1 to 5 went as designed. Task 6 took two commits, because of one
thing the design missed: 158 methods of `MonsterType` (the `mondata.h`
macros and `mondata.c` predicates) were defined in game modules, and Rust
does not allow inherent methods on another crate's type. None of them
touches `Game` or `Monster`, so they moved first, to a hand-written
`tables/monster_type.rs`, and the crate followed. The data crate therefore
holds the pure queries on the monster table as well as the tables.

| | before | after |
| --- | ---: | ---: |
| references from tables, RNG and support to the game | 293 | 0 |
| `nethack-data`'s dependencies | | `bitflags`, `libc` |
| references from the game to the data crate | 29,543 | 41,318 (`Coord` and the predicates are now counted there) |
| files that name the new crate | | 222 in the game, 34 in the other crates |

What to know about the result:

- About 30 items became `pub` because the crate boundary parts them from
  their users (the list is in the crate commit's message). Among them are
  RNG internals such as `GameRng::init_random`.
- `nethack-data` has a feature, `test-support`, that compiles the RNG's
  test helpers for one unit test of the game. The game enables it as a
  dev-dependency only.
- `build_options_*.txt` moved with `tables/`; `program/version.rs`
  includes them by a relative path into the other crate. They are game
  text and could move back.
- `port-coverage`, `naming-check`, `source-notices`, `just check`,
  `check-miri` and `check-asan` cover the new crate. The naming check used
  to skip every path containing `tables`; it now skips generated files and
  `tables/mod.rs`, whose seven old naming problems are NH-144. NH-144
  fixed them, and the check now skips only generated files.
- `just gen-tables` reproduces the generated files byte for byte, and the
  ten generated tables are byte-identical to those before the move.

### Phase B

All 13 groups were made, in the order designed, each as a commit of field
moves and, where a field then repeated its struct's name, a rename commit.
No call site needed a reordering, a clone, a new binding or a changed
borrow. `Game` has 21 fields, where it had 150.

| Struct | `Game`'s field | Fields | Defined in | Name in the design |
| --- | --- | ---: | --- | --- |
| `CoreScript` | `core_script` | 4 | `lua/core_state.rs` | `LuaCore` (taken: it is the kept Lua state's type) |
| `LevelGeneration` | `level_generation` | 18 | `level_generation.rs` | |
| `Clock` | `clock` | 5 | `game.rs` | |
| `Program` | `program` | 14 | `program.rs` | |
| `DungeonState` | `dungeon_state` | 4 | `dungeon.rs` | |
| `OffLevelLists` | `off_level_lists` | 4 | `game.rs` | `Travellers` (a shop bill's used-up objects travel nowhere; the four lists share being on no level's map) |
| `LevelExtras` | `level_extras` | 9 | `game.rs` | |
| `Interface` | `interface` | 10 | `interface.rs` | |
| `Display` | `display` | 11 | `display.rs` | |
| `Options` | `options` | 11 | `game.rs` | |
| `Context` | `context` | 17 | `game.rs` | |
| `Catalog` | `catalog` | 9 | `game.rs` | |
| `HeroExtras` | `hero_extras` | 26 | `game.rs` | `Party` (in a game that means companions) |

The eight designed fields stay at the top of `Game`, and every other field
is in a group. Two were placed last, each in a commit of its own.
`oracle_offsets` went into `DungeonState`, where the design lists it,
though it records positions in the oracles file more than a fact of the
dungeon. Decided on 2026-12-24: it stays there for now and gets a
struct of its own in `rumors.rs` in phase C, when the functions that load
the offsets and take one become that struct's methods. `strong_seed` was the RNG group's second field in the
measurements and was missing from the design's table; it went into
`Program`, with the other facts given at startup. `made_branch` and
`ransacked` (in `LevelExtras`) are only touched while a level is made and
may belong in `LevelGeneration`; they were left where the design put them.

Fields renamed because they repeated their struct's name: `CoreScript`'s
`state`, `callbacks_available`, `callback_counts`; `Program`'s `state`,
`name`; `Display`'s `state`, `statics`; `Options`' `state`, `system`;
`Context`'s `action`; `HeroExtras`' `track`, `track_count`, `track_index`.

The save codec reads and writes the same fields in the same order: only
paths changed in it, and the three save sweeps pass.

### What the grouping changed, measured

Nothing in what functions touch, as intended: at the 14 groups of stage 1
the shares are the same to the percent (`impl Game` functions that use
0/1/2/3/4+ groups: 13/31/25/15/16% directly, 1/13/11/6/70% with their
callees), the call-graph cycle is still 2,108 functions, and 657 of them
call `print_message()`. The game's largest module cycle is 190 of 199
modules (152 by edges of three symbols or more).

What phase C starts from: the functions that take the game and name one
group struct only. The table was measured before `oracle_offsets` and
`strong_seed` were placed, which adds one function to `dungeon_state`'s
"only it" columns and none to `program`'s.

| Struct | Functions naming it | Only it, directly | Only it, with callees |
| --- | ---: | ---: | ---: |
| `hero_extras` | 790 | 83 | 39 |
| `catalog` | 680 | 76 | 42 |
| `context` | 647 | 78 | 33 |
| `display` | 498 | 37 | 17 |
| `options` | 471 | 113 | 40 |
| `clock` | 163 | 5 | 3 |
| `interface` | 134 | 33 | 27 |
| `program` | 116 | 27 | 10 |
| `level_generation` | 91 | 8 | 8 |
| `level_extras` | 56 | 11 | 8 |
| `off_level_lists` | 33 | 0 | 0 |
| `dungeon_state` | 20 | 2 | 2 |
| `core_script` | 13 | 7 | 6 |
| all 13 | | 480 | 235 |

So 235 functions can become methods of a group struct today without
touching messages or the RNG; the rest wait for C.1.

### Verified

On the last commit of phase B: `just verify` on macOS, on Linux arm64
(`just linux verify`) and on native x86-64 Linux (`just linux-remote
verify`), each with exit status 0; `just port-coverage` unchanged at 4,825
of 5,392. On macOS it was also run after each batch (the five type moves,
the crate, groups 1 to 3, groups 4 to 7).

## Where phase C starts

Measured again on 2026-12-24, on release 0.3.0, after the move to NetHack
5.0.1 added about 180 commits (NH-171; same method and rust-analyzer
version; scripts and results in `tmp/dependency-graph-phase-c-start/`, not
in version control). The scripts reproduce the phase B numbers exactly on
the phase B tree, so the differences below are the code's.

| | After phases A and B | Now |
| --- | ---: | ---: |
| `impl Game` functions | 4,602 | 4,639 |
| reaching one or two groups, with callees | 23.5% | 23.6% |
| reaching four groups or more, with callees | 70% | 70% |
| functions in the call-graph cycle | 2,108 | 2,125 |
| of those, calling `print_message()` | 657 | 658 |
| functions that draw from the RNG | 1,060 | 1,064 |
| largest module cycle, all edges | 190 of 199 | 190 of 199 |
| largest module cycle, edges of three symbols or more | 152 | 153 |
| references from `nethack-data` to the game | 0 | 0 |
| functions that reach one group struct only | 235 | 242 |

The 5.0.1 work changed nothing about the shape: the cycle grew by the
functions 5.0.1 added, and `combat/hero_throwing` joined the module cycle
through `#wizthrowranges`. `Game` has 21 fields (`oracle_offsets` and
`strong_seed` went into their groups after the phase B table was made).

The 242 functions that can become methods of a group struct without
touching messages or the RNG, listed in `one-group-functions.tsv` there:
`Options` 46, `Catalog` 42, `HeroExtras` 39, `Context` 34, `Interface` 27,
`Display` 18, `Program` 10, `LevelGeneration` 8, `LevelExtras` 7,
`CoreScript` 5, `DungeonState` 3, `Clock` 3. None of them reaches
`print_message()`: it names `Game::window`, so a function that reports
anything already reaches a second group. Calls through `dyn WindowPort`,
function pointers and Lua are not followed, so each candidate is to be
read before it moves.

## Carried over from stage 1

Small items stage 1 left, each with its reason in the stage 1 plan:

- function pairs that are probably the same but not provably so
  (`visible_control`/`visible_char`, the alignment and stoning pairs,
  `report_monster`/`report_form`, `use_up_food`/`use_up_offering`);
- constant prefixes not expanded (`TT_*`, `ACH_*`, `LR_*`), `PLNMSG_*`
  defined in 11 files, private copies of `G_GONE`;
- twin fields, an id beside an `Option` of the same thing (`tin` and
  `tin_id`, `book`, `piece`, the polearm's target);
- 413 `x, y` parameter pairs and the species and id fields that stayed
  integers: both get easier once callers hold values, after phase C;
- `dungeon::level::ObjectKind`, a one-variant enum that `ObjectTypeId` can
  replace;
- the generated tables' role, race and artifact rows still use `NON_PM`.

## Risks

- **Order of effects.** Borrowing parts of the game invites reordering
  ("compute, then report"). Every such reordering changes message order,
  RNG order or both. The comparisons catch it, but only for paths a sweep
  plays: phase C needs the nightly soak and the fuzzers watched, not only
  `just verify`.
- **Size.** Phase C touches most of 4,602 functions. It is weeks of agent
  work, serial where modules share callees, and it should be allowed to
  stop early with a stated result.
- **Tools.** The IDE's refactorings would help most here (change
  signature, move), and are not available to agents in workspaces
  (`docs/jetbrains-mcp-reports/`). Expect scripts, each checked by a
  second reading, as in stage 1's type changes.

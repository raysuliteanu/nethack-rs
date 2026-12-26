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

Done on 2026-12-24 for the tty port only, by
[ADR 0022](adr/0022-tty-port-crate.md): see "Phase D as done".

### E. Function shape

In the modules that phase C has reached, and not before (reshaping a
function that is about to change receiver is work done twice):

- the `ECMD_*` and `ATTACK_*` codes become types (two flag sets, by the
  stage 1 rules: neither is saved; both are bit flags, so neither is an
  enum, as this plan first said of the attack codes);
- out-parameters become return values, 59 functions;
- the 17 functions over 300 lines are split along the phases their C
  comments already name, each split checked by the sweep nearest it;
- iterators over the id-linked lists, in C's order, replace hand-written
  walks.

Done on 2026-12-25: see [Phase E as done](#phase-e-as-done).

Exit criteria, agreed on 2026-12-25. Phase E is done when every row is
met, `just verify` passes on all three lanes, and the `linux` workflow
passes on the pushed commits:

| Item | At the start | Done when |
|---|---|---|
| Command result codes (`ECMD_*`) are a flag-set type | 4 constants, 853 uses in 60 files, all `i32` | no `i32` carries a command result |
| Attack result codes (`ATTACK_*`) are a flag-set type | 5 constants, `i32` | no `i32` carries an attack result |
| Out-parameters are return values | 59 functions | none, or each one left is listed with its reason |
| Functions over 300 lines are split | 20 (17 when the plan was written) | none, or each one left is listed with its reason |
| Iterators replace hand-written walks of the id-linked lists | counted as the phase's first step | none, or each one left is listed with its reason |
| NH-189 (free functions) and NH-183 (duplicate predicates) | open | closed |

What is left is listed, with reasons, in a "Phase E as done" section: a
function stays as it is where reshaping it would change the order of RNG
draws, messages or display flushes. The 123 functions over 150 lines are
not in the phase beyond the 17. The rules of the earlier phases hold: one
kind of change in a commit, no expected output changes, and
`just port-coverage` stays at 4,881 of 5,453.

### F. Errors

Sort the 796 panicking sites into three kinds: cannot happen (stays, with
its reason), a damaged file (becomes an error from the save codec, which
is where NH-116 belongs), and C's own `panic()` and `impossible()` (stay,
they are behaviour). `Result` with `thiserror` types where C returns a
status that callers test.

Exit criteria, agreed on 2026-12-25. Measured on the last commit of
phase E, non-test code in `src/` outside `tables/` has 810 panicking
sites: 647 `.expect()`, 70 `panic!`, 14 `unreachable!`, 78 asserts and
the one `game_panic()` (the plan's 796 left the asserts out; they panic
as well, so they are in. The criteria as agreed said 968: that count
took the test modules under `cfg(all(test, ...))` for game code). Phase F is done when every row is met, `just verify` passes on all
three lanes, and the `linux` workflow passes on the pushed commits:

| Item | At the start | Done when |
|---|---|---|
| Every panicking site is sorted into one of the three kinds | 810 sites, unsorted | each site's kind can be read from the code (below), and `just check` rejects a site that shows none |
| Cannot happen | not marked | the site gives its reason: an `expect("...")`, `unreachable!("...")` or assert message that says why, not what |
| C's own `panic()` and `impossible()` | written as plain `panic!` among the rest | each goes through one named function, with the C function's `C:` marker, so that they can be listed |
| A damaged save or bones file | reaches game code and panics there (NH-116, NH-142, NH-191 were three) | no such site is left; see the rule below |
| Functions returning a status that callers test | 7 functions, 12 call sites (after phase E) | each returns a `Result` with a `thiserror` type if its status means failure, or is listed with the reason it is a code and not an error |
| NH-142 (the "glorkum" object name) | open | closed |

The rule for a damaged file, by what C does with the same bytes:

- C calls `impossible()` and goes on: the port reports the impossibility
  and goes on as C does. This is behaviour; it is compared, not fixed.
- C calls `panic()`: the port does too, through the named function.
- C's behaviour is undefined (an index out of bounds, an overflow, a
  dangling id): the save codec refuses the file with a `SaveError`, or,
  where the value only goes wrong in combination with game state, the
  code that uses it is made unable to panic, as NH-191 was. Each of
  these is a `fix(save):` commit with a test that fails before it,
  because a player with a bad file sees the difference. They are not
  entries of `docs/upstream-bugs.md`.

What checks the damaged-file row, since the sweeps play no damaged files:
each fix has its test; the `save` and `bones` fuzz targets run for an
hour each on the phase's last commit, on one Linux lane, without a
finding; and the nightly fuzz job is clean on the pushed commits.

Outside the phase: the tty crate, the oracle, fuzzing and verification
crates (their panics end a tool, not a game); the Lua glue's panics that
are C's `nhl_error()` (behaviour, counted with C's own); performance of
the checks. The rules of the earlier phases hold: one kind of change in
a commit, no expected output changes, and `just port-coverage` stays at
4,881 of 5,453. A `refactor:` commit of this phase changes no behaviour;
only the `fix(save):` commits do, and only for files C cannot read
safely either.

Done on 2026-12-25: see [Phase F as done](#phase-f-as-done).

### G. Tests

Unit tests of the subsystems that phase C made borrowable. They are the
reason to do C at all, beyond readability: today a test of one rule needs
a whole game.

Done on 2026-12-25: see [Phase G as done](#phase-g-as-done).

Exit criteria, agreed on 2026-12-25. Measured on the last commit of
phase F: 1,321 functions (25,184 lines) with a `C:` marker take no whole
`Game`; `src/` has 191 unit tests; `combat` and `timer` have none. The
phase has two groups, run as one goal with at most five agents at a
time. It is done when every row is met and `just verify` passes on all
three lanes: macOS, Linux arm64 (`just linux verify`) and native x86-64
Linux (`just linux-remote verify`). The push comes after, so the `linux`
workflow is not part of the goal.

Group 1, tests:

| Item | At the start | Done when |
|---|---|---|
| Every subsystem has unit tests of its rules that need no `Game` | `combat` and `timer` have none; 191 tests in all | each of `action`, `combat`, `command`, `display`, `dungeon`, `hero`, `interface`, `level_generation`, `lua`, `monster`, `object`, `persistence`, `shop` and `timer` has tests of such rules, or is listed with the reason it has no rule worth one |
| What a test expects comes from C | not required | each new test names the C function it checks, and its expected values are C's: read from the pinned source or taken from an oracle run, never copied from what the port returns |
| A test builds only what it needs | most tests build a `Game` | a new test builds a whole `Game` only where the rule needs one, and says why |
| Rules first | not chosen | the rules with many branches and no RNG draw come first: to-hit and damage arithmetic, weights and prices, resistances and monster flags, timers |

The count is a guide, not a gate: about 300 to 400 new tests. One-line
predicates and code the sweeps already compare end to end are left
alone. A test that fails because the port differs from C is not made
to pass by changing its expectation: the difference is a bug of the
port (a task of its own, with a `fix:` commit if a player can see it)
or of C (`docs/upstream-bugs.md`).

Group 2, carried over from stage 1 (decided on 2026-12-25):

| Item | At the start | Done when |
|---|---|---|
| Constant prefixes `TT_*`, `ACH_*`, `LR_*` | 7, 15 and 8 constants | each prefix is spelt out, with its `C:` line |
| `PLNMSG_*` | 13 constants across 10 files | defined in one place |
| `G_GONE` | 3 definitions | one |
| `dungeon::level::ObjectKind` | an enum of one variant | gone; `ObjectTypeId` in its place |
| Role, race and artifact rows of the generated tables | use `NON_PM` | use what the other rows use |
| Twin fields: an id beside an `Option` of the same thing (`tin` and `tin_id`, `book`, `piece`, the polearm's target) | both kept | kept as two fields, with the reason on each (changed on 2026-12-25 from "one field each": the id is not a copy, see [Phase G as done](#phase-g-as-done)) |

Outside the phase: the 413 `x, y` parameter pairs and the species and id
fields that stayed integers (later); the function pairs that are
probably the same (they stay); tests of the tty, oracle, fuzzing and
verification crates. The rules of the earlier phases hold. Group 1
changes nothing outside test modules, except a visibility that a test
needs, and its commits are `test:`; group 2's are `refactor:`, renamed
with the IDE, one kind of change each. `just port-coverage` stays at
4,881 of 5,453 and `just panic-check` stays clean.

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

## Phase C as done

Phase C ran on 2026-12-24, after release 0.3.0, in about 80 commits (NH-171 to
NH-179, NH-184, NH-185, NH-188). ADR 0021 decided its first step: message
output keeps taking the game. A spike showed why (NH-174):
`print_message()` recalculates vision and flushes the screen before each
message, so it reads every part of the game, and queueing messages to
print later moved a status update ahead of its message. Steps 2 and 3 went
ahead for the functions that print nothing.

### What moved

| Step | Task | Functions |
| --- | --- | ---: |
| `oracle_offsets` gets its own type, `OracleOffsets` | NH-177 | |
| reach one group struct: methods of it | NH-176 | 233 |
| reach one loose field: methods of its type | NH-184 | 296 |
| reach only the RNG: take `rng: &mut GameRng` | NH-173 | 86 |
| reach two parts: methods of one, taking the other | NH-185 | 414 |
| names that repeated the type (`hero.hero_at()`) | NH-188 | 46 renamed |

A function that reaches two parts is a method of the part it writes;
where it writes neither or both, of the first of objects, monsters, level,
hero, hero extras; and where that reads badly, of the part the function is
about (`hero_extras.carrying(&objects, …)`). The commit bodies say which
rule chose.

### Measured

Same method as before, on the last commit (scripts and results in
`tmp/dependency-graph-phase-c-end/`, not in version control).

| | Start of C | End of C |
| --- | ---: | ---: |
| functions that take the whole game | 4,726 | 3,687 |
| of those, reaching neither `print_message()` nor the RNG | 1,570 | 657 |
| `impl Game` functions | 4,639 | 3,623 |
| functions reaching `print_message()`, with callees | 2,858 | 2,858 |
| functions in the call-graph cycle | 2,125 | 2,125 |
| largest module cycle, all edges | 190 of 199 | 190 of 199 |
| largest module cycle, edges of three symbols or more | 153 | 153 |
| references from `nethack-data` to the game | 0 | 0 |

A fifth of the functions no longer take the game: 1,039 of 4,726. The
cycles did not move, as ADR 0021 expected: the functions in the cycle are
the ones that print, and they still take the game.

### What still takes the game, and why

The 3,687, by the number of parts each reaches with its callees:

| Parts | Functions | Why they stay |
| ---: | ---: | --- |
| 4 or more | 3,375 | The game's orchestration. 2,822 of the 3,687 reach `print_message()` with their callees, and ADR 0021 leaves them; most of the others create, destroy or name objects and monsters. |
| 3 | 190 | Phase C stopped at two parts: a method of one part with two more as parameters was judged to read no better than `&mut Game`. |
| 2 | 50 | 19 use the window port (below). The others are filters handed to `get_object()`, functions that take or pass a function taking the game, Lua glue, callers of a function that stays (`underwater()`, `end_program()`, `fail_early()`), and the ten corridor-digging functions (level and RNG) that go through `CorridorHooks`. |
| 1 | 40 | 12 use only the window port. The others are `get_object()` filters, accessors that return the field of the same name (`object()`, `monster()`), hooks called through function pointers, and Lua glue. |
| 0 | 32 | Functions in `impl Game` that use no state, thin wrappers whose callee the measurement does not follow, and hooks with a fixed signature. The stateless ones can become free functions (NH-189). |

- **The window port.** `Game::window` is a `Box<dyn WindowPort>`, and
  calls through it are not followed by the measurement. A function that
  only draws could take the port alone, but the port's methods call back
  into the game in the tty implementation; phase D, which moves the tty
  port into its own crate, is the place to settle that.
- **Filters and hooks.** `get_object()` takes `fn(&Game, …)`; so do the
  occupation, timer and corridor hooks (`CorridorHooks`). Their signature
  is one decision for all of them, not a move.
- **Lua glue.** The functions that Lua calls get the game from a raw
  pointer. They stay as they are until the scripting boundary is looked at
  as a whole.
- **Display state.** Making `print_message()` independent of the game
  means the display reading a model that the game updates, which cannot
  be proven equal to C by today's comparisons. That is NH-181, after
  stage 2.

Found on the way and left for their own tasks: predicates that exist
twice under two names (NH-183), and a save-sweep comparison that misses
an address followed by a name in the wizard-mode timer list (in
`scripts/replay-sessions.py`).

### Verified

On the last code commit of phase C (the NH-188 renames): `just verify` on
macOS, on Linux arm64 (`just linux verify`) and on native x86-64 Linux
(`just linux-remote verify`), each with exit status 0; `just
port-coverage` unchanged at 4,881 of 5,453. On macOS it was also run on
the last commit of each task (NH-176, NH-184 twice, NH-173, NH-185 twice),
in a copy of the workspace, and `just check` on every commit. The nightly
soak and the fuzzers named under "Risks" have not run on these commits
yet: they run from `main` once it is pushed.

## Phase D as done

Phase D ran on 2026-12-24, in three commits (NH-190), and moved less than
the plan said. Measured after phase C, the tty port was as separable as
expected: `interface/terminal` was named only from `program/`, and used
only the window port's trait and plain types of the engine, never `Game`.
`program/` was not: the engine uses its playground files, configuration,
system options, version, data library and mail, and the one module nothing
else uses, `command_line.rs`, reaches about 150 internals of the game.
[ADR 0022](adr/0022-tty-port-crate.md) therefore narrowed the third crate
of ADR 0019 to the tty port.

- `command_line::run()` is handed the function that makes its window port,
  and asks the port whether the terminal has colors (`has_colors()`, a new
  method of `WindowPort`), so `program/` names no port.
- What the tty port uses of the engine became `pub`: 155 items in 15 files
  (the window port's types, the status fields, the menu keys, the glyph
  and color types, four helper functions), and nothing of `Game`.
- The tty port (5,000 lines in 6 files) and `main()` moved to
  `crates/nethack-tty`, which links ncurses. The engine no longer does:
  its own program, `data_archive`, links none. The engine and the tty
  crate are the workspace's default members, so a plain `cargo build`
  still builds `target/*/nethack`.

### Verified

On the commit of the move: `just verify` on macOS, on Linux arm64 (`just
linux verify`) and on native x86-64 Linux (`just linux-remote verify`),
each with exit status 0; `just port-coverage` unchanged at 4,881 of 5,453,
with the tty crate's sources counted. On x86-64 Linux also the tty byte
comparison (`compare-tty --bytes 1 2 3 4`) and the command-line comparison
(`compare-arguments`), which are the two that run the moved code in the
real program, each with exit status 0. `just check` on every commit.

## Phase E as done

Phase E ran on 2026-12-25, in 39 commits (NH-192 to NH-196, NH-189,
NH-183), by seven agents in workspaces of their own. Against its exit
criteria:

| Item | At the start | At the end |
|---|---|---|
| Command result codes | 4 `i32` constants | `CommandResult`, a flag set over `i32`; 229 signatures in 62 files |
| Attack result codes | 5 `i32` constants | `AttackOutcome`, a flag set over `i32`; 26 functions in 13 files |
| Functions with integer or boolean `&mut` parameters | 57 | 12 return the value; 45 stay, and the splits added 3 |
| Functions over 300 lines | 20 | none (121 are over 150; 133 before) |
| Hand-written walks of the id-linked lists | 75 | 28 use the list helpers; 47 stay |
| NH-189, NH-183 | open | closed |

- **The two types.** Both hold every `i32`, as the stage 1 rules ask.
  `AttackOutcome` is so named because `AttackResult` was taken (C's
  `struct mhitm_data`), and is ordered, so that C's `> M_ATTK_MISS` tests
  stay as C writes them. Four places keep the number where C mixes a
  command result with another `int`: `do_task()` (C's `ggetobj` adds a
  drop's result to a count), `multi_drop_command()` (C returns that count,
  which can be -1, as the command's flags: UB-097), `loot()` (C stores
  `menu_loot() > 0`) and `run_occupation()` (the search and wait commands
  also run as occupations).
- **The splits.** The 20 functions became 108 parts, each with the `C:`
  marker of the function it came from, along the phases their comments
  named. Seven small private types carry what the parts share
  (`SymbolLookup`, `SymbolMatches`, `ObjectNaming`, `LevelFlip`,
  `ObjectChoices`, `MonsterLoot`, and the alias `AddItemAction`).
- **NH-189.** 16 functions of `impl Game` that used no game state are
  free functions. `free_dead_objects` stays: it is C's `dobjsfree()`,
  empty only because the port defers no deletions.
- **NH-183.** Six pairs joined (`night`, `role_is`, `invisible`,
  `wields_artifact`, `knows_martial_arts` in `skill_name`, and
  `current_room` read directly). `script_current_room` and
  `selection_current_room` stay two: C's differ in the same way (selvar.c
  checks that the coder exists, sp_lev.c assumes it). `Options::special_key`
  stays: inlining it made 19 call sites longer.

### The `&mut` parameters that stay

The plan counted these as out-parameters. Read one by one, 45 of the 57
are in-out: the function reads the caller's value before it writes it, so
there is nothing to return in its place.

- Read, then changed: `broken_wand_digs` (`filled`), `water_gushes_to`
  (`pools`), `command_safety_prevention` (`found_count`), the six artifact
  hit functions and `monster_eats_monster_brain` (`damage`, multiplied
  and added to), `hero_lands_blow` (`hit`), `one_attack_on_monster`
  (`to_hit`, which early returns leave changed), `seducer_takes_rings`
  and `seducer_gives_rings` (`tried_gloves`), `add_map_symbol_description`
  (`hit_trap`), `count_one`, `hurtle_step` (`range`), `named_form`
  (`tries`), `turn_monster` (`faltered`), `search_for_items` (`approach`),
  `monster_opens_door` (`can_see_it`), `novel_title` (-1 is an input),
  `lift_object` (`count`), `read_room` (`count`), `pay_billed_items`
  (`paid`), `read_line` (`position`).
- Coordinates and cursors moved in place: `truncate_to_map`,
  `find_symbol_position`, `maze_move`, `check_room`, `get_location`, and
  the three range flips that the split of `flip_level` made of its
  closures.
- The save codec, which reads or writes by direction: `bool`, `pointer`,
  `pointer_value`, `bits`, `bit`, `small_bits`, `object_by_id`.
- The `noticed` flag of the seven trap functions (`holding_trap_opens`,
  `falling_trap_opens`, `holding_trap_closes`, `trap_springs` and the
  three `..._hero` ones): each leaves the flag alone on some paths and
  assigns it, possibly false, on others, and every caller tests the call
  inside a short-circuit `||`. A return value would need the conditions
  rewritten.

### The walks that stay

The helpers (`object_chain()`, `next_here_chain()`, `monster_chain()`)
collect a list's ids before the loop runs, which is the same as the
hand-written walk only if the body cannot change the list. So:

- 31 are not iterations: 19 loops take the head off the list on every
  pass, 10 look an object up again after the body removed the last one,
  and 2 are C's bypass idiom (`next_unbypassed_object`).
- 4 are the list operations themselves: `extract_from_chain`,
  `extract_next_here`, the sort in `reorder_inventory`,
  `free_dead_monsters`.
- 12 have a body that can change the list walked: `breathe_garlic`,
  `mind_blast`, `monster_distress` and `peacefuls_respond` (each can
  expel the hero from an engulfer onto a trap, which can make or kill
  monsters), `fight_any_monster` (attacks kill, polymorph and split
  puddings), `scroll_effect_remove_curse` (confused, it can make a cursed
  secondary weapon drop), `alter_price` (each step riles only the
  shopkeeper it finds), `monster_eats_objects`, `unearth_objects`,
  `beam_hit_pile`, `monster_beam` and `hero_burns_up` (they take objects
  off the list they walk).

The helpers allocate. Predicates that used to stop at the first match
(`does_block`, `carrying`, `money_count`, `object_kind_id_at`) now build
the list first. `just bench-compare` shows no cost of it: against C on
the same work, the port was 3.70 times faster at turns on 2026-12-23 and
3.75 times on this phase's last commit (on a machine that was busy both
times).

### Found on the way

NH-197: `make_monster` lacks two rules of C's `makemon()` (a demon prince
is not peaceful to a hero wielding Excalibur or Demonbane; a raven is
peaceful to one wielding a bec de corbin). Not a refactoring matter; not
fixed here.

### Verified

On the phase's last commit: `just verify` on macOS, on Linux arm64 (`just
linux verify`) and on native x86-64 Linux (`just linux-remote verify`),
each with exit status 0; `just port-coverage` unchanged at 4,881 of 5,453.
Each agent ran `just check` on every commit of its own, the sweeps
nearest its changes, and `just verify` on its last commit, in a copy of
its workspace; `just check` ran again on the joined line after each
agent's commits were added. On x86-64 Linux also the tty byte comparison
(`compare-tty --bytes 1 2 3 4`) and the command-line comparison
(`compare-arguments`), each with exit status 0. Not run: `just
check-miri`.

## Phase F as done

Done on 2026-12-25, in 85 commits by ten agents and the orchestrator: 20
`refactor:` commits that sort the sites, 60 `fix(save):` commits for
damaged files, and five others (below).

| Item | At the start | At the end |
|---|---|---|
| Every panicking site sorted | 810 sites, unsorted | 787 sites, each of a kind the code shows; `just panic-check`, part of `just check`, rejects `panic!`, `.unwrap()`, `todo!` and an assert or `unreachable!` without a message |
| Cannot happen | not marked | 712 sites (634 `.expect()`, 43 `unreachable!`, 35 asserts), each with a message that says why; about 670 messages were rewritten from what failed to why it cannot |
| C's own `panic()` and `impossible()` | plain `panic!` among the rest | 75 calls of `game_panic()` (`end_of_game.rs`, C: `end.c:panic()`) with C's text; `impossible()` was `Game::impossible()` already |
| A damaged save or bones file | reaches game code and panics | 148 suspected sites and values traced, 60 fixes, each with a test that damages a real saved game and fails without the fix |
| Functions returning a status | 7 functions, 12 call sites | all seven are codes, listed below; none became a `Result` |
| NH-142 | open | closed (`plqnwwsp`) |

AGENTS.md has the rule under "Panics".

### The damaged-file pass

The sorting agents listed every site that a file might reach and every
site where C calls `impossible()` and goes on. Four agents then traced
each value from the save codec to its users:

| Decision | Rows | What was done |
|---|---|---|
| refused | 63 | the save codec returns a `SaveError` where the value is restored |
| impossible as C | 22 | the port reports with C's text and goes on as C does |
| made safe | 11 | the code that uses the value can no longer panic, and computes what C's code does |
| as C | 12 | C's behaviour is defined and the port already had it, or now has it |
| not reachable | 31 | the codec refused it already, or no file sets the value |
| left | 9 | most were taken up by a later agent; the rest are NH-206 and NH-207 |

What the codec now refuses, by group: positions off the map (traps and
their launch places, stairways, shop damage, melting ice, the place
being dug, bubbles, a drawbridge's portcullis, a guard's corridor, worm
segments, room bounds); kinds and indices of no thing (trap kinds,
region callbacks, light ranges, altar alignments, spell ids and levels,
skills, the hero's alignment, level and lycanthropy); records that do
not fit together (a guard, priest, minion or shopkeeper without its
record, a worm without its tail, a swallowed hero without a monster, an
object on a list with another list's location, an object type without
its description, a named level the game looks up missing, a next id
already in use). A new check refuses nothing a real game holds as far as
the save sweep (390 games), the restore corpus (84) and a count of 1.27
million generated rooms can show; the agents' reports name the checks
they could not prove beyond that.

### The seven functions that return a code

None of the seven returns a failure, so none became a `Result`:

- `pet_food_quality()` (C `dogfood()`): a rank of food, compared with
  `<` by its callers.
- `resisted_class()`: the object class C's `resist()` takes; 0 is magic,
  not "none".
- `list_coordinates()`: one of the `GPCOORDS_` display modes.
- `tin_variety()`: an index into the tin preparations, C's codes for
  spinach, rotten and homemade tins among them.
- `worn_blocks()`: a property number, 0 when the slot blocks nothing.
- `role_from_name()`: a role index, or C's `ROLE_NONE` and
  `ROLE_RANDOM`, both of which callers store.
- `check_map_char()`: a terrain, or C's `INVALID_TYPE`, which the same
  module also uses as a default and stores beside `MAX_TYPE` and
  `MATCH_WALL`; three of its four callers raise a Lua error on it.

### Found on the way

- UB-117: a wizard's wish for a wall in the bottom row or last column
  ends the game in C. `Level::fix_wall_spines()` lacked C's check, so
  the port stopped with its own message; it now uses C's (`ousvkqnn`).
  Run against C and reported upstream.
- Two agents fixed the same site (a disintegration ray on a monster
  whose worn mask names armor it lacks); one commit was dropped.
- Filed, not fixed: a C `panic()` inside a level script's native
  function becomes a Lua error (NH-202); three `impossible()` reports
  missing from level scripts (NH-203); missing or damaged installed data
  files (NH-204); a level file that cannot be written (NH-205);
  arithmetic on huge file values in debug builds (NH-206); cave levels
  past 60 regions (NH-207); the sites where C says `impossible()` and
  the port stops, which no file reaches (NH-208).
- The hour of the save fuzzer found two things. A save that names no
  hero made the headless window port ask for a name for ever, as C's
  shim port does (`xnzwntlz`). And the sorting pass had reworded the
  panic of a headless session that runs out of keys, which the fuzz
  targets expect by its text; a test now ties the two (`otoqsqvr`).
- Filed, not fixed: the save fuzzer and its kept inputs get past the
  owner check only for the user that made the corpus (NH-209).

### Verified

On the phase's last code commit (`otoqsqvr`): `just check`; `just
verify` on macOS, on Linux arm64 (`just linux verify`) and on native
x86-64 Linux (`just linux-remote verify`), each with exit status 0;
`just port-coverage` unchanged at 4,881 of 5,453. On x86-64 Linux an
hour of the bones fuzzer (136,550 runs, on `uzyvxzlr`) and an hour of
the save fuzzer after its two fixes (365,949 runs), neither with a
finding. Each agent
ran `just check` on every commit of its own and the sweeps nearest its
changes; `just check` ran again on the joined line after each wave.
UB-117 was run against C. Not run: `just check-miri`, the tty byte
comparison and the command-line comparison.

## Phase G as done

Done on 2026-12-25, in 66 commits by five agents and the orchestrator: 53
`test:` commits, 6 `refactor:` commits for the carried-over items, 2 `fix:`
commits for differences from C that the tests found, and 5 `docs:` commits.

| Item | At the start | At the end |
|---|---|---|
| Unit tests in `src/` | 191; `combat` and `timer` had none | 485: 294 new, in all 14 subsystems (table below) |
| What a test expects comes from C | not required | each new test names the C function it checks in its doc comment; the values were worked out from the pinned source |
| A test builds only what it needs | most built a `Game` | 8 of the 294 build one (three bonus rules and `hitval` in `combat`, four timer rules), each saying why |
| `TT_*`, `ACH_*`, `LR_*` | 7, 15 and 8 constants | `HOLD_*`, `ACHIEVEMENT_*`, `LEVEL_REGION_*`, renamed with the IDE |
| `PLNMSG_*` | 13 constants across 10 files | all in `interface/message.rs` |
| `G_GONE` | 3 private copies | the one in the data crate |
| `dungeon::level::ObjectKind` | an enum of one variant | gone; `LevelObject::kind` is an `ObjectTypeId` |
| `NON_PM` in role, race and artifact rows | 7 fields | `Option<Species>`: the role's pet and two quest enemies, the race's mummy and zombie, the artifact's role and race |
| Twin fields | an id beside an `Option` | kept as two, with the reason on each (below) |

Tests by subsystem, before and after: `action` 2 and 24, `combat` 0 and 27,
`command` 2 and 13, `display` 5 and 30, `dungeon` 13 and 30, `hero` 5 and
31, `interface` 29 and 51, `level_generation` 4 and 20, `lua` 12 and 29,
`monster` 9 and 44, `object` 3 and 55, `persistence` 81 and 88, `shop` 1
and 11, `timer` 0 and 7.

### The twin fields stay two

The id beside the tin, the spellbook, the food and the polearm's target
is not a copy of the `Option` next to it. C clears the pointer when the
object's level or the game is saved and keeps the id; reading the level
back finds the object by that id (`save.c`, `restore.c`). For the
polearm's target C never clears the id, so a monster that stopped being
the target becomes it again when its level is read back. One `Option`
cannot hold "nothing here, but remember this id". Each field's doc
comment now says so (`slllolns`).

### What the tests found

A test whose value from C differed from the port's was left out and the
difference filed, as the criteria say.

- Fixed: a wish for a pureed tin lost its variety (NH-216, `munplxxn`);
  the play time had a comma before "and" (NH-221, `lszuzrto`).
- Filed, a player can reach them: the lava wall symbol becomes stone in
  `cmap_to_type()` (NH-218); `unicode_val()` reads 8 hex digits, C 7
  (NH-219); a niche beside a raised drawbridge (NH-220); a hex color with
  a sign (NH-222); the lookup of "moist towel" with a fruit so named
  (NH-223).
- Filed, not reachable in 5.0.1: 14 fallbacks for out-of-range input
  that the port lacks or words differently (NH-217); one more overflow
  on a value from a save, added to NH-206.
- UB-118: `nh.text()` loses the last word of text that does not end in a
  space or newline. The port does the same; reported upstream.

### Verified

On the phase's last code commit (`sxmpxvrv`): `just check`, and `just
verify` on macOS, on Linux arm64 (`just linux verify`) and on native
x86-64 Linux (`just linux-remote verify`), each with exit status 0;
`just port-coverage` unchanged at 4,881 of 5,453. Each agent ran `just
check` on its commits; it ran again on the joined line after each
agent's commits were added. The carried-over changes each had `just
check`, with the level sweep for `ObjectKind`, and the oracle tests and
the play sweep for the `Option` fields; the tin fix had the item sweep.
Not run: `just check-miri`, the fuzzers, the tty byte comparison and the
command-line comparison.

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

Decided on 2026-12-25: the constants, the twin fields, `ObjectKind` and
the `NON_PM` rows are planned with phase G, as a group of their own; the
`x, y` pairs and the integer species and id fields come later; the
function pairs stay as they are.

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

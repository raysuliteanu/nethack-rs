# Refactoring plan, stage 2

Status: approved on 2026-12-23. Nothing here is started.

[Stage 1](refactoring-plan.md) reorganised the code and kept every function
in line with the C function it ports
([summary](refactoring-stage-1-summary.md)). Stage 2 gives the game the
structure it should have in Rust. The rule that does not change: the game
matches C NetHack 5.0.0, draw for draw and byte for byte, and `just verify`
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

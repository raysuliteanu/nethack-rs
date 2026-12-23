# Refactoring stage 1: summary

Stage 1 of the [refactoring plan](refactoring-plan.md) ran on 2026-12-22
and 23. It changed how the code is organised and typed, and nothing about
what the game does: the port still matches C NetHack 5.0.0 in every
comparison `just verify` makes. The plan file has the full record of each
phase ("Phase N as done"); this is the short version.

## What changed

| | Before | After |
| --- | ---: | ---: |
| Source files in `src/` | 228 (195 flat modules at the top) | 265 in 16 directories, 12 at the top |
| Files over 3,000 lines (generated tables aside) | 9 | 2 (`options/table.rs`, one table; `object/inventory.rs`, which grew by moves) |
| `pub` functions outside the tables | 2,224 | 397 |
| Verification code in the game package | 5 programs, hooks and fields on `Game` | none; it is `crates/nethack-verification` |
| Integer constants outside the tables | 1,101 | 948 |
| Integer constants in the generated tables | 1,629 | 382 |
| `as` casts to an integer type | 4,335 | 3,512 |
| Lines in `src/` | 241,900 | 243,500, and 2,400 in the new crate |
| `just port-coverage` | 4,825 of 5,392 C functions | the same, in every commit |

The constant and cast counts are from the start of phase 5, where they
were first counted this way. About 250 commits, 215 of them `refactor`.

## Phase by phase

- **0, baseline and analysis.** `just verify` and the benchmarks recorded;
  a module dependency graph from rust-analyzer's index; an inventory of
  what in the game existed only to compare it with C.
- **1, verification out of the game** (ADR 0013). The five comparison
  programs, the RNG trace, the level and dungeon dumps and the oracle's
  start-up options moved to `crates/nethack-verification`. The game offers
  an RNG observer and a saved-file hook in their place, neither of which
  names the oracle.
- **2, the module tree.** 195 flat modules became 16 directories by
  subject (`action/`, `combat/`, `dungeon/`, `hero/`, `monster/`,
  `object/`, ...). One move-only commit per directory; nine files over
  3,000 lines split, each split checked line for line.
- **3, visibility.** 3,649 of 6,454 items narrowed to the least that
  compiles, from an analysis of every use in the workspace. A check of all
  48,500 uses found no call that now resolves to a different item.
- **4, names.** 16 duplicate functions merged, 54 moves of functions to
  the module of their subject (map queries out of the teleport module,
  hero properties out of vision), 14 module renames and splits, about 50
  item renames through the IDE.
- **5, types.** 13 flag sets, 9 newtypes and one enum replace C's constant
  families and indices (`WornSlots`, `MonsterFlags1`, `Species`,
  `ObjectTypeId`, `SkillKind`, ...). Ten stored positions are a `Coord`,
  and 102 functions take one. The table generator writes the typed
  constants.
- **6, the end.** The docs updated, the graph rebuilt, the
  [stage 2 plan](refactoring-plan-stage-2.md) written.

## Decisions made along the way

Each is recorded with its reason in the plan; these are the ones that
changed what was done.

- **A saved value is never an `enum`.** A damaged save, or a bug kept from
  C, can put any value in a field, so a family that reaches a save file is
  a newtype or a flag set that keeps every bit. Only the monster sounds,
  never saved, are an enum.
- **The save codec rejects nothing it accepted.** The design records
  proposed range checks where a newtype is read from a file. They would
  have been a change of behaviour, so they were left out; NH-116 tracks
  the panics they would have prevented, as a bug.
- **The field's width wins** where C's constants and the field that holds
  them disagree, so no comparison or overflow changes.
- **No accessors in phase 3.** The fields of `Hero`, `Monster`, `Object`
  and `Flags` stay `pub`: the oracle copies those structs field by field,
  and hiding them meant about 420 accessors.
- **Dead code was settled where it surfaced**, not in a phase of its own:
  `just check` denies warnings, so a commit that narrows an item must deal
  with what that exposes.

## Where it fell short of the plan

- **Coordinates**: 104 of 517 `x, y` parameter pairs became a `Coord`; the
  plan expected 200 to 250. A signature changed only where its callers
  already hold the point as one value. The functions called from loops
  over the map (`hero_at`, `terrain_at`, `is_pool`) keep `x, y`.
- **`Option` for "none"**: three conversions; the plan expected about
  forty. Most sentinels are compared by order, saved wider than their
  type, or compared with ids that may be 0.
- **A step back in the graph**: six of the new types are defined in game
  modules and used by the generated tables, so the tables are no longer a
  leaf of the dependency graph. Fixing it is the first phase of stage 2.
- **Left as integers**, each with a comment at its definition: door
  states, migration destinations, corpse status, highlight attributes,
  resistance masks, skill levels, glyphs, room numbers.
- The naming leftovers listed under "Carried over" in the stage 2 plan.

## What was verified, and where

- **Every commit**: formatting, clippy with warnings denied, the tests,
  the naming check, `just port-coverage`, and the comparison with C
  nearest the change, in the subagent's workspace.
- **Every batch**: `just verify` in the main checkout on macOS arm64
  (the oracle, levels, replays, games, saves, terminal exchange and
  endings), about 20 full runs. One failed once in one game of a save sweep, in
  the C reference's own run, and passed on three reruns and on the full
  sweep rerun.
- **Linux arm64**: `just verify` at the end of phases 2 and 3, part way
  through phase 5 (which covers phase 4), and at the end.
- **Linux x86-64**: CI only (the local x86-64 image does not build,
  NH-115). The `linux` workflow passed on the push that ended phase 4 and
  the first half of phase 5. The rest of phase 5 awaits the next push.
- **Benchmarks**: no slowdown; the port's lead over C is within noise of
  the baseline.
- **The riskiest commit**, the worn-slot flag set, was read hunk by hunk
  by a second reviewer: 415 hunks, no difference.

No expected output, baseline, oracle patch or seed was changed.

## Bugs found, not fixed

Filed in Tracker, since a refactoring commit does not fix them:

- NH-114: `Game::new()` defaults its data directory to a path in the
  build tree.
- NH-115: `just linux-x86` cannot build its image under emulation.
- NH-116: a damaged save can panic through values read unchecked and used
  as indices.
- NH-117: C wraps the room number at six bits; the port's is a full byte.

## How the work was done

An orchestrating session planned each phase, wrote a design record per
change, and ran the full verification. Implementation was done by
subagents, each in its own `jj` workspace, at most five at a time and
mostly one, since the changes cross the whole tree. RustRover's MCP server
did the item renames; the rest was scripts, each checked afterwards,
because the IDE cannot be pointed at a workspace
([reports for JetBrains](jetbrains-mcp-reports/README.md)).

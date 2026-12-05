# 0008. Lua states kept in the game reach it through a cell they own

- Status: proposed
- Date: 2026-12-04
- Deciders: project maintainer
- Supersedes: none

## Context

C keeps some Lua states alive across many uses: each dungeon's themed-room
state (`gl.luathemes[]`, from the first level that loads `themerms.lua`
until the hero leaves for good), and from Phase 5 the core state that runs
`nhcore.lua`. What happens while such a state lives is part of what must
match C. Loading `nhlib.lua` into a themed-room state shuffles a table, so it
draws from the RNG once per dungeon. And every later level of the dungeon,
special levels and mazes included, ends with the state's
`post_level_generate` hook and a full-map wallification.

The port's `LuaEngine<'g>` borrows the `Game` mutably for its whole life
([ADR 0004](0004-game-state-model.md)). Native callbacks reach the game
through a raw pointer kept as each closure's first upvalue. An engine
therefore cannot be stored inside the `Game` it borrows. The plan's risk
table reserved this ADR for the problem.

## Decision

Each Lua state owns a boxed `Cell<*mut Game>` (`GameCell` in `lua.rs`).
Native closures get a pointer to that cell as their upvalue, not a pointer
to the game, and callbacks read the game through it.

`LuaEngine<'g>` still borrows the game for the length of one use. When the
use ends, `LuaEngine::into_themes()` clears the cell and returns the state
as a `LuaThemes`, which holds no borrow and which `Game` stores
(`Game::luathemes`, one per dungeon). `LuaEngine::resume(state, &mut game)`
sets the cell to the game again and starts the next use.

The core state (`Game::luacore`, C `gl.luacore`, `lua/nhcore.rs`) uses the
same cell but is not taken out of the game for a call. `nh.variable()` and
`nh.callback()` reach the core state through the game from any state,
including from the core state's own functions (the tutorial's
`tutorial_enter()` registers callbacks). A call into the core therefore
sets its cell, then reaches the game only through that raw pointer until
the call returns, as `LuaEngine` does for the game it borrows.

## Considered options

### A — Reload the state for every use

Pros: no stored state; the engine stays a plain borrow.
Cons: it is not what C does. `nhlib.lua`'s shuffle draws again for every
level, and the end-of-level hook could not run on levels that made no
themed rooms. The full-dungeon sweep diverged on the second level.

### B — Keep the game pointer in the Lua registry

Pros: a single place to update; no cell per state.
Cons: every callback changes to look the pointer up in the registry, a
table access on each native call, where the cell needs one pointer
dereference.

### C — Keep the state outside `Game`, owned by the caller

Pros: no pointer indirection.
Cons: `makelevel()` uses the state deep inside `Game` methods, and C keeps
it per dungeon across levels and level changes. The state would have to be
threaded through every caller of level creation.

### D — A cell owned by each state (chosen)

Pros: callbacks change in one helper per module; a kept state is inert
(its cell is null) until resumed; the same mechanism serves `nhcore.lua`
in Phase 5.
Cons: one more pointer dereference per callback, and the cell must
outlive the state, which `LuaState` guarantees by owning it.

## Consequences

- No Rust reference into the game may be live across a call into Lua, as
  before. `resume` and `into_themes` take the engine by value, so this
  remains true.
- A `Game` must not move while an engine borrows it, as before. A kept
  state may outlive moves of the game, since it is resumed with the game's
  current address.
- `free_luathemes()` drops kept states as C frees them; dropping a
  `LuaThemes` closes its state.
- The core state's calls must not hold a Rust reference into the game,
  and the core state must not be dropped while one of its calls runs; C
  drops it only between calls (an `nhcore` global that is not a table,
  or the end of the game).
- Verified by `just level-sweep` (every level of a whole dungeon built in
  one game, 200 seeds, on macOS arm64 and Linux arm64), by the
  in-process level sweeps, and for the core state by the `nhcore` oracle
  test.

## Links

- [Porting plan, Phase 4.6](../porting-plan.md#phase-4-complete-level-generation)
- C: `mklev.c:makerooms()`, `mklev.c:themerooms_post_level_generate()`,
  `mklev.c:free_luathemes()`, `nhlua.c:l_nhcore_init()`,
  `nhlua.c:l_nhcore_call()`, `nhlua.c:nhl_variable()`,
  `nhlua.c:nhl_callback()`

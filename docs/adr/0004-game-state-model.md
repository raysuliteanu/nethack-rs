# 0004. One game context with ID-linked objects and monsters

- Status: accepted
- Date: 2026-11-29
- Deciders: project maintainer
- Supersedes: none
- Superseded in part by: [0016](0016-stage-2-frees-structure.md)

## Context

The C engine keeps its state in globals (`u`, `flags`, the `g*`/`sv*` groups,
the active `dlevel_t`), and most functions read and write several of them.
Objects and monsters sit on intrusive lists (`nobj`, `nexthere`, `cobj`,
`fmon`) whose order is observable. Pointers between them become stable
`o_id`/`m_id` values in saves
([upstream-architecture.md](../upstream-architecture.md) §4, §13).

The Rust code so far passes the pieces each function needs (`&mut Level`,
`&mut GameRng`). `GameState` in `level.rs` holds the topology, the active
level and the hero position, and the RNG lives in `LuaEngine`. That works
for level generation, but combat and monster AI touch the hero, monsters,
objects, terrain, timers, messages and the window port in one call. Lua
callbacks reach back into the same state mid-operation
([port review](../port-approach-review.md) §4.1–4.2).

## Decision

- A single `Game` value owns all engine state, grouped like the C globals:
  hero, flags, context, topology, active level, RNG, object and monster
  stores, timers, lights, messages, the window port
  (`Box<dyn WindowPort>`) and the persistent Lua state.
- Ported functions take `&mut Game`, and fields are public within the
  crate. A borrow of one field is never held across a call into another
  subsystem.
- Objects and monsters are identified by their C ids (`ObjectId`,
  `MonsterId`), and all references between them are ids. Each store is
  looked up by id and never iterated for game logic.
- List membership is kept with intrusive id links that mirror the C fields
  (`nobj`, `nexthere`, `cobj`, monster `nmon`). Lists are walked and changed
  in exactly C's order, including head insertion and deferred removal of
  dead monsters.
- Lua callbacks reach `Game` through a raw pointer, reborrowed inside each
  callback. No Rust borrow of `Game` may be live across a call into Lua,
  which `Game` methods that run Lua enforce by taking `&mut self` (the rule
  `LuaEngine` already follows for the RNG).

## Considered options

### A. One `Game` context with id-linked stores (proposed)

- Pros: function bodies line up with the C, which keeps differential testing
  and review direct; one owner makes the Lua reentrancy rule easy to state;
  ids match the save format ([0003](0003-compatibility-surfaces.md)).
- Cons: the borrow checker cannot split `&mut Game`, so helpers copy ids and
  values out instead of holding references; mistakes in id links show up at
  run time, not at compile time.

### B. Separate subsystem structs passed individually (current style)

- Pros: function signatures show exactly what each function touches;
  borrowing is checked per subsystem.
- Cons: combat and AI functions would take most subsystems as parameters,
  and Lua callbacks would need all of them, so signatures grow without
  bound and stop matching the C.

### C. Shared ownership (`Rc<RefCell<…>>`) object graph

- Pros: references look like C pointers.
- Cons: borrows become runtime panics deep inside reentrant code; list order
  and identity still need ids for saves; this is the hardest option to keep
  sound with Lua callbacks.

## Consequences

- `GameState` and `LuaEngine`'s RNG ownership move into `Game` before
  objects and monsters are ported.
- Save codecs walk the same id links that gameplay uses, so the list order
  written to files matches C.
- Helper functions that need two mutable pieces at once copy values out or
  take ids, instead of holding two borrows of `Game`.
- Leaf helpers that touch only a few subsystems, such as most level
  generation, may take those fields as separate `&mut` parameters, which
  Rust already allows for disjoint fields. Partial-borrow crates (`borrow`,
  `partial-borrow`) are not adopted; they only tidy these signatures and do
  not help the reentrant paths. Language-level view types or partial borrows
  are worth revisiting if they are accepted. Field projections, the separate
  project goal for projecting through pointer types such as `Pin`, do not
  address this.

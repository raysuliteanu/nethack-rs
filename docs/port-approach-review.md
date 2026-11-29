# Port approach review

Review date: 2026-11-29. Scope: `README.md`, `docs/upstream-architecture.md`,
`docs/compatibility-baseline.md`, and the Rust sources at `115c03f` plus the
uncommitted corridor work. Claims about upstream behavior were checked against
the pinned checkout in `target/reference/NetHack-5.0.0/`.

## Summary

The groundwork is strong. The baseline is pinned to exact commits, and the
upstream architecture document is accurate and points out the right hazards.
The C-oracle harness already exists, the RNG tests use vectors generated from
the C code, and each increment is compared against C at a subsystem boundary.
Most hobby ports skip that kind of rigor.

The main gaps are in strategy, not in the code:

1. The README states the wrong baseline and a compatibility promise it does
   not define.
2. The porting approach (a bottom-up, clean-room rewrite verified
   subsystem by subsystem) is not written down anywhere. It has never been
   weighed against the main alternative: an incremental FFI replacement of
   the C engine.
3. The oracle checks the *final state* at boundaries where the RNG has been
   *reset*. That localizes bugs poorly, and it will hide call-order drift
   once subsystems start feeding into each other.
4. Several representation choices that are cheap to fix now will be
   expensive later: the terrain discriminants, the subroom storage, the RNG
   integer types, and the state and borrowing model.

Recommendations are listed in priority order at the end.

## 1. README

### 1.1 The baseline is wrong (fix now)

The README says *"The port is based on the Nethack-5.0 branch."* Both
documents in `docs/` deliberately pin `NetHack-5.0.0_Release`
(`16ff591…`). `upstream-architecture.md` §14 explains that the `NetHack-5.0`
branch is **5.0.1 work in progress**, with different Lua (5.5.1), different
hints, and different save behavior, and says it "must not leak into the 5.0.0
baseline". The README is the first thing a contributor reads, and right now
it points them at the wrong tree. It should name the tag and commit and link
to `docs/compatibility-baseline.md`.

### 1.2 "Drop-in replacement … without *any* differences" is not testable

A promise with no defined scope can't be checked, and every difference
becomes a "bug" with equal priority. §13.12 of the architecture document
already calls for a compatibility matrix. That matrix doesn't exist yet.
"Drop-in" covers at least these surfaces, from cheapest to most expensive to
match:

| Surface | What "identical" means | Suggested initial stance |
| --- | --- | --- |
| Gameplay under a fixed seed and input | Same RNG stream, same state transitions | Required: this is the core oracle |
| Window-port call trace | Same `window_procs` calls with the same arguments | Required: already captured by `oracle-smoke` |
| tty byte output | Same escape sequences and cursor movement | Later; depends on terminfo |
| CLI flags, `.nethackrc`, `sysconf`, environment variables | Same parsing, defaults, and error text | Required for drop-in |
| Playground layout and data (`nhdat` DLB, `HACKDIR`) | Reads the installed 5.0.0 data in place | Required for drop-in |
| `record`, `xlogfile`, `livelog`, dumplog | Byte-compatible appends, shared with C binaries | Required: servers mix binaries |
| Bones | Bones files are exchanged with C binaries | Decide explicitly |
| Save files | Can continue a game saved by C (and the reverse) | Decide explicitly; this is the most expensive item |
| curses, X11, Qt ports | — | Out of scope; say so |

Save and bones compatibility drives the data model more than anything else.
§9.2 notes that historical saves are struct-layout dumps. If loading a save
written by the C binary is in scope, the Rust structs need explicit codecs
for `I32LP64` C layout, bitfields included, from the start. Decide this in an
ADR before objects and monsters are ported.

### 1.3 The README says nothing about the approach

The task asked for a review of "the planned approach described in the
README", but the README doesn't describe one. The plan exists only
implicitly, spread across `compatibility-baseline.md` (part pins, part how-to,
part progress log) and the commit history. It should be written up as an
ADR, with a short summary in the README:

- the strategy (see §2);
- the order of milestones and what counts as done for each;
- how parity is proven (see §3);
- what is out of scope (native Windows, the other window ports, the
  `outdated/` ports).

`compatibility-baseline.md` would read better split in two. One part would
hold the pins and the reproducible tasks. The other would be a status page
(or the commit log) for progress notes such as "themed rooms and vaults
remain next", which go stale quickly.

## 2. Strategy: clean-room rewrite versus incremental replacement

### 2.1 What the code shows

The current approach is a **bottom-up, idiomatic-Rust reimplementation**. It
ports one subsystem at a time (RNG → Lua loading → dungeon topology → stairs
→ rooms → corridors) and checks each against the C oracle in isolation. The
upstream engine is about 250k lines of C across 130 files, plus 131 Lua
scripts. Under this approach nothing is playable, and no end-to-end
differential test is possible, until startup, `u_init`, `mklev`, vision,
display, the command loop, and the tty port are all ported. That is
plausibly 30–50% of the engine.

### 2.2 The alternative that should at least be rejected on the record

An **incremental replacement over FFI** builds the C engine as a static
library (the `WANT_LIBNH=1` build already works). Rust owns `main` and the
window port. C functions are then replaced one at a time with
`#[unsafe(no_mangle)] extern "C"` Rust functions that operate on the C
globals through `bindgen` bindings. The fish shell's 4.0 port used this
approach to finish a similar compatibility-sensitive rewrite.

| | Clean-room (current) | Incremental FFI replacement |
| --- | --- | --- |
| Playable game | Only near the end | From day one |
| Differential testing | Per subsystem, with synthetic boundaries | Full game on every commit |
| How a divergence shows up | Late, when subsystems are composed | Immediately, at the function just replaced |
| Rust quality early on | Idiomatic from the start | C-shaped and `unsafe`-heavy; needs a second pass to make idiomatic |
| Save compatibility | Must be designed in | Free while C structs remain the state |
| Risk of never finishing | High: big-bang integration | Low: every step ships |
| Fun factor | Higher | Lower; lots of glue |

**Recommendation.** For a project whose stated goal is "no differences",
incremental replacement is the lower-risk path. Clean-room is a legitimate
choice for a hobby project, but it should be made on purpose and recorded in
an ADR. If you keep it, the mitigations in §3 are close to mandatory.

A hybrid is also worth considering: keep the clean-room Rust modules, but
link the C engine as a test-only oracle *library* instead of a separate
process. Tests can then call C `mklev()` and Rust `mklev()` from the same
starting state and compare the results in memory, without JSON dumps.

## 3. Verification strategy

### 3.1 What exists

- C-generated test vectors for ISAAC64 and `rn2`.
- `dungeon-compare`: full topology dumps from C and Rust, compared.
- `oracle-smoke`: deterministic window-port JSON traces from libnh,
  confirmed to repeat byte for byte.

### 3.2 Gaps

**Resetting the RNG at a boundary hides drift.** `dungeon-compare` resets both
RNG streams at the start of `init_dungeons`. That makes sense for a first
milestone. Eventually, though, the Rust side must reproduce every RNG call
made *before* `init_dungeons` (`role_init`, `u_init`, `init_objects`, and so
on), and nothing currently tracks that debt. Each reset boundary should be
listed in the ADR and removed as the subsystems before it are ported.

**Final-state comparison localizes poorly.** If a level dump differs, the
cause can be anywhere in thousands of RNG calls. An **RNG call trace** is the
cheapest and most powerful oracle for this kind of port. Patch the oracle
build so that C `rn2`, `rnd`, `rn1`, `d`, `rnl`, `rne`, and `rnz` log
`(function, bound, result, __func__ caller)`. Add matching optional tracing
in Rust, behind a `cfg` or a feature flag, with the C function name passed as
a `&'static str` or captured with `#[track_caller]` plus a name map. The
first differing line in the two traces then names the function that
diverged. The oracle patch mechanism in `oracle/patches/` already supports
this.

**There are no seed sweeps.** Seed 1 is a single path through the code. Many
NetHack bugs sit in branches taken 1% of the time. Once level generation is
complete, a `level-compare` over seeds 1..1000 is cheap and catches them. One
example: C `somexy()` in `src/mkroom.c` returns **FALSE** when the 100th try
succeeds, because the post-loop test is `try_cnt >= 100`. The Rust version in
`level.rs` returns `Some` in that case. A single seed is very unlikely to hit
this; a sweep will.

**Tests depend on artifacts outside the crate.** `cargo test` needs
`target/build/lua-5.4.8/liblua.a`, and some tests need the reference `dat/`
files. Everything lives under `target/`, so `cargo clean` deletes the
reference checkout and the Lua build. Move them to a gitignored
`reference/` or `.cache/` directory, or have `build.rs` compile the pinned
Lua sources with the `cc` crate. Either way, `cargo clean` should not destroy
the oracle.

**There is no Linux lane yet.** That is already acknowledged. Add it before
any binary-layout work (saves, bones) begins.

## 4. Architecture and data-model concerns

### 4.1 State ownership: decide before monsters and objects arrive

Right now each function takes the pieces it needs (`&mut Level`,
`&mut GameRng`). That works for level generation and will break down in
combat and AI, where one function touches the hero, monsters, objects,
terrain, timers, messages, and the window port. §13.3 of the architecture
document correctly advises against an early redesign into subsystems. The
code needs a concrete model that follows that advice:

- **A single `Game` context** (C `ga`…`gz`, `sv*`, `u`, `flags`, …) passed as
  `&mut Game` everywhere, mirroring the C globals one to one. Make its fields
  public within the crate, and don't hold borrows of its fields across calls
  into other subsystems. This is the Rust equivalent of the C globals and
  keeps function bodies close to the C.
- **Arenas plus stable IDs** for objects and monsters: `o_id`/`m_id` map to
  slots in a slot map or arena, so references are IDs and never `Rc<RefCell>`.
- **Preserve list order explicitly.** The C intrusive lists (`nobj`,
  `nexthere`, `fmon`, `cobj`) define iteration order, and iteration order is
  observable (§13.2). Either keep index-linked lists that mirror the C links,
  or keep ordered `Vec<Id>` collections with insertion at the same end that C
  uses. Do not use `HashMap` iteration order anywhere in game logic.
- **The window port** becomes a `Box<dyn WindowPort>` field on `Game`, or a
  generic parameter. It must be reachable from deep inside game logic,
  because `pline` is called from everywhere.

`GameState` now lives in `level.rs` with a separate `hero_position`. That is
a sign this decision hasn't been made yet. It deserves an ADR.

### 4.2 Lua reentrancy and FFI soundness

The hand-written Lua FFI is a reasonable choice. It gives exact control over
the 5.4.8 pin, which a vendored `mlua` doesn't guarantee. Three hazards need
explicit rules, because the full `nh`/`des` API will add hundreds of
callbacks:

- **`longjmp` across Rust frames.** `luaL_error` and `luaL_checkinteger`
  `longjmp` out of the callback. That is only sound if no Rust frame being
  skipped has live values with `Drop` (no `String`, `Vec`, `CString`, or
  guard values). Today's `rn2_callback` and `random_callback` satisfy this,
  but only by accident. The safe pattern is: do the Rust work in an inner
  function that returns `Result`, drop everything, and call `lua_error` last,
  from a frame that holds no destructible values. Enforce that pattern with
  one trampoline helper.
- **Aliasing through light userdata.** `register_nh` stores a
  `*mut GameRng` in each closure's upvalue. When the engine has `Game` and
  calls into Lua while holding `&mut` to any part of it, and a callback then
  dereferences that pointer, the result is undefined behavior. Once Lua
  callbacks reach the game state (`des.room`, `nh.getmap`, turn callbacks),
  the rule must be: *no live `&mut Game` borrow across `lua_pcall`*. Pass a
  raw `*mut Game` in and reborrow it inside the callback.
- **Sandbox fidelity.** C `nhl_init` uses `luaL_requiref` with a selected
  set of libraries, a custom allocator with memory limits, and an
  instruction-count hook. The Rust side calls `luaL_openlibs`. Determinism
  currently relies on `nhlib.lua` loading first and overriding `math.random`
  with `nh.random`. Lua's own `math.random` uses xoshiro seeded from time and
  addresses, so any script that runs before that override, or in a state
  that doesn't load `nhlib`, is nondeterministic. Add a test that enforces
  this invariant, and port the C library selection as written.

`initialize_u` hardcodes `"Archeologist"`. That is fine as scaffolding, but
the value should come from the caller so the engine doesn't carry a test
fixture.

### 4.3 Terrain discriminants and predicates (fix now)

`Terrain` in `level.rs` has no explicit discriminants, and its variant order
doesn't match C `enum levl_typ_types`. For example, C has `SDOOR=14`,
`SCORR=15`, `DOOR=23`, `CORR=24`, `ROOM=25`, `STAIRS=26`, `ICE=33`. Upstream
logic depends on ordered comparisons: `IS_WALL(t)` is `t && t <= DBWALL`,
`IS_STWALL` is `t <= DBWALL`, and `ACCESSIBLE` is `t >= DOOR`. Bugs already
follow from this:

- `Terrain::is_wall` matches only `VerticalWall | HorizontalWall`. C
  `IS_WALL` also covers the four corners and every T-wall and `DBWALL`. The
  `somexy` subroom path in `level.rs` uses it. The bug is hidden only because
  subrooms are never populated yet.

Use `#[repr(u8)]` with the exact C values for every variant, even ones not
used yet. Port the `rm.h` predicates as written, using integer comparisons.
That also gives save codecs and oracle dumps a direct numeric mapping.

### 4.4 Subroom storage

`Room.subrooms: Vec<Room>` nests subrooms inside their parent. In C,
subrooms live in a separate flat array (`gs.subrooms`). Their room numbers
are offset past `MAXNROFROOMS` (`IS_SUBROOM_INDEX`, `SUBROOM_INDEX`), and the
parent holds pointers into that array. `roomno` values on map cells encode
which array an index refers to. Special levels and themed rooms both depend
on this. Changing to a flat `subrooms: Vec<Room>` on `Level`, with parent and
child indices, is cheap now and expensive after `sp_lev` is ported.

### 4.5 Integer semantics in RNG helpers

`GameRng::rn2(bound: u32)` differs from C `rn2(int x)`, which computes
`Rand() % (long) x`. Callers will port C expressions that are signed `int`
arithmetic, so every call site gets an `as u32` cast. For a negative value,
`as u32` produces 2³² − n, whereas C sign-extends to 64 bits. Better options:

- match the C signature (`i32`) and convert inside with `x as i64 as u64`,
  so that call sites transliterate without casts; and
- make the precondition failure policy explicit. A released C build divides
  by zero on `rn2(0)`; Rust panics. Panicking is the right choice, but write
  it down.

The same applies to coordinates. C uses `coordxy`, and the Rust code mixes
`i16`, `usize`, and `as` casts. Pick one type alias per C typedef and keep
it.

### 4.6 Fixed capacities are behavior

C limits like `MAXNROFROOMS` (40), `MAX_SUBROOMS`, and the level-flag arrays
make generation stop or fall back when they're reached. `roomgen.rs` keeps
`MAX_ROOMS`, which is good. Make that a project rule: every C capacity is
ported as a named constant with its C name in a comment, even when a `Vec`
could grow past it.

### 4.7 Traceability

`AGENTS.md` asks for C names in comments when Rust names differ. Function-level
traceability matters more than type names. A `// C: mkroom.c:somexy()`
marker, or a doc-comment convention, on every ported function enables three
things:

- grepping from a diverging RNG-trace line straight to the Rust code;
- a progress measure: ported C functions divided by total C functions, from
  `ctags` on the reference compared with `rg` on the markers;
- reviews against the C side by side.

The module layout (`roomgen.rs`, `corridor.rs`) groups code by concept,
while the C code is grouped by file. Either is fine if the markers exist.

## 5. Things that are right and worth keeping

- Pinning the source, the Lua version, and the build hints, and refusing to
  run against a dirty or unexpected checkout.
- Using C-generated test vectors instead of values computed by hand.
- Adding window-port callbacks incrementally rather than mirroring all of
  `window_procs` at once.
- Keeping oracle patches out of the pristine checkout.
- `just check` gating fmt, clippy `-D warnings`, tests, and shellcheck.
- The architecture document's §13 list. It is the right set of risks.
  Several of the findings above are cases where the code has not yet
  followed its own guidance (§13.2 ordering, §13.3 state, §13.10 terrain).

## 6. Prioritized recommendations

| # | Action | Cost | Why now |
| --- | --- | --- | --- |
| 1 | Fix the README baseline (5.0.0 tag, not the 5.0 branch) and link to the docs | Minutes | It is actively misleading |
| 2 | Give `Terrain` exact C discriminants, port the `rm.h` predicates, fix `is_wall` and the `somexy` 100th-try return | Small | Latent parity bugs; the fix gets more expensive with every module that matches on `Terrain` |
| 3 | ADR: strategy (clean-room or incremental FFI), with the reasons | Small | Everything else depends on it |
| 4 | ADR: compatibility matrix, especially whether save and bones compatibility with C is in scope | Small | It decides the data model for objects and monsters |
| 5 | RNG call-trace oracle in C (patch) and Rust (feature flag) | Medium | Best tool for localizing divergences; needed before monsters arrive |
| 6 | ADR: `Game` context, ID arenas, list-order rules, no `&mut` borrows across Lua calls | Small to write | Must exist before objects and monsters |
| 7 | Flatten subroom storage | Small | Before `sp_lev` and themed rooms |
| 8 | Lua callback trampoline that keeps `longjmp` away from destructible values; port the C sandbox library selection | Medium | Before the `des.*` API grows |
| 9 | Move the reference and Lua build out of `target/`; make `cargo build` work after `just reference` without relying on relative paths | Small | Robustness |
| 10 | Seed-sweep `level-compare`; Linux lane | Medium | Once `mklev` is complete |
| 11 | Function-level `// C:` markers and a coverage script | Ongoing | Progress tracking and review |

## 7. Status

Updated 2026-11-29, after the follow-up work.

| # | Recommendation | Status |
| --- | --- | --- |
| 1 | README baseline | Done: names the 5.0.0 tag and links the ADRs |
| 2 | Terrain values, `rm.h` predicates, `is_wall`, `somexy` | Done, with regression tests. The same pass also fixed `is_obstructed` (secret doors and corridors treated as passable) and `somexyspace` (100 instead of 101 attempts, giving up early) |
| 3 | Strategy ADR | Done: [ADR 0001](adr/0001-porting-strategy.md), clean-room plus an in-process C oracle; the in-process harness itself is not built yet |
| 4 | Compatibility-matrix ADR | Done: [ADR 0003](adr/0003-compatibility-surfaces.md), superseding 0002. Saves and bones are exchangeable both ways; the 5.0.0 format and header are recorded in [compatibility-baseline.md](compatibility-baseline.md#save-and-bones-files) |
| 5 | RNG call-trace oracle | Done: oracle patch 0002, `GameRng` tracing, `scripts/compare-rng-trace.py` |
| 6 | Game-state ADR | Done: [ADR 0004](adr/0004-game-state-model.md), accepted; the code moves to `Game` before objects and monsters are ported |
| 7 | Flatten subrooms | Done |
| 8 | Lua trampoline and sandbox | Done: `NHL_SB_SAFE` library set, longjmp-safe callbacks, C error text. Memory and instruction limits are not ported |
| 9 | Reference outside `target/` | Done: `reference/`, paths anchored at `CARGO_MANIFEST_DIR` |
| 10 | Seed sweep; Linux lane | Linux arm64 lane done (`just linux <recipe>`). The seed sweep covers dungeon topology (`just dungeon-sweep`); the level-generation sweep waits for `mklev()` |
| 11 | `// C:` markers and coverage | Done: `/// C: file.c:function()` markers and `just port-coverage` |

Not in the numbered list and still open: §4.5 (`rn2` taking C `int`, a
`coordxy` alias), and removing the `init_dungeons()` RNG reset boundary.

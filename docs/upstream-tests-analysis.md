# Upstream tests and whether to reuse them

Status: analysis only, not yet adopted into the
[porting plan](porting-plan.md) or [checklist](porting-checklist.md).
Written December 2026 against NetHack 5.0.0 (`16ff591`, see
[compatibility-baseline.md](compatibility-baseline.md)).

## What upstream has

There is no `make test`, and upstream CI (`azure-pipelines.yml`) only checks
that the code builds on each platform. Three things serve as tests (see also
[upstream-architecture.md §12](upstream-architecture.md)):

1. **`test/*.lua`**: nine scripts, about 2,200 lines, that check their own
   results and call `error()` on failure. They are run by hand: build without
   DLB, start in wizard mode, and load one with `#wizloadlua`
   (`test/README.md`). Nothing runs them automatically.

   | Script | What it checks |
   |---|---|
   | `test_des.lua` (620 lines) | `des.*` level-building commands: terrain, light, flags at given squares |
   | `test_sel.lua` (583 lines) | the `selection` API |
   | `test_obj.lua` | the `obj` API: create, place, containers, `totable()` |
   | `test_lev.lua` | that every special-level script loads |
   | `test_shk.lua` | shops in irregular rooms |
   | `test_src.lua` | individual C functions, such as `makeplural` |
   | `test_cnf.lua` | config-file parsing and its error messages |
   | `testmove.lua` | moving the hero, per `number_pad` and run mode |
   | `testwish.lua` | wish text to resulting object |

2. **`sanity_check()`**: an internal-state check that runs every turn when the
   `sanity_check` option or the fuzzer is on (`src/allmain.c:197`).

3. **`--debug:fuzzer`**: random keystrokes, with `impossible()` turned into a
   panic. It finds crashes, not wrong behaviour.

## Recommendation

Reuse them as an addition to differential testing against the C oracle, not a
replacement for it. The scripts assert only a few properties each, so the RNG
and level comparison remains the real check. They are still cheap and useful:

- **Little porting needed.** The scripts are Lua and the port runs the same
  Lua runtime. Once the `nh`, `des`, `obj` and `selection` APIs exist, they
  should mostly run unchanged; the main extra piece is a small Rust harness to
  run them outside wizard mode. They catch API mistakes the RNG trace misses:
  wrong return values, wrong errors, missing `totable()` fields.
- **Run each script against the C oracle as well as Rust.** This shows whether
  it passes upstream at all; that has not been checked yet. A script that
  fails in C goes in [upstream-bugs.md](upstream-bugs.md), and the Rust test
  expects the same failure.
- **Port `sanity_check()` faithfully** and enable it in every replay and soak
  run, so broken invariants surface close to where they happen.
- **Use the C fuzzer as the random bot** for the planned nightly soak,
  comparing traces from both engines.

Suggested placement, by the phase that ports each feature:

| Phase | Scripts / tool |
|---|---|
| 3 and 4 (Lua API, level generation) | `test_sel`, `test_des`, `test_obj`, `test_lev` |
| Shops | `test_shk` |
| Object naming | `test_src` |
| Options | `test_cnf` |
| Commands | `testmove`, `testwish` |
| Replay harness | `sanity_check()` |
| Nightly soak | `--debug:fuzzer` |

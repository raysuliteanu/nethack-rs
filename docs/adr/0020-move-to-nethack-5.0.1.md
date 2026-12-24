# 0020. The port moves to NetHack 5.0.1 outright

- Status: accepted
- Date: 2026-12-24
- Deciders: project maintainer
- Supersedes: none

## Context

The port matches NetHack 5.0.0, the version that
[0002](0002-compatibility-scope.md) pinned, and every comparison runs
against an oracle built from that source. Upstream released 5.0.1 on
2026-12-23. Between the two, 482 C functions differ (390 of them covered by
the port), three table values change, Lua goes from 5.4.8 to 5.5.1, and no
saved layout changes; 5.0.1 reads 5.0.0 saves. The measurements and the
order of the work are in [upstream-5.0.1-plan.md](../upstream-5.0.1-plan.md).

Release 0.2.0 is the last version that matches 5.0.0.

## Decision

1. The port moves to 5.0.1 outright. There is one pinned C source, one
   oracle and one baseline; the port does not keep a 5.0.0 mode.
2. The work happens on the bookmark `nethack-5.0.1`, pushed as it goes, and
   `main` moves to it in one step when `just verify` passes on every lane.
   Between moving the oracle and that point no comparison can pass, and
   `main` stays green. This is the one branch in a repository that
   otherwise pushes to `main`.
3. The port reads 5.0.0 save and bones files exactly where C 5.0.1 does,
   and writes 5.0.1 files only. A corpus of 5.0.0 playgrounds
   (`oracle/saves-5.0.0/`) checks it.
4. The port links Lua 5.5.1, as 5.0.1 does.
5. A C function that 5.0.1 adds and the port has no use for (another
   platform's port, configuration the port does not read) is a coverage
   exception with its reason, as for 5.0.0.

## Considered options

### Option A: move outright (chosen)

- For: one oracle to build and one behaviour to verify; the tree stays as
  simple as it is; a player who wants 5.0.0 has release 0.2.0.
- Against: nothing in the repository verifies 5.0.0 behaviour afterwards,
  short of checking out the 0.2.0 tag.

### Option B: support both versions

- For: either C game's players could switch without changing version.
- Against: two oracles on three lanes, every comparison twice, and a
  version switch through 390 functions, for a version upstream has
  replaced.

### Option C: stay on 5.0.0 until the refactoring is done

- For: phase C of stage 2 starts sooner.
- Against: phase C splits and joins functions, after which an upstream
  change can no longer be read beside one Rust function; the move would
  cost more every week it waits.

## Consequences

- Expected outputs, baselines and recorded traces change during this work,
  each by being produced again from the 5.0.1 oracle.
- `just port-coverage`'s total changes with the C source.
- Bug-compatible code for upstream bugs that 5.0.1 fixes goes away, and
  `upstream-bugs.md` records each as fixed.
- The next release, 0.3.0, has changes a player can notice.

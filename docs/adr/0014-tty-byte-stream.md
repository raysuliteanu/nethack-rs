# 0014. The tty byte stream is a required surface

- Status: accepted
- Date: 2026-12-18
- Deciders: project maintainer
- Supersedes: the "tty byte stream" row of [0005](0005-platform-lanes.md)

## Context

[0003](0003-compatibility-surfaces.md) and [0005](0005-platform-lanes.md)
list the tty byte stream (escape sequences, cursor movement) as a "Later"
surface: until it was required, two builds could show the same screens with
different bytes. Phase 11 made the port's tty window port show the same
screens as C's (`just compare-tty`), on the terminal library that C links
([0010](0010-terminal-library.md)). Phase 12, item 4 of the
[porting plan](../porting-plan.md) asks for the raw output to be compared
under a fixed terminal type.

`scripts/compare-tty.py --bytes` now compares every byte that the two
programs write to a pseudo-terminal with `TERM=xterm-256color`, after the
build date and commit are masked. The first runs found three differences,
each a place where the port did less than C: the one-time clear of the
status lines (`check_windowdata()`), a status redraw that C's `bot()` had
already done, and the cursor moving onto the hero before a prompt from inside
a menu. With those fixed, the bytes match in every session tried: random
keys, saves restored across the two programs, and a player's options file,
on macOS arm64 and Linux arm64.

## Decision

The tty byte stream is a required surface, for `TERM=xterm-256color`, on
every lane. The other rows of 0005 are unchanged. `just compare-tty --bytes`
checks it, and the nightly soak runs it on both Linux lanes.

Other terminal types are not compared: the bytes come from the terminfo
entry, through the same library calls as C's, so a second type would test
the terminal database rather than the port.

## Considered options

### A — Require the byte stream for one fixed terminal type (chosen)

- Pros: catches differences that the screens hide (redundant clears, cursor
  moves, attribute changes that end up looking the same), which matter to
  screen readers, recorders and slow links; already passes.
- Cons: the comparison depends on timing-free capture of all output, so it
  runs only where a pseudo-terminal and `pyte` are available, not in every
  CI job.

### B — Keep screens only ("Later")

- Pros: cheaper; screens are what a player sees.
- Cons: the port could drift into writing different bytes that still draw the
  same screen, which a drop-in replacement should not.

## Consequences

- A change to the tty window port must keep `just compare-tty --bytes`
  passing; a byte difference with the same screens is a bug.
- `scripts/compare-tty.py` reports the first differing byte with its
  context, and keeps both outputs.
- The Linux x86-64 lane checks it nightly, in the soak job, not on each push.

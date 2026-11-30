# 0003. Compatibility surfaces, with saves and bones exchangeable with C

- Status: superseded
- Date: 2026-11-29
- Deciders: project maintainer
- Supersedes: [0002](0002-compatibility-scope.md)
- Superseded by: [0005](0005-platform-lanes.md)

## Context

[0002](0002-compatibility-scope.md) decided that save and bones files are
exchangeable with C 5.0.0. It left the other compatibility surfaces as
unconfirmed defaults, and left open which save format and version checks
5.0.0 actually applies. Both are now settled. The C source shows that saves
and bones always use the historical struct-level binary format. Every file
carries a header of critical type sizes and `version_info`, which must match
the reading build exactly; see
[compatibility-baseline.md](../compatibility-baseline.md#save-and-bones-files).

## Decision

The port is compatible with the pinned C 5.0.0 tty build, per platform lane
(macOS arm64 and Linux arm64), on these surfaces:

| Surface | Stance |
|---------|--------|
| Gameplay under a fixed seed and input (state and RNG trace) | Required |
| Window-port call trace | Required |
| CLI flags, `.nethackrc`, `sysconf`, environment variables | Required |
| Playground layout and data (`nhdat`, `HACKDIR`) | Required |
| `record`, `xlogfile`, `livelog`, dumplog | Required, appendable alongside C binaries |
| Save and bones files | Required in both directions, in the historical format with the C header |
| tty byte stream (escape sequences, cursor movement) | Later |
| curses, X11, Qt and native Windows ports | Out of scope |

## Considered options

### A. Confirm the proposed table (chosen)

- Pros: covers what a player or server operator notices when swapping
  binaries; defers the tty byte stream, which needs a terminal-capture
  oracle and per-lane terminfo pinning.
- Cons: until the byte stream is required, two builds could show the same
  window-port calls but draw them differently.

### B. Require the tty byte stream now

- Pros: the strictest reading of "no differences".
- Cons: it needs a terminal-capture oracle before the tty port exists, and
  terminfo makes the output depend on the host.

### C. Also make the curses port required

- Pros: covers players who use curses.
- Cons: doubles the window-port work before a single port is complete.

## Consequences

- Saved state needs explicit codecs for the 5.0.0 historical layout of each
  saved structure, including bitfields and padding, per lane. The Rust writer
  emits the same critical sizes, `feature_set` and `entity_count` as the
  lane's tty build.
- In-memory values that reach saves keep their C encoding: enum values,
  stable `o_id`/`m_id`, and bitfield widths such as the 6-bit `roomno`.
- Fixtures come from `just reference-build` in each lane and are tested in
  both directions.
- Requiring the tty byte stream, or the curses port, later means superseding
  this ADR.

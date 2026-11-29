# 0002. Compatibility scope, with saves and bones exchangeable with C

- Status: superseded
- Date: 2026-11-29
- Deciders: project maintainer
- Supersedes: none
- Superseded by: [0003](0003-compatibility-surfaces.md)

## Context

The README promises a drop-in replacement for NetHack 5.0.0 "without any
differences". A promise with no defined scope cannot be tested, and the
surfaces it covers differ greatly in cost
([port review](../port-approach-review.md) §1.2). Save and bones files cost
the most and shape the data model the most. In 5.0.0, saves are written
through typed `Sfo_*`/`Sfi_*` procedures whose historical ("structlevel")
backend writes C structures largely as laid out in memory, including
bitfields; a field-level backend also exists
([upstream-architecture.md](../upstream-architecture.md) §9.2).

## Decision

Save and bones files must be **exchangeable with the pinned C 5.0.0 build in
both directions**, per platform lane: the port loads files written by C and
writes files that C loads.

The other surfaces start from the review's proposed stance below. Those rows
are defaults, not yet confirmed decisions; changing one does not require
superseding this ADR.

| Surface | Stance |
|---------|--------|
| Gameplay under a fixed seed and input (state and RNG trace) | Required |
| Window-port call trace | Required |
| CLI flags, `.nethackrc`, `sysconf`, environment variables | Required |
| Playground layout and data (`nhdat`, `HACKDIR`) | Required |
| `record`, `xlogfile`, `livelog`, dumplog | Required, appendable alongside C binaries |
| Save and bones files | Required, both directions (this decision) |
| tty byte stream (escape sequences, cursor movement) | Later |
| curses, X11, Qt and native Windows ports | Out of scope |

## Considered options

### A. Saves and bones exchangeable both ways (chosen)

- Pros: a true drop-in. Existing saves keep working, and servers can mix C
  and Rust binaries that share a bones pool.
- Cons: the most expensive option. It needs explicit codecs for the C layout
  of every saved structure, per platform, and fixture files from C.

### B. Rust-only save format; only logs and scores compatible

- Pros: a free data model and simple serialization.
- Cons: switching binaries loses games in progress, and C and Rust cannot
  share a bones pool. That contradicts "drop-in".

### C. One-way import of C saves

- Pros: users can migrate their games; the port's own format can be free.
- Cons: still needs the full read codec, and a mixed C/Rust installation
  still cannot share bones files.

## Consequences

- Saved state gets explicit encoders and decoders for the 5.0.0 file layout,
  written before objects and monsters are ported. Serializing Rust structs
  with a generic library is not an option.
- In-memory values that reach saves keep their exact C encoding: enum values
  (already done for `Terrain`), stable `o_id`/`m_id` identities, and bitfield
  widths, such as the 6-bit `roomno`.
- Fixtures come from the pinned C build in each lane (macOS arm64 now, Linux
  when its lane exists) and are tested in both directions.
- Open question to settle before codec work starts: which backend and
  version checks the 5.0.0 Unix build applies to saves and bones by default.

# 0007. Sort with the platform's own qsort() where C does

- Status: accepted
- Date: 2026-11-30
- Deciders: project maintainer
- Supersedes: none

## Context

The C engine sorts with the C library's `qsort()` in 21 places, several of
them in gameplay: rooms (`sort_rooms()`), the monster generation order
(`makemon.c`), loot, shop bills, discoveries. Some comparators can return
0 for different elements, for example `mkroom_cmp()`, which compares only
`lx`. The C standard leaves the order of such elements to the
implementation, so the same seed gives different results on different
platforms ([UB-002](../upstream-bugs.md)): on macOS 26 of 200 random-room
layouts differ from a stable sort. A drop-in port must reproduce what the C
binary does on each lane ([ADR 0005](0005-platform-lanes.md)), and the C
binary gets `qsort()` from the platform's C library at run time.

## Decision

Where C calls `qsort()`, the port calls the platform's `qsort()` too.

A helper in `c_qsort.rs` sorts a slice of Rust values by sorting proxy
records with `qsort()`: one record per element, of the same size as the C
element (such as `sizeof(struct mkroom)`), holding the element's index. The
comparator is the port of C's comparator, called on the elements the
indices name. The resulting order of indices is applied to the slice. The
algorithm sees the same element count, size and comparison results as in C,
so it produces the same order. A test checks each element size against C.

## Considered options

### A. Call the platform's qsort() (chosen)

- Pros: exactly what the C binary does on that machine, including a
  different libc version; no sorting code to port or maintain.
- Cons: one `unsafe` FFI helper in the shipped crate; Miri cannot run it,
  so under Miri the helper falls back to a stable sort; each call site must
  name the C element size.

### B. Port each libc's qsort() algorithm

- Pros: pure Rust, also under Miri.
- Cons: must match Apple's libc and each glibc version exactly (glibc
  changed algorithms in 2.37), and still diverges from C wherever the
  user's libc differs from the ported one.

## Consequences

- `Level::sort_rooms` and every later port of a `qsort()` call use the
  helper, with the C comparator's tie behaviour.
- The random-room oracle sweep compares every layout, ties included.
- Platforms outside the lanes get their own libc's order, as C would.

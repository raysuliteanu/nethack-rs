# 0005. Platform lanes: add Linux x86-64 in CI

- Status: accepted
- Date: 2026-11-30
- Deciders: project maintainer
- Supersedes: [0003](0003-compatibility-surfaces.md)
- Superseded by: [0014](0014-tty-byte-stream.md), for the "tty byte stream" row only

## Context

[0003](0003-compatibility-surfaces.md) defined compatibility per platform
lane and named two lanes: macOS arm64 and Linux arm64. Two problems with that
set:

- Windows is supported only through WSL using the Linux target
  ([compatibility-baseline.md](../compatibility-baseline.md#platform-scope)).
  WSL runs almost entirely on x86-64, so the Linux target that Windows users
  get was never tested.
- x86-64 differs from both existing lanes in ways the C code can observe. On
  x86-64 Linux a plain `char` is signed, as on macOS arm64, but on arm64
  Linux it is unsigned. Saves and bones are struct memory images with a
  per-lane header, so a save written on one CPU is checked against the
  critical sizes of the build that reads it.

The development host is Apple silicon. Under Docker Desktop's default QEMU
emulation, the pinned Rust 1.100.0 toolchain segfaults on `rustc -vV`, so an
x86-64 lane cannot run there.

## Decision

The surfaces in 0003 are unchanged. The port is compatible with the pinned C
5.0.0 tty build, per platform lane, on these surfaces:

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

The lanes are:

| Lane | Where it runs |
|------|---------------|
| macOS arm64 | Natively on the development host |
| Linux arm64 | Pinned Docker image on the development host (`just linux`) |
| Linux x86-64 | The same pinned image, natively on a GitHub Actions x86-64 runner (`.github/workflows/verify.yml`) |

A phase of the [porting plan](../porting-plan.md) is done only when every
lane passes.

## Considered options

### A. Run x86-64 on a native GitHub Actions runner (chosen)

- Pros: tests the target that WSL users run; catches `char` signedness and
  other ABI differences; native speed; uses the same pinned image, because its
  digest is a multi-platform index; checks every push.
- Cons: an x86-64 divergence is found only after a push, and debugging it
  needs a CI rerun or a borrowed x86-64 machine.

### B. Run x86-64 locally under Docker emulation

- Pros: divergences are found before a push.
- Cons: under QEMU the Rust toolchain crashes; Rosetta for Docker would need a
  host setting outside the repository, and emulation is several times slower.

### C. Keep arm64 only

- Pros: no CI to maintain.
- Cons: the Windows-through-WSL support stays untested; x86-64 saves and
  bones are never checked.

## Consequences

- `scripts/linux-lane.sh` takes the architecture (`arm64` or `amd64`) and
  gives each one its own Docker volumes (`nethack-rs-linux-<arch>-*`). The
  arm64 volumes from before this ADR (`nethack-rs-linux-reference`, `-target`,
  `-cargo`) are no longer used.
- Save and bones fixtures, and the critical sizes the Rust writer emits, are
  produced and checked for three lanes; the x86-64 fixtures are built in CI.
- Rust code that ports arithmetic on a C plain `char` uses
  `std::ffi::c_char`, whose signedness follows the target as C's does, so
  each lane matches its own C build.
- Since 2026-12-16, `just linux-x86` replays games for x86-64 on the
  development host, with Rust programs cross-compiled in the arm64 image and
  run under emulation. It finds most divergences before a push, which option A
  alone could not. CI still decides whether the lane passes.
- Everything 0003 records about codecs, fixtures and later tty or curses
  requirements still applies.

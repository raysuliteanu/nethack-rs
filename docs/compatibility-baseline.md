# Compatibility baseline

The initial port targets the released NetHack 5.0.0 source, not the moving
5.0.1 development branch.

## Source pins

| Component | Version | Commit |
| --- | --- | --- |
| NetHack | `NetHack-5.0.0_Release` | `16ff59115315917b93185d026aeefea06db9b0f4` |
| Lua | 5.4.8 | `6e22fedb74cf0c9b6656e9fce8b7331db847c605` |

Run `just reference` to create or verify a shallow checkout under
`target/reference/NetHack-5.0.0/`. The task is idempotent and fails rather than
changing an existing checkout that has local edits or an unexpected commit.
The reference directory is ignored through `target/`.

NetHack's `USE_ISAAC64` configuration selects its cross-platform ISAAC64 RNG.
On the supported 64-bit Unix targets, `init_isaac64()` converts an
`unsigned long` seed to bytes in little-endian order. The Rust RNG tests use
vectors generated directly from the pinned C `src/isaac64.c`.

## Initial reference build profile

The first reference builds will use:

- `sys/unix/hints/macos.500` on macOS;
- `sys/unix/hints/linux.500` on Linux;
- the tty window port and the configuration supplied by those hints;
- the pinned Lua 5.4.8 submodule.

Build commands and resulting feature flags will be recorded here when the
reference build lane is added. No build is implied by the checkout task alone.

## Platform scope

- Native macOS on the development host.
- Linux through a pinned Docker container or `sbx` snapshot.
- Windows only through WSL using the Linux target; native Windows is excluded.

The C reference and Rust implementation must use the same source, data,
configuration, seed, and scripted input for each differential scenario.
CPU architecture and save-format feature flags are part of each test lane's
baseline.

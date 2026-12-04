# Architecture

This document is an initial home for the port's architectural vocabulary. It
will be expanded into a fuller description of the Rust architecture after the
port is complete. For the structure of the pinned C implementation, see
[upstream-architecture.md](upstream-architecture.md). Domain concepts are
defined in [GLOSSARY.md](GLOSSARY.md).

## Verification and compatibility

- **C Oracle** — The pinned C implementation used as the behavioral reference
  for differential verification.
- **RNG Trace (`RngDraw`)** — The ordered record of gameplay RNG bounds and
  results compared between C and Rust.
- **Compatibility Surface** — An observable behavior or file format that the
  port promises to reproduce.
- **Platform Lane** — A supported OS/architecture combination on which
  compatibility must hold.
- **Bug Compatibility** — Deliberately preserving an upstream NetHack defect
  when correcting it would change behavior.
- **Window Trace** — The ordered window-port events compared during replay
  verification.

## State and identity

- **Intrusive ID List** — An ordered object or monster chain represented by
  links stored on the entities themselves. Object and monster stores own the
  entities, while these ID links preserve the C lists' membership and order.

## Persistence

- **Saved Game** — The persistent state of a run, exchangeable with the
  pinned C version under the compatibility goals.
- **Level File** — The persisted representation of a visited, currently
  inactive level.
- **Bones File** — A saved level containing remnants of a previous
  character's death for possible inclusion in a later game.

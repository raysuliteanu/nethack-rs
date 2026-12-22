# Changelog

What changed for players in each release. What the port supports, how it was
checked and the known differences from C are in
[docs/compatibility.md](docs/compatibility.md).

## 0.1.1 (2026-12-19)

Tag `v0.1.1`; the version is the crate's (`Cargo.toml`). The game plays as
in 0.1.0; what changed is around it.

- **NetHack's license:** each file derived from NetHack's source now says so
  at its top, with the copyright lines of the C files it comes from, as the
  NetHack General Public License asks of a modified NetHack; `LICENSE` says
  that the port is one, and names Lua's MIT license. `just check` keeps the
  notices in place.
- **Windows:** supported through WSL 2 with the Linux build, and tested there
  (the `wsl` workflow, started by hand); WSL 1 is not supported.
- **The README** says that the port is unofficial and where to report its
  bugs, and how it was made: with AI coding agents, checked against the C
  engine. A bug report form asks what a report needs, among it whether C
  5.0.0 does the same.
- ADRs 0014 (the terminal's bytes are a required surface) and 0015 (the data
  files and Lua kept in the repository) are accepted, and CI compares the data
  files with C's build on every Linux lane.
- **Linux:** the game no longer reads `~/Library/Preferences/NetHack Defaults`,
  which C reads on macOS only.

## 0.1.0 (2026-12-18)

Tag `v0.1.0`; the version is the crate's (`Cargo.toml`). The first release
of the port: a Rust program that replaces the C `nethack` of a NetHack 5.0.0
tty installation (`NetHack-5.0.0_Release`, commit `16ff591`), with the
player's options file, saved games, bones and score files, and the same
screens and terminal output under the same seeds
([ADR 0005](docs/adr/0005-platform-lanes.md),
[ADR 0014](docs/adr/0014-tty-byte-stream.md)).

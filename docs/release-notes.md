# Release notes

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
([ADR 0005](adr/0005-platform-lanes.md),
[ADR 0014](adr/0014-tty-byte-stream.md)).

### Where it runs

macOS arm64, Linux arm64 and Linux x86-64, the lanes that the comparisons
run on (on Linux x86-64, those on a terminal run in the nightly job only).
From a clone, `just install` builds it and installs it where C's
`make install` would put it, with C 5.0.0's own data files and Lua; it needs
the Rust toolchain, `just`, a C compiler and ncurses, and no C build.
[install.md](install.md) says how to install it beside or in place of a C
game. It takes over:

- a C game built and installed as its instructions say, with the stock hints
  and `make install`;
- Homebrew's and Fedora's packages, which keep saved games and scores apart
  from the game (`VAR_PLAYGROUND`): build with `just install PLAYGROUND --var
  DIR`;
- a build with `NOCWD_ASSUMPTIONS`, where `sysconf` and the options file say
  where each kind of file goes.

Not supported: the curses, X11, Qt and Windows window ports, and musl
(Alpine), which is planned ([porting plan](porting-plan.md#after-parity)).

### How it was checked

Against the pinned C engine, draw by draw of the random number generator
([oracle-workflow.md](oracle-workflow.md)): every level of every dungeon for
200 seeds; every role, race, gender and alignment up to the first keystroke;
games of a bot of up to 5,000 commands for every role on 200 seeds, from the
usual start and from unusual states; long games that C and the port take
turns to play through saves; the ways a game ends; and on a terminal, the C
tty game and the port side by side, screen by screen and byte by byte, with
every form of the command line that `nethack --usage` lists. The
save and bones readers, the options parser and the Lua API are fuzzed, and
a nightly soak plays new seeds.

### Known differences

Each is a bug in the port unless it says otherwise. Report others: the port
is meant to show no difference.

- When a Lua script fails where C gives up on it (a `panic()`), the port's
  message reads `Lua error in NAME: MESSAGE`; C's reads
  `Lua error SID:NAME MESSAGE`.
- If the data archive cannot be read, the port fails at once ("Oops..."),
  where C first says `nhl_loadlua: Error opening (nhlib.lua)` with
  `impossible()`.
- If the terminal's modes cannot be set while the game ends, the port's
  complaint comes after the last screen's escape sequences, not before them
  as in C's buffered output.
- A save or bones file whose values C would use to index its tables without
  a check (undefined behaviour in C) is refused as damaged.
- On purpose, as not part of the game's play: `#saveoptions` writes with the
  player's rights ([UB-098](upstream-bugs.md)); a failure to give up a setuid
  game's rights stops the program ([UB-101](upstream-bugs.md)); and the menu
  of saved games finds compressed saves in a separate directory, as
  Homebrew's patched C does ([UB-103](upstream-bugs.md)).
- On purpose, as in [install.md](install.md#what-differs): the version shows
  the port's build date and commit, a failure gives Rust's backtrace, and
  `recover` stays C's.

Bugs of C 5.0.0 that the port keeps, because a fix would make it differ,
are in [upstream-bugs.md](upstream-bugs.md).

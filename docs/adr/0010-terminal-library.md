# 0010. Link ncurses for the drop-in release, behind one module

- Status: accepted
- Date: 2026-12-17
- Deciders: project maintainer
- Supersedes: none

## Context

C's terminal window port (`win/tty`) positions the cursor and draws itself. It
uses the curses library for one thing: the termcap calls (`tgetent()`,
`tgetstr()`, `tgetnum()`, `tgoto()`, `tparm()`, `tputs()`) that look up, fill
in and pad what the terminal named by `$TERM` understands. The port to Rust
must show the same screens, and the bytes that it sends are to be compared with
C's later (Phase 12.4).

The choices are:

1. Link `ncurses`, as C does, and call the same functions.
2. Read the same terminfo database with Rust code: either a crate, or our own
   reader with our own versions of `tparm()` and `tputs()`.
3. Use a Rust terminal crate (`crossterm`, `termion`). These mostly assume an
   ANSI terminal and send their own sequences.

The third gives up old terminals and C's output. The second removes a C
dependency, but any difference in how it reads the database or fills in
parameters shows on some terminal that we do not test.

## Decision

Link `ncurses` for the first release, whose purpose is to prove that the port
can replace the C program. All calls into it are in one module,
`src/terminal/capabilities.rs`, behind a type that the rest of the port uses.
Only that module has `unsafe` code for `ncurses`.

Once the release has shown that it is compatible, the cleanup that follows may
replace the module's contents with Rust code. The comparison of terminal output
with C's is then the test for it.

The modes of the terminal (`termios`) and its size (`ioctl`) go through the
`libc` crate, in `src/terminal/modes.rs`.

## Consequences

- The same database and the same library as C give the same sequences, so
  screens can differ only by what our code does. On macOS that means the same
  library that C's hints choose: Homebrew's or MacPorts' ncurses, whose
  database is newer than the system's, when it is installed (`build.rs`).
- The binary needs `libncurses` at run time, which both platforms have, and its
  development package to build on Linux.
- `ncurses` keeps its state in globals. The game has one terminal, so that does
  no harm.
- Replacing the library later changes one module, not the window port.

# Compatibility

What the port supports, how it was checked against C NetHack 5.0.1, and where
it is known to differ. What changed in each release is in
[CHANGELOG.md](../CHANGELOG.md).

## Where it runs

macOS arm64, Linux arm64 and Linux x86-64, the lanes that the comparisons
run on (on Linux x86-64, those on a terminal run in the nightly job only).
From a clone, `just install` builds it and installs it where C's
`make install` would put it, with C 5.0.1's own data files and Lua; it needs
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
The ncurses that the build needs is for the tty port, not for a curses one
([the difference](ARCHITECTURE.md#ncurses-and-the-curses-interface)).

## How it was checked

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

## Known differences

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
  a check (undefined behaviour in C) is refused as damaged. So is a save
  file whose hero's name has an impossible size or mode, for which C panics
  ("get_plname_from_file() invalid plname size read").
- On purpose, as not part of the game's play: a failure to give up a setuid
  game's rights stops the program ([UB-101](upstream-bugs.md)); and the menu
  of saved games finds compressed saves in a separate directory, as
  Homebrew's patched C does ([UB-103](upstream-bugs.md)).
- On purpose, as not part of the game's play: when the terminal changes its
  size while a menu of the character selection is up, the tty port draws the
  menu again at once, where C asks for a key and takes it as ESC, which
  quits the game ([UB-120](upstream-bugs.md)).
- On purpose, as in [install.md](install.md#what-differs): the version shows
  the port's build date and commit, a failure gives Rust's backtrace, and
  `recover` stays C's.

Bugs of C 5.0.1 that the port keeps, because a fix would make it differ,
are in [upstream-bugs.md](upstream-bugs.md).

# README

This is a port of [NetHack](https://github.com/NetHack/NetHack) to Rust.

It is unofficial: it is not affiliated with or endorsed by the NetHack
DevTeam. Report problems with it in
[this repository's issues](https://github.com/raysuliteanu/nethack-rs/issues),
not to the DevTeam; the issue form asks whether C NetHack 5.0.1 does the same
thing. For now, bug fixes are the only contributions accepted:
see [CONTRIBUTING.md](CONTRIBUTING.md).

**How it was made:** the port was written with AI coding agents (Anthropic's
Claude, through Claude Code), working under my direction from the C source.
Its correctness does not rest on trusting that code: the game is checked
against the pinned C engine, which the tests link as an oracle. Random numbers
are compared draw by draw, every level of every dungeon cell by cell for 200
seeds, games that a bot plays for every role on 200 seeds, saves in both
directions, and the terminal output byte by byte; the
[porting plan](docs/porting-plan.md) and
[oracle workflow](docs/oracle-workflow.md) describe how.

**Why it was made:**
Why? Why not? But honestly, one reason is because the C codebase is VERY hard to
read and understand. NOTE: this is not meant as a criticism of the maintainers
and developers! It's a 40 year legacy of an awesome game. I just find it very
hard to figure out.

I first played NetHack circa 1992, give or take. It was a perfect game for me -
I had played AD&D since around 1981. I loved how complex the game was, how many
variations, and how the spoilers affected the game. I've played it here and
there ever since, seeing how it evolved. Good times.

While the game is meant to be fully byte- and
bug-compatible with the C version ([docs/compatibility.md](docs/compatibility.md)
lists the known exceptions), the code fixes names of files, types, variables
and such to something actually understandable. A first stage of refactoring
has since grouped the modules into directories and given C's constant families
types ([docs/refactoring-plan.md](docs/refactoring-plan.md)); a second stage, for
"better" architecture, maintainability and such (with "better" TBD), is planned.

The port is based on the released NetHack 5.0.1 source, tag
`NetHack-5.0.1_Release` at commit
[`08eef34`](https://github.com/NetHack/NetHack/tree/08eef34d844507c0da7366bb3d06edfd60bedc28),
with the Lua 5.5.1 that it carries. It is not based on the `NetHack-5.0`
branch, which goes on past the release. Release 0.2.0 is the last version of
the port that matches NetHack 5.0.0. See
[docs/compatibility-baseline.md](docs/compatibility-baseline.md). I intend to
only support the 3 most common OSes today - macOS, Linux and Windows - and for
all, just TTY. On Windows, the Linux build is supported under WSL 2 (WSL 1 is
not), and was tested there: the `wsl` workflow, started by hand with
`gh workflow run wsl`, installed it from a clone in Ubuntu 24.04 on WSL 2 and
played, saved and restored a game (December 2026). A native Windows port, which
[docs/adr/0005-platform-lanes.md](docs/adr/0005-platform-lanes.md) leaves out,
may come at some point.

**You don't need C NetHack to play it.** The port is a complete game on its
own: build it, run it, and play. It brings everything the game needs, C
5.0.1's own data files and Lua included, and no C NetHack has to be installed.
Currently it is only buildable from source, described below. If you want to
do development, that will require some additional dependencies (see
[docs/install.md](docs/install.md)).

The port is meant as a drop-in replacement for C NetHack 5.0.1, but the point
of that is not that you must replace anything: it is that you are playing the
same game, not a different one that looks like it. The rules, the monsters,
the dungeon, the random numbers, the messages and screens, and the options,
save, bones and score files are all the same as C's. If you notice _any_
difference from C NetHack 5.0.1, it is a bug in the port. What "drop-in"
covers is defined in
[docs/adr/0005-platform-lanes.md](docs/adr/0005-platform-lanes.md).

Because the files are the same, you can also use the port with a C NetHack
you already have, if you want to: carry on your C saved games in it, keep
the same score list, run the two side by side, or put it in place of the C
game. None of that is needed to play.

The approach is a Rust rewrite, function by function from the C source,
checked against the pinned C engine; see
[docs/adr/0001-porting-strategy.md](docs/adr/0001-porting-strategy.md).

One future change will be to support non-compatible play/options. For example,
the C version's save files are images of its memory, so a save file from one
kind of machine cannot be read on another without first converting it with C's
`sfctool`. As a fully compatible port, by default the port writes the same
files, and it does not read `sfctool`'s portable format. But for those who
don't need or want that compatibility, I may add a "--portable-save" flag or
configuration option so save files are usable across systems.

## Playing it

You need a Rust toolchain, `just`, a C compiler and ncurses; nothing of C's
NetHack. (ncurses is the library that knows your terminal's codes, for moving
the cursor and the like. The TTY game needs it, as C's does; it does not mean
that the port has NetHack's curses interface.) From a clone:

```sh
just install
```

builds the game and installs it where C's `make install` would put it:
`~/nethackdir` on macOS, `~/nh/install/games/lib/nethackdir` on Linux. Run
`nethack` there. The game runs in a playground, the directory that holds its
data, saved games and scores. Like C's, the program finds that directory from
the path it was built with, which `just install` sets, so no environment
variables are needed. It reads your options from `~/.nethackrc` or
`NETHACKOPTIONS`, as C does. The data files are C 5.0.1's own, under
NetHack's General Public License ([data/license](data/license)).

That is all you need to play. `just install DIRECTORY` installs into
another directory instead.

### With a C NetHack you already have (optional)

If you already play C NetHack 5.0.1, the port can use its files: your options
file as it is, and copies of your saved games, or the originals. To try it
next to an installed C game without changing that game, give the port its own
playground, made from the C game's files. With Homebrew's `nethack`:

```sh
P=~/games/nethack-rs                     # any directory
B=$(brew --prefix nethack)/libexec       # Homebrew's game data
mkdir -p "$P/save"
cp "$B"/{nhdat,license,symbols,sysconf} "$P/"
touch "$P"/{perm,record,logfile,xlogfile,livelog}
cp "$(brew --prefix)"/share/nethack/save/* "$P/save/"   # copies of your saved games
just install "$P" --force                # puts the game in, keeps the files above
"$P/nethack"
```

Homebrew builds C with `VAR_PLAYGROUND`: it keeps saved games and scores
apart from the game, in `$(brew --prefix)/share/nethack`. The port can do the
same, so that it shares them with Homebrew's game instead of copies:
`just install "$P" --var "$(brew --prefix)/share/nethack"`. Then the port
restores Homebrew's saved games where they are, and deletes each one as it
restores it, as C does.

These steps only read Homebrew's files. When the port restores a game, it
deletes the copy in `$P/save`, not the original. Still, back up these two
before you play:

- `$(brew --prefix)/share/nethack`: your saved games, scores and logs;
- `~/.nethackrc`: your options.

The port's save files are the same as C's. To carry on a game in the C game,
save it in the port, then copy it from `$P/save` over the original in
Homebrew's `save` directory.

To put the port in place of a C game, which `just install` can back up
first, or next to it under another name, see [docs/install.md](docs/install.md).

## Porting status

The port is playable on its own, and can also take the place of the C game
in an installed NetHack 5.0.1.
All 12 phases of the [porting plan](docs/porting-plan.md) are complete; see
[docs/compatibility.md](docs/compatibility.md) for what was checked and the
known differences, and the [changelog](CHANGELOG.md) for each release.
The port matched NetHack 5.0.0 until release 0.2.0, and was then moved to
5.0.1 ([docs/upstream-5.0.1-plan.md](docs/upstream-5.0.1-plan.md)).

- verification infrastructure: an in-process C oracle, level and replay
  comparison, and `just verify` in CI
- core primitives and static data: the RNG and every static table match C
- the new-game prelude up to and including dungeon topology
- the object and monster model: `mksobj`, `mkobj` and `makemon` match C for
  every object class and monster
- complete level generation: every level of every dungeon (ordinary levels,
  mazes, themed rooms, every special level script, the quests of all 13
  roles, the Planes and the tutorial) matches C, both made one at a time and
  built as a whole dungeon in one game, for 200 seeds, on macOS arm64,
  Linux arm64 and Linux x86-64
- a complete new game: for every valid role, race, gender and alignment, a
  new game matches C up to its first keystroke (the starting inventory and
  pet, the first map, the messages, the status line and every draw of the
  RNG), on macOS arm64, Linux arm64 and Linux x86-64
- display, vision and messages: the whole of vision and the map display
  (hallucination, warnings, detection, the Rogue level, temporary glyphs),
  messages, the status line, object names, and the commands that take no
  time: looking here (`:`), farlook with the getpos cursor (`;`) and the
  inventory (`i`) match C for every valid role, race, gender and alignment
- the move loop and the hero's actions, on levels without monsters: moving,
  travel and stairs, time passing, the inventory and containers, and wearing,
  eating, drinking, reading, casting, zapping and using tools match C in
  scripted replays
- monsters and combat: monsters and pets move, fight, shoot, cast, steal, use
  items and change shape; the hero fights, changes form and dies; shops,
  priests, the vault guard and the quest's figures deal with the hero. Whole
  games that a bot plays, of up to 5,000 commands, match C for every role on
  200 seeds, on macOS arm64, Linux arm64 and Linux x86-64
- everything else in the game: traps, digging, drawbridges, kicking, throwing,
  riding, punishment, prayer, artifacts, instruments, detection, lookups, the
  quest, the endgame and wizard mode. Games that a bot plays from unusual
  states (in another form, riding, under water, deep in Gehennom) match C for
  every role on 200 seeds, on macOS arm64, Linux arm64 and Linux x86-64
- saved games, bones and the end of the game: games and bones move between
  Rust and the C game in both directions, and long games that the two take
  turns to play match those that C plays alone; quitting, escaping, ascending,
  other deaths, the score files, the live log and the dumplog match C, on macOS
  arm64, Linux arm64 and Linux x86-64 (C writes a dumplog only on Linux)
- the drop-in binary: Unix startup and the command line, the options file,
  `NETHACKOPTIONS`, `sysconf` and symbol sets, the data archive, the tty
  window port on ncurses, mail on Linux, and `just install` into a C
  playground. With the player's own options file, the C tty game and the port
  show the same screens under the same seeds, and each goes on with the
  other's saves, on macOS arm64 and Linux arm64; on Linux x86-64 the games,
  saves and endings match C
- hardening and release: fuzzing of the options parser, the save and bones
  readers and the Lua API; a nightly soak of the bot on new seeds; benchmarks
  against C; the same terminal bytes as C's tty game; C's builds that keep
  saved games apart (`VAR_PLAYGROUND`, as Homebrew and Fedora build it) or let
  the configuration place each kind of file (`NOCWD_ASSUMPTIONS`); a build
  from a clone with no C build, with C's data files and Lua in the
  repository; and an audit of the unsafe code

As of December 2026, 4,879 of the 5,453 C functions of the game and the Unix
tty build are ported, 567 need no counterpart, and 7 that NetHack 5.0.1 adds
to its saved files are still to come; run `just port-coverage` for the
current count. What comes after parity is in the
[porting plan](docs/porting-plan.md#after-parity).

The phases and their exit criteria are described in
[docs/porting-plan.md](docs/porting-plan.md), and progress is tracked item
by item in [docs/porting-checklist.md](docs/porting-checklist.md).

## LICENSE

This project adopts the NetHack General Public License as described in
[LICENSE](LICENSE).

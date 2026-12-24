# Installing the Rust game

The Rust game is a complete NetHack 5.0.1 on its own: build it, install it
and play. It needs no C NetHack, built or installed; it brings C 5.0.1's own
data files and Lua with it.

It is meant as a drop-in replacement for the C `nethack` 5.0.1 program of a
Unix tty installation ([ADR 0005](adr/0005-platform-lanes.md)). That does not
mean you have to replace anything. It means the game is the same as C's in
every respect: the same rules, random numbers, messages and screens, and the
same options, save, bones, score and log files.

Because the files are the same, the port can also work with a C installation
you already have, if you want it to: next to the C game, sharing its files,
or in its place, where the player's options file, saved games, bones, scores
and logs all go on working. The sections below cover both: installing the
port on its own, and installing it into a C game's playground.

## Building

The game needs:

- the Rust toolchain that `rust-toolchain.toml` pins, which `rustup` installs
  on the first `cargo` command;
- `just` (1.21 or later, as Ubuntu 24.04 packages it), `git`, a C compiler
  and `make`;
- ncurses, as C links it: on macOS, Homebrew's or MacPorts' if there is one,
  else the system's; on Linux, the `libncurses` development package. The tty
  game looks up the terminal's control codes with it; NetHack's curses
  interface, another display, is not in the port
  ([why](ARCHITECTURE.md#ncurses-and-the-curses-interface)).

On Windows, build and play in a Linux distribution under WSL 2, as on Linux.
WSL 1, which translates system calls instead of running a Linux kernel, is
not supported.

That is all a player needs: from a clone,

```sh
just install
```

builds the game and installs it where C's `make install` would (below). It
needs no C build. The port runs the game's Lua scripts in the same Lua 5.5.1
that C carries, from its own submodule `vendor/lua` at Lua's tag `v5.5.1`,
which `just lua` (and `just install`) fetches and builds into
`target/lua-5.5.1`. The game's data files are C 5.0.1's own, in `data/`
([ADR 0015](adr/0015-game-data-files.md)); NetHack's General Public License,
in `data/license`, covers them.

Working on the port takes more. `just reference` fetches NetHack 5.0.1 at the
pinned commit into `reference/`, and the comparisons with C need more:
`just reference-build` builds the C game itself, which also needs the tools
of C's hints file (on macOS, Homebrew's `bash` and `mandoc`); the checks need
`shellcheck`, `rg`, `universal-ctags`, Python 3 and cargo-nextest; ASAN and
the fuzzers need the nightly named in the Justfile; the Linux lanes need
Docker. [oracle-workflow.md](oracle-workflow.md) describes them.

## The playground

C's `make install` puts its game and files in one directory, `HACKDIR`, which
its hints file chooses: `/usr/games/lib/nethackdir` by default, or what
`sys/unix/hints/macOS.501` and `linux.501` set. The port finds its files the
same way, in the directory it was built with:

```sh
NETHACK_HACKDIR=/usr/games/lib/nethackdir cargo build --release --bin nethack
```

Without `NETHACK_HACKDIR` it uses `/usr/games/lib/nethackdir`. As in C, the
environment variables `NETHACKDIR` and `HACKDIR`, or the `-d` option, choose
another directory; the game then gives up its own rights (C's `SECURE`).

The playground holds:

| File | What it is |
| --- | --- |
| `nethack` | the game |
| `nhdat` | the data files in one archive (C's `DLB`); `license` and `symbols` stay outside it |
| `sysconf` | the system's configuration: who may use wizard mode, score options, `DUMPLOGFILE` |
| `perm`, `record`, `logfile`, `xlogfile`, `livelog` | the lock file, scores and logs, which must exist |
| `save/` | saved games |
| `paniclog` | trouble reports, made when first needed |
| level files and bones | made while games run |

The port reads `nhdat`, `sysconf` and the symbol files from C's installation
as they are; it has none of its own.

## Saved games and scores in another directory

A C game can be built with `VAR_PLAYGROUND=<dir>`, as Homebrew builds it: the
game, `nhdat` and `sysconf` stay in `HACKDIR`, and the files that games change
(saved games, level files, bones, scores and logs, locks, `paniclog`) go in
`<dir>`. `--showpaths` then lists the directory of each kind of file. The port
does the same when it is built with `NETHACK_VAR_PLAYGROUND=<dir>`, which
`just install PLAYGROUND --var <dir>` sets; `<dir>` gets the score and log
files and `save/` if it lacks them. As in C, this holds only when the game runs
from its own `HACKDIR`.

A C game can also be built with `NOCWD_ASSUMPTIONS`, which the Unix hints leave
off: then `sysconf` and the options file can name the directory of each kind
of file (`HACKDIR`, `LEVELDIR`, `SAVEDIR`, `BONESDIR`, `DATADIR`, `SCOREDIR`,
`LOCKDIR`, `CONFIGDIR`, `TROUBLEDIR`). The port does the same when it is built
with `NETHACK_NOCWD_ASSUMPTIONS=1` set; without it, as without it in C, those
lines are ignored.

## `just install`

```sh
just install /usr/games/lib/nethackdir
```

builds the game for that playground and installs it as `nethack`. Without a
directory, `just install` installs where C's `make install` puts the game with
the stock hints: `~/nethackdir` on macOS, `~/nh/install/games/lib/nethackdir`
on Linux (where 5.0.1 installs with `WANT_SHARED_INSTALL=1`; without it, 5.0.1
installs into the `playground` of its source tree, where 5.0.0 did not). If the
directory is not empty, it asks what to do with the files already there:

- **back up**: move them all into `backup/` in the playground (`backup.2`,
  `backup.3`, ... if that exists), then install into the empty directory,
  with fresh game files (below);
- **overwrite**: replace the game, and keep the data files, `sysconf`, saved
  games, scores and logs;
- **quit**: change nothing.

`--force` (`just install PLAYGROUND --force`) overwrites without asking; off a
terminal, the recipe fails unless it is given. Either way the new program
gets the old game's owner, group and mode, so that a C game installed setgid
`games` is replaced by a Rust game installed the same way. Changing the owner
needs the rights to do so: run the recipe with `sudo` for a system-wide
installation. The release build takes a minute or so; on a terminal it prints
a dot every 5 seconds meanwhile, which `-q` (`just install PLAYGROUND -q`)
leaves out.

With `--name NAME`, the game goes in as `NAME` next to the files already
there, without asking, and the C game stays where it is, to compare the two:

```sh
just install /usr/games/lib/nethackdir --name nethack-rs
```

A directory without C's files gets them from `data/`: `nhdat`, which the
`data_archive` program writes byte for byte as C's build does, `license`,
`symbols`, a `sysconf` as C's `make install` writes it for the system
(`scripts/make-sysconf.sh`), the empty score and log files and `save/`.
`just check-data`, part of `just check`, keeps `data/` and `vendor/lua` equal
to the pinned C build's. Like C's `make install`, that leaves the owner and permissions of
those files to the user.

## Permissions

The game must be able to write the playground's files for every player. C's
hints give two layouts, and the port needs the same:

- **A system-wide game**, as on most Linux systems: the playground and its
  files belong to a group such as `games`, and the game is setgid that group.
  `linux.501` installs with `GAMEPERM = 0755` for the program and
  `VARFILEPERM = 0600`/`VARDIRPERM = 0755` for the files; a setgid installation
  uses modes 2755, 0664 and 0775 instead, as `macOS.501` does for root
  (`GAMEPERM = 02755`, `VARFILEPERM = 0664`, `VARDIRPERM = 0775`).
- **A game of one user**, which C's hints install in the user's home or the
  source tree (`GAMEPERM = 0500` or `0700`, files `0600`): everything belongs
  to that user, and the game needs no special rights.

The game makes new files readable and writable by the user and group only
(C's `FCMASK`, 0660). When it runs with rights the player lacks, it reads the
player's own options file with the player's rights.

## What differs

The port is meant to show no difference. Where it cannot be the same program,
it says so:

- `--version`, `#version` and the start-up banner give the port's build date
  and commit.
- When the port fails, it ends the game as C's `panic()` does, with an error
  save file (`save/<uid><name>.e`) and a `paniclog` line, but gives Rust's
  backtrace, and offers no crash report to NetHack's developers.
- Mail works where C's build has it: on Linux, not on macOS
  ([porting plan, Phase 11](porting-plan.md#phase-11-the-drop-in-binary)).
- C's `recover` program, which rebuilds a game from the level files of one
  that broke off, stays C's: the files are the same.

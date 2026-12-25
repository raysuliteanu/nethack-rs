# Architecture

How the Rust port is put together, for a reader who knows Rust and NetHack
but has not read the C source. For the structure of the pinned C
implementation, see [upstream-architecture.md](upstream-architecture.md);
domain words are defined in [GLOSSARY.md](GLOSSARY.md); the decisions behind
the design are the [ADRs](adr/README.md). The last part of this file is the
port's own vocabulary.

## Crates and programs

| Where | What |
| --- | --- |
| `src/` | The `nethack-rs` crate: the library `nethack_rs`, which is the whole game but for its terminal. It has no terminal code and does not link ncurses |
| `crates/nethack-tty` | The tty window port (the library `nethack_tty`) and the program `nethack` (`src/main.rs`), which hands the port to the game ([ADR 0022](adr/0022-tty-port-crate.md)). A plain `cargo build` builds it with the game |
| `crates/nethack-data` | The library `nethack_data`, which the game uses and which knows nothing of it ([ADR 0019](adr/0019-three-crates.md)): `tables/`, the static tables, generated from the compiled C tables, and the types they hold (`Species`, `WornSlots`, ...) with their predicates, written by hand; `rng.rs`, the RNG; `support/`, helpers with nothing of the game in them: strings, map positions (`Coord`), the C library's sort, the calendar, regular expressions |
| `src/bin/data_archive.rs` | The program `data_archive`, which writes the data archive `nhdat` for `just install` |
| `crates/nethack-verification` | Verification drivers, unpublished and not built by plain `cargo build` ([ADR 0013](adr/0013-separate-compatibility-verification.md)): `replay` plays a keystroke script and writes the traces the C oracle writes, `explore` is the bot that plays whole games, `dump_level`, `dump_levels` and `dump_dungeon` write levels in the oracle's dump format |
| `crates/nethack-oracle-sys`, `crates/nethack-oracle` | Test-only: the C engine linked in-process, with tests that compare a Rust function with its C original ([compatibility-baseline.md](compatibility-baseline.md#in-process-oracle)) |
| `fuzz/` | cargo-fuzz targets (`just fuzz`), outside the workspace |
| `benches/` | Criterion benchmarks of the port alone (`cargo bench`) |
| `oracle/` | The C side of the comparisons: the shim oracle's window port, patches to C, and the keystroke scripts |
| `scripts/` | The comparison sweeps, the reference builds and the Linux lanes |

The library is a port, not a translation: modules are named for what they do
and keep C's behaviour, order and text, not C's names. Each module starts
with `//! C: file.c` lines for the C files it covers, and each function has
`/// C: file.c:function()` lines for the C functions it ports.
`just port-coverage` checks those markers against the pinned C source, and
`just naming-check` checks the names (see `AGENTS.md`).

## The module tree

The library's modules are grouped by subject. A directory `src/x/` has its
root in `src/x.rs`; a file larger than about 3,000 lines is split the same
way (`action/zap.rs` and `action/zap/`). Nearly every module is a part of
`impl Game`, so the directories say where to find code, not what may call
what: they depend on one another freely
([refactoring-plan.md](refactoring-plan.md#dependency-graph-02)).

| Where | What |
| --- | --- |
| `game.rs`, `game_loop.rs`, `end_of_game.rs` | The game's state, the move loop, and how a game ends |
| `flags.rs`, `option_defaults.rs`, `action_context.rs`, `timer.rs` | Flags and their defaults, what the hero is in the middle of doing, timers |
| `hero/` | The hero: making one, roles, attributes, movement, traps, polymorph, prayer, spells |
| `monster/` | Monsters: types and traits, making them, their turn, movement, items, spells and death; pets, priests, vault guards, steeds |
| `object/` | Objects: types, making them, their names, inventory, containers, artifacts |
| `combat/` | Fighting: the hero's attacks, monsters' attacks on the hero and on each other, missiles, rays, explosions, theft |
| `action/` | What the hero does with things and places: apply, eat, drink, read, zap, wear, wield, dig, kick, engrave |
| `shop/` | Shopkeepers, their goods and dealings |
| `dungeon/` | The dungeon and its levels: topology, the level, traps, teleporting, regions, the quest |
| `level_generation/`, `lua/` | Making levels: rooms, corridors, mazes, caves and special levels, and the Lua engine with the API level scripts call |
| `display/` | What the hero sees: vision, the glyph map, symbols, light |
| `command/` | Commands: reading and dispatching them, looking, help, enlightenment, wizard mode |
| `interface/` | The window port, the terminal port, messages, the status line, menus, key bindings, colors |
| `options/`, `options.rs` | The options table, parsing and the options menu |
| `persistence/` | Saves, restores, bones and the score file |
| `program/` | The program around the game: startup, the command line, configuration, the playground, Unix |
| `rumors.rs`, `tributes.rs` | Texts read from the data files |

## The program

`main()` (in `crates/nethack-tty`) calls `command_line::run()` with the
function that makes the tty port; `run()` follows C's
`sys/unix/unixmain.c`: early options, the window port, the command line, the
options file and `NETHACKOPTIONS` (`program/configuration.rs`, `options.rs`,
`options/`), the playground and its lock (`program/playground.rs`), signals,
then either restoring a saved game (`persistence/restore.rs`) or a new one
(`hero/new_hero.rs`, `dungeon/init.rs`), and the move loop (`game_loop.rs`).
Each turn the loop runs monsters and timers, then reads a command
(`command.rs`, `interface/key_bindings.rs`) and dispatches it to the module
of that action (`hero/movement.rs`, `action/eat.rs`, `action/zap.rs`,
`action/apply.rs`, ...). The game ends in `end_of_game.rs`, which writes bones
(`persistence/bones.rs`) and scores (`persistence/score_file.rs`).

## The game's state

One `Game` value (`game.rs`) owns everything that C keeps in globals: the
hero (`Hero`), flags, the current level (`Level`, `dungeon/level.rs`), the
dungeon's topology (`dungeon.rs`), the RNG, the object and monster stores,
timers, light sources, the message state and the window port
([ADR 0004](adr/0004-game-state-model.md)). Ported functions are methods on
`Game` and take `&mut self`, so their bodies read like the C.

The busiest of these are fields of `Game` itself (`hero`, `level`,
`objects`, `monsters`, `rng`, `flags`, `topology`, `window`). The rest sit
in thirteen structs that `Game` holds, each for one subject: `Clock`,
`Context`, `Catalog`, `Options`, `Display`, `Interface`, `Program`,
`HeroExtras`, `LevelExtras`, `LevelGeneration`, `OffLevelLists`,
`DungeonState` and `CoreScript`. A timer is `game.level_extras.timers`, the
move counter `game.clock.moves`
([ADR 0016](adr/0016-stage-2-frees-structure.md)).

Objects and monsters live in stores keyed by their C ids (`ObjectId`,
`MonsterId`). C's lists (a level's objects, a pile, a container, the
monsters) are intrusive id links on the entities, walked and changed in C's
order, because that order shows in the RNG draws and in save files.

Data keeps C's shapes: fixed capacities (`ROWNO`, `COLNO`, inventory letters)
and integer widths follow C, and the static tables in
`crates/nethack-data/src/tables/` are generated from the compiled C tables
(`just gen-tables`,
[ADR 0006](adr/0006-static-tables.md)). Where the platform's C library shows
(the order of `qsort()`, local time), the port calls it
([ADR 0007](adr/0007-libc-qsort-order.md)).

C's other constant families are typed too, each over the integer of the
field that holds it. An index or id that reaches a save file is a newtype
with module-level constants under C's names (`Species`, `ObjectTypeId`,
`SkillKind`, `ArtifactNumber`, `AttackKind`, `DamageType`): it holds any
value, as C's field does, and arithmetic on it is written on the inner
integer (`.0`, `.index()`). Only a family that is never saved is an `enum`
(`MonsterSound`). A map position that is stored is one `Coord` field
(`Monster::position`, `Object::position`); a function takes a `Coord` where
its callers hold the point as one value, and `x, y` where they loop over the
map. Families left as integers say why at their definition.

C's bit-mask families are flag types made with the `bitflags` crate
(`StepPermissions` in `monster/positions.rs` was the first). Each wraps the
integer of the field that holds it, derives `Clone, Copy, Debug, PartialEq,
Eq, Hash`, and declares no named flags, only `const _ = !0;`, so that it keeps
every bit, named or not, and `!flag` complements all bits as C's `~` does.
The flags are module-level constants under their usual names, built in
`const` with `Type::from_bits_retain(value)`, and composites with
`.union()`. A C test `x & MASK` becomes `x.contains(MASK)` when `MASK` is
one bit or C asks for all of its bits (`(x & MASK) == MASK`), and
`x.intersects(MASK)` when C asks for any of them (`(x & MASK) != 0` with
several bits): read each test, since the wrong one changes behaviour. The
integer is reached with `.bits()`, and a value read from a file or from C
becomes a flag type with `from_bits_retain`, never `from_bits`, which drops
unknown bits.

## Randomness

`nethack_data::rng` ports C's two ISAAC64 streams, the core one and the display one.
An observer set on `GameRng` is told of every core draw (its bound, its
result and the call site) and of the game's phases (`GamePhase`: a new game
begins, the dungeons are laid out, a level is made), in the order they
happen. The verification library's `rng_trace` records them as the RNG
trace in the C oracle's format, with the phases as the oracle's marks. The
comparisons check that trace draw by draw, so a change in the order of
anything random shows at once ([ADR 0001](adr/0001-porting-strategy.md)).

## Lua

Level scripts, `nhcore.lua` and `quest.lua` run unchanged in the pinned Lua
5.5.1, linked statically (`vendor/lua` built into `target/lua-5.5.1`, `just lua`).
`lua.rs` wraps the C API with C's sandbox limits; `lua/des.rs`,
`lua/selection.rs`, `lua/obj.rs` and the `nh.*` functions in `lua.rs` are the
callbacks that scripts call, ported line by line from C. Callbacks reach the
game through a pointer kept with the Lua state, and follow the rules for
Lua's `longjmp` errors set out in `lua.rs` and
[unsafe-audit.md](unsafe-audit.md). States that C keeps between levels
are kept too ([ADR 0008](adr/0008-kept-lua-states.md)).

## Windows and the terminal

The game talks to the player only through the `WindowPort` trait
(`interface/window.rs`), as C does through `windowprocs`. Input calls block
and return the key ([ADR 0011](adr/0011-blocking-input.md)). There are two
ports:

- `HeadlessWindowPort` (`interface/window.rs`) records every call as a window
  event and takes its keys from a queue. The drivers and tests use it; the
  comparisons check its events against the C shim oracle's.
- `TerminalWindowPort` (the crate `crates/nethack-tty`) is
  C's tty port on the terminal library C links, ncurses
  ([ADR 0010](adr/0010-terminal-library.md)):
  the message line and `--More--`, menus, the status lines and the map. It
  writes the same bytes as C's tty port (`just compare-tty --bytes`).

A port cannot call the game, so what it wants drawn again it leaves as a
`Redraw` request that the game picks up (`Game::redraw_for_port()`).

### ncurses and the curses interface

The port links ncurses but has no curses interface. The two are different
things:

- **NetHack's curses interface** (C's `win/curses`) is another window port,
  beside tty, X11 and Qt, with its own layout of windows, borders and side
  panels. It draws with the window functions of a curses library (`newwin()`,
  `wrefresh()`, ...). It is out of scope
  ([ADR 0005](adr/0005-platform-lanes.md)).
- **ncurses** is a library with those window functions, and beneath them the
  *termcap* functions, which look up the control codes of the terminal that
  `$TERM` names: how it moves the cursor, clears the screen or sets a color.

The tty port decides itself what goes where on the screen, in C as here, and
needs only the codes. So `crates/nethack-tty/src/capabilities.rs`, the one module
that calls ncurses, uses seven termcap-level functions and no window function:
`tgetent()`, `tgetflag()`, `tgetnum()` and `tgetstr()` read what the terminal
can do, `tgoto()` and `tparm()` fill in a code's parameters, and `tputs()`
sends it. [ADR 0010](adr/0010-terminal-library.md) says why the port links the
library that C links instead of doing this in Rust.

## Files

Saved games, level files, bones and score files have C's formats
([ADR 0009](adr/0009-save-codec.md)). `persistence/save_layout.rs` describes
each saved C struct once, field by field with C's offsets and padding, and the
same description writes and reads it (`persistence/save_structs.rs`);
`persistence/save.rs` and `persistence/restore.rs` walk the game in C's order.
A damaged file gives a `SaveError`, which ends the game as C's `error()` does,
never another panic; the fuzz targets check that. `program/playground.rs`
keeps the files in a directory or, for tests, in memory, and compresses them
with the lane's program as C does.

## Hooks

`Game` has a few hooks, in `Game::interface`, general interfaces of the game
that the program and the drivers each fill in: `Interface::input_hook`,
called each time the game is about to read a key (the program refreshes the
clock there; the replay driver ends the run when its script is used up),
`Interface::end_hook` at the end of a game (the program exits there), and
`Interface::saved_file_hook`, called
with the description of a save or bones file once it is written (which
bytes carry meaning; the replay driver keeps the last one for the save
comparisons). The RNG has an observer (`GameRng::set_observer`), through
which the verification library's `rng_trace` records the RNG trace; only the
drivers and the oracle's tests set one. A program that sets a game up
itself, without a command line, builds it with `startup::StartupOptions`
(a seed, the player's name, role and options, a fixed clock): the library's
own tests, the benchmarks, and the verification library's `oracle_startup`,
which adds the shim oracle's command line, defaults and fixed clock, and
the supplies that the `replay` and `explore` drivers give the hero from
their input hooks. `crates/nethack-fuzzing`, a verification package as [ADR 0013](adr/0013-separate-compatibility-verification.md) asks, holds the fuzz targets' entry points, the regression inputs' replay and `fuzz_seeds`, which makes the fuzzers' first inputs.

## Bugs kept from C

The port keeps C's gameplay bugs, because a fix would make it differ from C.
Each is listed in [upstream-bugs.md](upstream-bugs.md) as `UB-NNN`, and the
Rust code that reproduces one says so with that id.

## Verification and compatibility

- **C Oracle** — The pinned C implementation used as the behavioral reference
  for differential verification.
- **RNG Trace (`rng_trace::RngDraw`)** — The ordered record of gameplay RNG bounds and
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

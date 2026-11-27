# NetHack 5.0 upstream architecture overview

## Scope and provenance

This document describes the upstream C codebase that `nethack-rs` intends to
port. It is an architecture reference, not a porting plan.

- Repository: <https://github.com/NetHack/NetHack>
- Primary baseline: `NetHack-5.0.0_Release`, commit
  [`16ff59115315917b93185d026aeefea06db9b0f4`](https://github.com/NetHack/NetHack/tree/16ff59115315917b93185d026aeefea06db9b0f4)
- Version at that commit: **stable 5.0.0** (`README`,
  `include/patchlevel.h`, `doc/fixes5-0-0.txt`)
- Later snapshot used only for comparison: `NetHack-5.0` branch at
  [`508f2d18b141900ec938c405c8e23ed7f79a8f87`](https://github.com/NetHack/NetHack/tree/508f2d18b141900ec938c405c8e23ed7f79a8f87),
  which identifies itself as 5.0.1 work-in-progress

Unless otherwise stated, paths below are relative to the upstream repository,
not to `nethack-rs`. The emphasis is on the shared engine, Unix startup, the
window-port boundary, Lua integration, persistence, and data flow. Individual
legacy operating-system ports and `outdated/` are not analyzed in depth.

At the 5.0.0 baseline the shared engine has approximately 250,000 lines
across 130 C files in `src/`, another 31,000 lines in top-level headers, and
131 Lua files in `dat/`. These are rough size indicators, not measurements of
porting effort.

## 1. Architectural summary

NetHack is a single-process, synchronous, turn-based C99 program. Its main
parts are:

1. A platform entry point and system adapters (`sys/`).
2. A large shared game engine (`src/` and `include/`).
3. One or more selectable user-interface implementations (`win/`).
4. An embedded Lua runtime and Lua-facing engine API (`submodules/lua`,
   `src/nhlua.c`, `src/nhlobj.c`, `src/nhlsel.c`).
5. Runtime data, especially dungeon and special-level Lua scripts (`dat/`).
6. Persistence for saved games, visited levels, bones, scores, and logs.
7. Host/target build utilities and platform makefiles (`util/`, `sys/`).

The code is **not organized as a clean layered library**. Gameplay modules
call one another directly and share a substantial amount of mutable global
state. The strongest explicit boundaries are:

- `struct window_procs`: the UI callback table in `include/winprocs.h`;
- the C functions exposed to Lua in `src/nhlua.c` and related modules;
- the typed `Sfo_*`/`Sfi_*` save-file functions and their backend tables;
- platform entry points and OS abstraction files under `sys/`.

A simplified process view is:

```text
sys/<platform> entry point
        |
        v
early initialization, options, UI selection, data-file initialization
        |
        +--------------------+
        |                    |
        v                    v
restore saved game       create new game
        |                    |
        +---------+----------+
                  v
          perpetual moveloop
                  |
      +-----------+------------+
      |                        |
      v                        v
hero command/action      world and monster processing
      |                        |
      +-----------+------------+
                  v
      vision, map, messages, status
                  |
                  v
       active window_procs port
```

The actual loop is energy- and event-driven, not a simple alternation of one
hero turn and one monster turn.

## 2. Repository map

| Path | Responsibility |
| --- | --- |
| `src/` | Platform-independent engine: game loop, commands, rules, dungeon generation, monsters, objects, display, Lua bindings, and persistence. |
| `include/` | Shared data structures, constants, static-table definitions, macros, configuration, and the large `extern.h` prototype surface. |
| `sys/` | Operating-system entry points, platform services, build configuration, and some platform-specific UI code. `sys/unix/` is the main Unix reference. |
| `win/` | Window-port implementations and shared UI support: `tty`, `curses`, `X11`, `Qt`, `win32`, `chain`, and `shim`, plus tiles. |
| `dat/` | Runtime game data: `dungeon.lua`, special levels, quest levels, core Lua, themed rooms, help, rumors, and text databases. |
| `submodules/lua` | Lua source as a git submodule at `6e22fedb74cf0c9b6656e9fce8b7331db847c605`, which is Lua 5.4.8. Build systems can instead fetch a configured Lua release under `lib/`; `include/nhlua.h` is generated. |
| `util/` | Build and maintenance tools: `makedefs`, `dlb`, `recover`, save-file conversion/inspection tools, and tile utilities. |
| `doc/` | Player and technical documentation, notably `window.txt`, `lua.adoc`, `dlb.txt`, options, and release fixes. |
| `sound/` | Sound backends and encoded sound assets. Core dispatch is in `src/sounds.c` with `include/sndprocs.h`. |
| `test/` | Lua test scripts intended primarily for interactive wizard-mode loading, not a comprehensive automated regression suite. |
| `DEVEL/` | Contributor and repository-maintenance documentation and hooks. |
| `outdated/` | Historical ports and data that should not be treated as current architecture. |
| `submodules/` | External source dependencies used by builds, including Lua and curses variants. |

## 3. Process startup and game initialization

### 3.1 Platform startup

For Unix, `sys/unix/unixmain.c:main()` is the reference entry point. Its major
steps are:

1. `early_init()` in `src/allmain.c` initializes program state, global engine
   state, static object/monster tables, system state, and runtime information.
2. Select a window port with `choose_windows(DEFAULT_WINDOW_SYS)`.
3. Process early command-line arguments and initialize options.
4. Establish player identity, play mode, signal handling, and game locks.
5. Initialize the selected window port.
6. Initialize DLB data-file access and vision.
7. Attempt to restore an existing saved game.
8. Otherwise perform player selection and call `newgame()`.
9. Enter `moveloop(resuming)`, which does not return during normal play.

Other platform entry points perform equivalent work with platform-specific
variations. `sys/libnh/libnhmain.c` duplicates much of this startup for the
library/WASM variant rather than expressing startup as a small reusable library
API.

### 3.2 New-game construction

`src/allmain.c:newgame()` is the main construction sequence. Important ordering
includes:

1. Initialize per-game IDs, monster vital statistics, and object appearance
   randomization (`init_objects()`).
2. Select and initialize role data (`role_init()`).
3. Load and place the dungeon topology (`init_dungeons()`).
4. Initialize artifacts and remaining hero state.
5. Create the persistent per-game Lua state (`l_nhcore_init()`).
6. Generate the initial level (`mklev()`), place the hero, and create the
   starting pet.
7. Initialize inventory attributes, skills, discoveries, and display.
8. Optionally process wizard equipment and introductory text.
9. Mark the game saveable and issue the welcome callbacks/messages.

Initialization order can affect RNG consumption and gameplay behavior; it is
part of the compatibility surface.

## 4. State and data model

### 4.1 Global state organization

`include/decl.h` and `src/decl.c` centralize much of the engine's state.
Important categories are:

- `struct you u`: hero position, statistics, health, energy, attributes,
  skills, events, conduct, and current condition (`include/you.h`).
- `gy.youmonst`: the hero represented through the monster model, especially
  while polymorphed.
- `flags`: persistent options and selected game settings (`include/flag.h`).
- `iflags`: process-local and transient options/flags.
- `ga` through `gz`: alphabetically grouped `instance_globals_*` structures for
  engine state that is not persisted.
- `svb`, `svc`, and similar prefixes: grouped saved state. For example,
  `svc.context` holds ongoing actions and `svl.level` holds the current level.
- `program_state`: process lifecycle states such as saving, restoring, and
  whether the move loop is active.
- Equipment pointers (`uwep`, `uarm`, and others), inventory, dungeon globals,
  window IDs, and many subsystem-specific lists remain directly accessible.

The `g*`/`sv*` grouping in 5.0 makes persistence intent clearer, but it does
not provide encapsulation: modules still read and mutate this state directly.
Compatibility macros such as `levl`, `fobj`, and `fmon` alias fields inside
saved global structures.

### 4.2 Current level

`include/rm.h` defines `dlevel_t`, the active level. It contains:

- `locations[COLNO][ROWNO]`: terrain and remembered presentation;
- per-coordinate object and monster pointers;
- global floor-object, buried-object, and monster chains;
- damage and bones information;
- level flags.

`COLNO` is 80 and `ROWNO` is 21 in `include/global.h`.

Each `struct rm` separates:

- `typ`: what is actually at the location;
- `glyph`: what the hero currently thinks is there;
- visibility, lighting, room, and terrain-specific flag data.

Several bitfields are overloaded by terrain type through macros such as
`doormask`, `altarmask`, and `wall_info`. Terrain numeric values, flag layouts,
and iteration order therefore matter beyond in-memory representation.

Only one level is active in memory in the usual gameplay path. Other visited
levels are persisted to level files and restored when needed.

### 4.3 Objects

`include/obj.h` defines `struct obj`. Objects use intrusive linked structures:

- `nobj` for a containing or ownership chain;
- `nexthere` for a stack at a map coordinate;
- `cobj` for container contents;
- `ocontainer`/`ocarry` for ownership;
- equipment and global-list references elsewhere in the engine.

`where` identifies the object's current location category, such as floor,
inventory, monster inventory, container, migrating, buried, or shop bill.
Stable `o_id` values are used to reconnect references during save/restore.
Optional `oextra` data holds names, attached monsters, and other extensions.

Static object definitions originate in `include/objects.h`. `src/objects.c`
includes that table multiple times with different macros to construct both
object-class and description arrays. Runtime appearance randomization is in
`src/o_init.c`; construction and list management are primarily in
`src/mkobj.c`; naming and inventory behavior are in `src/objnam.c` and
`src/invent.c`.

### 4.4 Monsters

`include/monst.h` defines `struct monst`, including:

- stable `m_id`, species index, current `permonst` data, and position;
- movement points, health, alignment, tameness, strategy, and status bitfields;
- inventory and wielded weapon;
- optional `mextra` for role-specific data such as shopkeepers, priests,
  guards, pets, and bones monsters.

The active-level `fmon` chain and per-coordinate monster index refer to these
same objects. Dead monsters can remain in lists until deferred cleanup.

Static species definitions are in `include/monsters.h`, expanded by
`src/monst.c`. Generation is in `src/makemon.c`; shared lifecycle logic is in
`src/mon.c`; predicates are in `src/mondata.c`; AI and movement are primarily
in `src/monmove.c`, `src/dogmove.c`, and `src/muse.c`.

### 4.5 Dungeon topology

`include/dungeon.h` distinguishes:

- `d_level { dnum, dlevel }`: a logical level identifier;
- `dungeon`: a branch of the world, its depth, and its size;
- `s_level`: a specially placed or scripted level;
- `branch`: a stair or portal connection between dungeons;
- ledger numbering: a flattened, persistent identifier for level files.

`src/dungeon.c` reads `dat/dungeon.lua`, assigns randomized level placement,
constructs branches, and caches important level locations. This happens before
ordinary level generation.

### 4.6 Action context, timers, and regions

`include/context.h` contains saved multi-turn action state: eating, digging,
engraving, reading, taking equipment off, travel, warning, and other ongoing
activity. This is why a save can occur with an action partly complete.

`src/timeout.c` manages timed events, while `src/light.c` and `src/region.c`
manage light sources and temporary regions. They have both global and
per-level scope and are serialized explicitly. They are not simply derived
from the terrain grid on every turn.

## 5. Turn processing and command dispatch

### 5.1 Move loop

`src/allmain.c:moveloop()` repeatedly calls `moveloop_core()`.
The important timing concepts are:

- `u.umovement`: hero movement points;
- each monster's `movement` points;
- `NORMAL_SPEED`: the usual action cost;
- `svm.moves`: the global turn counter;
- `svc.context.move`: whether the preceding hero action consumed time.

When an action consumed time, the loop may process monster actions, add
movement points, advance `moves`, and run once-per-turn effects before the next
hero input. Speed and encumbrance change movement-point allocation. A hero or
monster can consequently act more than once relative to the other.

Once-per-turn processing includes, among many other things:

- Lua turn callbacks;
- timed events and regions;
- regeneration and hunger;
- attribute exercise and spell aging;
- traps, storms, bubbles, and special level effects;
- occasional random monster generation.

Multi-turn occupations, running, travel, and repeated commands are coordinated
through `go.occupation`, `gm.multi`, command queues, and context flags. Commands
that do not consume time must not accidentally trigger world advancement.

### 5.2 Input and commands

The main path is:

```text
window-port nhgetch()/input
       |
       v
src/cmd.c:parse() and command queues
       |
       v
key bindings -> ext_func_tab command entry
       |
       v
src/cmd.c:rhack()
       |
       +--> command function, or domove() for movement
       |
       +--> ECMD_TIME determines whether game time advances
```

`include/func_tab.h` and `src/cmd.c` define extended-command metadata and
function pointers. Bindings support movement modes, prefixes, repeat, extended
commands, mouse actions, and configurable keys. `src/hack.c:domove()` handles
hero movement and the interactions it triggers.

### 5.3 Monster processing

`src/mon.c:movemon()` iterates living monsters and delegates their actions.
`src/monmove.c:dochug()` broadly performs:

1. pre-movement status and strategy adjustments;
2. special actions, item use, and target assessment;
3. movement or other tactical action;
4. standard attacks and post-action effects.

Combat is split by participants and direction, notably `src/uhitm.c`,
`src/mhitu.c`, `src/mhitm.c`, `src/mthrowu.c`, `src/dothrow.c`, `src/zap.c`,
and `src/mcastu.c`. These modules also directly update inventory, terrain,
messages, timers, and global state.

## 6. Dungeon and level generation

`src/mklev.c:mklev()` first attempts to load a bones level. If none is used,
`makelevel()` selects a generation path:

- a named special level;
- a dungeon prototype or fill script;
- a quest filler;
- maze generation;
- an ordinary room-and-corridor level.

Ordinary generation uses `src/mkroom.c`, `src/mkmaze.c`, and helpers to create
rooms, corridors, stairs, branches, special rooms, objects, traps, and monsters.
`level_finalize_topology()` performs final digging bounds, mineral placement,
room topology, and wall-state work.

`src/sp_lev.c:load_special()` executes a special-level Lua script and then
performs post-processing such as door/room linking, accessibility checks,
wallification, random flips, and feature counting.

Generation is therefore a mixture of C algorithms and Lua construction APIs,
not a data-only loading step. Scripts call back into a live, mutable level
being built by C.

## 7. Lua architecture

Lua is a required part of current NetHack 5.0 gameplay, not an optional modding
add-on. The 5.0.0 submodule and default Unix build settings select **Lua
5.4.8**. The sandbox's version check also recognizes Lua 5.5.0, but 5.4.8 is
the pinned compatibility baseline used for this document. The later WIP
snapshot instead vendors Lua 5.5.1 and must not be substituted accidentally.

### 7.1 Lua states

`src/nhlua.c:nhl_init()` creates sandboxed states with memory and instruction
limits. The engine uses:

- a private temporary state to load `dat/dungeon.lua`;
- temporary states for special-level scripts;
- a persistent per-game `gl.luacore` state loaded from `dat/nhcore.lua`.

The persistent state stores Lua variables and callback registrations.
`dat/nhcore.lua` serializes `nh_lua_variables`; `save_luadata()` includes that
representation in the saved game and restores it later.

### 7.2 Native API surface

The main Lua-facing modules are:

| Module | Role |
| --- | --- |
| `src/nhlua.c` | State lifecycle, sandboxing, `nh` core functions, game-state access, callbacks, messages, configuration, timers, and save data. |
| `src/nhlobj.c` | Lua object references and object properties. |
| `src/nhlsel.c` | Map/area selection API used by level scripts. |
| `src/selvar.c` | Selection variables and supporting operations. |
| `src/sp_lev.c` | `des` level-construction functions and script post-processing. |
| `src/dungeon.c` | Lua dungeon-description parser and topology construction. |
| `src/questpgr.c` | Quest text and formatting support. |

`dat/nhlib.lua`, `dat/nhcore.lua`, `dat/quest.lua`, role quest files, themed
rooms, and special levels sit on top of these APIs. `doc/lua.adoc` documents
much of the public Lua interface.

Lua callbacks can invoke engine operations and, in some cases, advance turns
or request input. The boundary is consequently bidirectional and potentially
reentrant; it is not a one-way scripting notification hook.

## 8. Display and user interfaces

### 8.1 Window-port boundary

`include/winprocs.h` defines `struct window_procs`, a table of callbacks for:

- lifecycle and player selection;
- window creation, display, and destruction;
- messages, text, menus, and prompts;
- keyboard and positional input;
- map glyph output;
- status fields and inventory updates;
- terminal capabilities and preferences.

`src/windows.c:choose_windows()` selects a port. Macros route core calls
through the active table, while `src/windows.c` also supplies shared wrappers
and default implementations. `doc/window.txt` is the authoritative interface
guide.

The four principal window types are message, map, menu, and text. Message,
map, and inventory windows have persistent well-known IDs; other windows are
created as needed.

### 8.2 Rendering path

The high-level path is:

```text
actual level/entity state
       |
       v
vision and knowledge (vision.c, light.c, display.c)
       |
       v
glyph selection (display.c, glyphs.c, drawing.c, symbols.c)
       |
       v
print_glyph(), putstr(), status_update(), menus
       |
       v
active window port (tty/curses/X11/Qt/...)
```

This separation allows ASCII and tiled frontends to share game rules. It also
means display state is not identical to world state: hallucination,
remembered terrain, visibility, monster appearances, and symbol customization
all affect glyphs.

`src/pline.c` handles game messages; `src/botl.c` computes status fields;
`src/pager.c` handles longer information displays.

### 8.3 Available UI support

- `win/tty/`: traditional terminal UI and terminal capability handling.
- `win/curses/`: curses UI.
- `win/X11/`, `win/Qt/`, `win/win32/`: graphical interfaces.
- `win/share/`: shared tile formats, readers, and tile utilities.
- `win/chain/`: composable window-port processors, including call tracing.
- `win/shim/`: callback-based fake port for library/WASM embedding.
- `sys/libnh/`: alternate library entry point and a small shim example.

The shim example is sparse and should be validated before being adopted as a
test API, but the underlying window-port table is a useful observation and
automation boundary.

## 9. Persistence and external files

### 9.1 Save and restore

`src/save.c` and `src/restore.c` coordinate persistence. During play, the
active level and other visited levels can exist as separate level files.
A full save writes:

- version and player metadata;
- current level and global game state;
- other visited level data;
- hero, options, inventory, monsters, objects, dungeon, quest, artifacts,
  timers, lights, message history, game log, and Lua variables.

Pointer relationships are converted through stable object/monster IDs and
explicit fixups rather than by serializing useful memory addresses.

### 9.2 Save backend abstraction

`include/savefile.h`, `src/sfbase.c`, `src/sfstruct.c`, and `include/sfprocs.h`
provide typed `Sfo_*` (output) and `Sfi_*` (input) operations.

Two relevant mechanisms are:

- historical struct-level output, which writes C structures largely as their
  in-memory representation;
- field-level operations used for portable conversion/export support.

`util/sfctool.c`, `util/sfexpasc.c`, and `util/sftags.c` support conversion and
inspection. `util/recover.c` reconstructs playable saves from interrupted-game
level data.

Historical save compatibility is sensitive to version/feature checks, C scalar
sizes, structure layout, bitfields, and platform conventions. A Rust structure
with equivalent fields is not automatically a compatible save format. At the
5.0.0 baseline, `VERSION_COMPATIBILITY` is commented out in
`include/patchlevel.h`; later branch behavior must not be used to infer which
other release files 5.0.0 accepts.

### 9.3 Data files and DLB

`src/dlb.c` presents a stdio-like interface over NetHack's Data Librarian
archives, with fallback to ordinary files. `util/dlb_main.c` builds archives,
usually `dat/nhdat`. DLB can be disabled, in which case the playground contains
the required files directly.

`src/files.c` handles paths, locks, level/save/bones files, compression, and
related filesystem behavior. Configuration is split among command-line
handling, `src/options.c`, `src/cfgfiles.c`, system configuration, and user
configuration files.

### 9.4 Other persistent behavior

- `src/bones.c`: saves and loads levels containing previous characters'
  remains.
- `src/topten.c`: score records and score display.
- `src/end.c`: death/escape/quit processing and disclosure.
- `src/pline.c`, `src/report.c`, and file helpers: game logs, live logging,
  crash/dump reporting, and related external behavior.

These formats and side effects are part of drop-in compatibility, not merely
implementation details around the core game.

## 10. Static content and build pipeline

### 10.1 Static content

Large rule databases are compiled into the program:

- `include/objects.h`: object classes and descriptions;
- `include/monsters.h`: species, attacks, generation, resistances, and flags;
- `include/artilist.h`: artifacts;
- `src/role.c`: roles, races, genders, alignments, and quest metadata;
- `include/defsym.h`, `include/sym.h`, and drawing modules: display symbols.

Other content remains runtime data under `dat/`, especially all dungeon and
special-level Lua. The game therefore cannot be reduced to a standalone engine
binary with no installed or embedded runtime assets.

### 10.2 Unix build flow

The documented Unix flow is:

1. Run `sys/unix/setup.sh` with a hints file such as `hints/linux.500` or
   `hints/macOS.500` to configure makefiles and headers.
2. Run `make fetch-lua` (also documented as `make fetch-Lua`) to obtain the
   configured Lua source, unless using an already initialized Lua submodule.
3. Build host/target utilities, including `makedefs` and `dlb`, and the Lua
   library; generate `include/nhlua.h` for the selected Lua headers.
4. Compile shared C sources, a system entry point, and selected window ports.
5. Generate derived runtime text data with `makedefs`.
6. Optionally package runtime data into `nhdat` with `dlb`.
7. Link and install the executable and playground data.

`Porting` and `sys/unix/NewInstall.unx` describe this process. The makefiles
also contain host-versus-target distinctions for cross-compilation.

Compared with older NetHack versions, 5.0 no longer requires build-time yacc /
lex level and dungeon compilers or build-time quest-text conversion. Those
formats are Lua processed by the running game. Some old generated headers,
such as `onames.h` and `pm.h`, remain only as optional/obsolete build targets.

## 11. Core source tour by responsibility

This table is a reading map, not a strict module dependency graph.

| Area | Main files |
| --- | --- |
| Lifecycle and globals | `src/allmain.c`, `src/earlyarg.c`, `src/decl.c`, `src/sys.c`, `sys/unix/unixmain.c` |
| Common utilities | `src/hacklib.c`, `src/strutil.c`, `src/alloc.c`, `src/utf8map.c` |
| Random numbers | `src/rnd.c`, `src/isaac64.c`, `include/isaac64.h`; `USE_ISAAC64` selects the bundled cross-platform RNG |
| Commands and movement | `src/cmd.c`, `include/func_tab.h`, `src/hack.c`, `src/getpos.c`; running and travel logic are primarily in `src/cmd.c` and `src/hack.c` |
| Ordinary actions | `src/do.c`, `src/do_name.c`, `src/do_wear.c`, `src/apply.c`, `src/pickup.c`, `src/invent.c`, `src/wield.c`, `src/worn.c` |
| Objects | `include/objects.h`, `include/obj.h`, `src/objects.c`, `src/o_init.c`, `src/mkobj.c`, `src/objnam.c` |
| Monsters and pets | `include/monsters.h`, `include/monst.h`, `src/monst.c`, `src/makemon.c`, `src/mon.c`, `src/monmove.c`, `src/dog.c`, `src/dogmove.c` |
| Combat and magic | `src/uhitm.c`, `src/mhitu.c`, `src/mhitm.c`, `src/dothrow.c`, `src/mthrowu.c`, `src/zap.c`, `src/mcastu.c`, `src/spell.c`, `src/read.c`, `src/potion.c` |
| Dungeon topology | `src/dungeon.c`, `src/stairs.c`, `src/teleport.c`, `include/dungeon.h`, `dat/dungeon.lua` |
| Level generation | `src/mklev.c`, `src/mkmaze.c`, `src/mkroom.c`, `src/extralev.c`, `src/sp_lev.c`, `src/rect.c` |
| Specialized rules | `src/shk.c`, `src/quest.c`, `src/priest.c`, `src/vault.c`, `src/steed.c`, `src/trap.c`, `src/region.c` |
| Vision and display | `src/vision.c`, `src/light.c`, `src/display.c`, `src/glyphs.c`, `src/drawing.c`, `src/symbols.c`, `src/botl.c`, `src/pline.c` |
| UI dispatch | `include/winprocs.h`, `include/wintype.h`, `src/windows.c`, `doc/window.txt` |
| Lua | `src/nhlua.c`, `src/nhlobj.c`, `src/nhlsel.c`, `src/selvar.c`, `dat/nhcore.lua`, `dat/nhlib.lua`, `doc/lua.adoc` |
| Save and restore | `src/save.c`, `src/restore.c`, `src/sfbase.c`, `src/sfstruct.c`, `src/files.c`, `include/savefile.h`, `include/sfprocs.h` |
| Bones, scores, ending | `src/bones.c`, `src/topten.c`, `src/end.c`, `src/rip.c`, `util/recover.c` |
| Options and configuration | `src/options.c`, `src/cfgfiles.c`, `src/earlyarg.c`, `include/config.h`, `include/flag.h` |

## 12. Testing and observability in upstream

Upstream provides several useful mechanisms, but not a comprehensive automated
behavioral oracle:

- `azure-pipelines.yml` defines a multi-platform compilation matrix covering
  Linux, macOS, Windows, documentation, and an MS-DOS cross-build. This is
  build coverage, not a behavioral regression suite.
- `test/*.lua` exercises Lua, level, object, shop, movement, and wishing
  behavior through wizard-mode `#wizloadlua` (`test/README.md`).
- Wizard mode, sanity-check flags, and the debug fuzzer provide additional
  exercise paths.
- `win/chain/wc_trace.c` can log nested window-port calls.
- `win/shim/` and `sys/libnh/` expose UI callbacks to an embedding program.
- Save-file utilities provide conversion and inspection support.

These are good foundations for differential testing, but deterministic input,
RNG/environment control, output normalization, and a corpus of scenarios must
still be built around them.

## 13. Compatibility-critical characteristics for a Rust port

The following are architectural observations with direct porting consequences:

1. **Pin the baseline and build configuration.** Use the stable 5.0.0 tag and
   its Lua 5.4.8 submodule for the initial port. Later branch snapshots change
   Lua packaging and the expected API as well as gameplay and persistence
   details. Gameplay, data files, and save fixtures must come from the same
   baseline.
2. **Preserve evaluation and iteration order.** RNG consumption, linked-list
   order, monster order, level-finalization order, and message side effects
   can change observable behavior.
3. **Treat global state as the initial model.** A safer `GameState` owner is
   desirable, but an early broad redesign into independent subsystems would
   obscure correspondence with C and make parity failures harder to locate.
4. **Keep IDs and reference fixups explicit.** Objects and monsters participate
   in multiple lists and cross-references. Rust ownership should preserve
   stable `o_id`/`m_id` identity rather than encode every reference as an
   owning smart pointer.
5. **Use a window-port trait with equivalent semantics.** A headless/capturing
   implementation can support differential tests while tty remains the first
   user-facing implementation.
6. **Preserve the Lua runtime contract.** Existing scripts and their native
   API, sandbox behavior, callback order, object references, and saved Lua
   variables are part of the game. The exact Lua version must follow the
   selected baseline.
7. **Design persistence deliberately.** Save/bones compatibility cannot be
   recovered reliably from Rust struct serialization after the fact. Historical
   struct layout and version/feature checks need explicit codecs and fixtures.
8. **Match arithmetic and RNG exactly.** `src/rnd.c` and `src/isaac64.c`
   provide a cross-platform core RNG and a separate display RNG. Dice helpers,
   signed integer behavior, and the sequence of calls all matter.
9. **Do not “clean up” text or command behavior during porting.** Exact
   messages, pluralization, prompt choices, command timing, and configuration
   parsing are user-visible compatibility requirements.
10. **Separate real terrain from presentation.** `rm.typ`, remembered glyphs,
    vision, hallucination, and symbol mapping must not collapse into a single
    map-cell display value.
11. **Account for reentrancy and deferred work.** Lua callbacks, occupations,
    level changes, delayed object/monster cleanup, and UI calls can occur inside
    larger operations. A simple request/response engine API is insufficient.
12. **Define the compatibility matrix.** “Drop-in replacement” needs explicit
    answers for operating system, tty/curses/graphical UI, command-line and
    config behavior, saves, bones, scores/logs, data installation, and optional
    build features.

### Project platform scope

The initial port deliberately supports and tests only:

- **macOS**, natively on the development host;
- **Linux**, through a pinned Docker container or an `sbx` snapshot;
- **Windows only through WSL**, using the Linux target.

Native Windows support is out of scope. WSL testing does not exercise native
Windows APIs, Windows window ports, or native-Windows save variants. Upstream
platform code for native Windows, MS-DOS, Amiga, Atari, VMS, classic Mac, and
similar targets need not be ported for this project.

The macOS and Linux lanes should each build matching C reference and Rust
binaries and run the same differential scenarios. Docker/sbx configuration is
part of the compatibility baseline and must be pinned along with CPU
architecture and feature flags. Save/bones fixtures and binary-layout-sensitive
behavior require per-platform validation rather than assuming that success on
one Unix-like host proves compatibility on the other.

## 14. Comparison with the later 5.0.1-WIP snapshot

The reviewed 5.0.1-WIP snapshot retains the same overall subsystem
architecture described here: startup, global state organization, the move
loop, command dispatch, dungeon generation, window ports, Lua states, and
save backends are structurally similar. The comparison was architectural, not
an exhaustive review of post-release gameplay fixes.

Relevant differences that must not leak into the 5.0.0 baseline include:

- Lua changes from the 5.4.8 submodule to vendored Lua 5.5.1 under `nhlua/`;
- Unix hints change from `.500` to `.501`, and the explicit Lua-fetch workflow
  changes along with vendoring;
- the later tree adds `src/revision.c` and `include/revision.h`, additional
  platform/UI files, and `.github/workflows/build.yml`;
- numerous post-release gameplay, state, and save/restore fixes change details
  even where the high-level control flow remains the same;
- the later `include/patchlevel.h` enables `VERSION_COMPATIBILITY` for 5.0.0,
  whereas that macro is commented out in the 5.0.0 source itself.

These differences reinforce the need to keep source, Lua, configuration,
oracles, and persistence fixtures pinned to the same commit.

## 15. Recommended upstream reading order

For detailed porting work, a productive source order is:

1. `README`, `Porting`, and `Files` for distribution and build structure.
2. `sys/unix/unixmain.c` and `src/allmain.c` for lifecycle and turn processing.
3. `include/global.h`, `include/decl.h`, `include/you.h`, `include/rm.h`,
   `include/obj.h`, `include/monst.h`, and `include/context.h` for state.
4. `src/cmd.c` and `src/hack.c` for input and actions; `src/mon.c` and
   `src/monmove.c` for the other side of turn processing.
5. `src/dungeon.c`, `src/mklev.c`, `src/sp_lev.c`, and representative files in
   `dat/` for world construction.
6. `include/winprocs.h`, `doc/window.txt`, `src/windows.c`, and `win/tty/` for
   the UI contract.
7. `src/nhlua.c`, `src/nhlobj.c`, `src/nhlsel.c`, and `doc/lua.adoc` for Lua.
8. `src/save.c`, `src/restore.c`, `src/sfbase.c`, `src/sfstruct.c`, and
   `src/files.c` for persistence.
9. The specific action/rule modules being ported, using `include/extern.h` to
   locate their cross-module dependencies.

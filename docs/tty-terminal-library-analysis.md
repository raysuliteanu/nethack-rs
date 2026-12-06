# Terminal library analysis for the tty window port

Research date: 2026-12-05. Scope: candidate Rust crates (or the lack of them)
for the Phase 11 `win/tty` port (see [porting-plan.md](porting-plan.md), Phase
11 item 4) and for the pending **ADR 0010: terminal library**. This is raw
material for that ADR, not the decision itself.

Compatibility context: [ADR 0005](adr/0005-platform-lanes.md) keeps the
"tty byte stream" surface "Later"; the window-port call trace is the required
surface today. The plan notes that "byte-for-byte output later favours using
the same terminfo database as C".

## What the C code actually does

`win/tty` is **not** a curses client. From the pinned 5.0.0 tree:

- `win/tty/termcap.c` (1604 lines) drives the **legacy termcap API**:
  `tgetent(tptr, term)`, `tgetstr`, `tgetnum`, `tputs`, `tgoto` (via
  `#define Tgetstr(key)`), and resolves capabilities by 2-letter termcap
  names (`cm`, `cl`, `ce`, `ti`/`te`, `so`/`se`, `md`/`mr`/`mb`/`mh`,
  `us`/`ue`, `me`, `vi`/`ve`, `AF`/`Sf` colors, `ks`/`ke` keypad).
- The Unix binary links **libncursesw** (confirmed on the macOS arm64
  reference build: `/opt/homebrew/opt/ncurses/lib/libncursesw.6.dylib`).
  ncurses provides those termcap-compatible symbols.
- `sys/share/unixtty.c` sets raw mode with raw POSIX **termios** calls
  (`tcgetattr`/`tcsetattr`, `TIOCGWINSZ` via `sys/ioctl.h`, `VKILL`/`VERASE`
  etc.), independent of the terminal capability layer.
- There is an `ANSI_DEFAULT` non-`TERMLIB` path in `termcap.c`, but the
  reference build uses `TERMLIB`, so that path is not a shortcut.
- Total tty port size: ~8k lines of C (`wintty.c` 5322, `termcap.c` 1604,
  `topl.c` 730, `getline.c` 330).

So the real choice is: **bind the same library C binds**, or **reimplement
terminfo handling in Rust**, or **bypass terminfo with fixed sequences**.

## Candidates

### 1. FFI to the system ncurses (what C does)

| Crate | Version / status | Notes |
|-------|------------------|-------|
| direct `libc`/`nix` FFI | — | Declare `tgetent`, `tgetstr`, `tputs`, `tgoto`, `PC`, `ospeed` directly. Same library, same terminfo DB, same `tputs` padding and `tgoto` expansion as C. Smallest possible `unsafe` surface; you own the declarations. |
| `ncurses` (jeaye, ncurses-rs) | 6.0.1, Jul 2024; **archived upstream** | Thin wrapper over the *curses window API*, not the termcap calls NetHack uses. Would drop to raw symbols anyway. "Uncomfortable middle ground between C and Rust" per its own README. |
| `ncurses-sys` | used by ncurses-rs | Raw bindings only if you want them pre-generated. |
| `curses-sys` (meh) | 6.0.0-2, 2015, effectively unmaintained | Raw FFI including globals (`stdscr`, `ttytype`, …). Stale. |
| `pancurses` | 0.17.0, Sep 2021 | Safe-ish abstraction over ncurses (unix) / pdcurses (Windows). Value is porting curses code; NetHack isn't curses code. Stale. |
| `ncurses-native` | 0.1.5, Jun 2026, ~144 downloads | Clean-room, dependency-free, `#![forbid(unsafe_code)]`, aims at byte parity with ncurses 6.4, but admitted against one terminal (`TERM=xterm`), single build, pre-1.0, zero dependents. Interesting, not dependable. |

**Byte-for-byte tty output (Phase 12 item 4) is only trivially satisfied by
this bucket.** Calling the same `tputs`/`tgoto` in the same libncursesw that
the C binary calls removes an entire class of divergence: padding delays,
parameter expansion, the termcap↔terminfo name mapping, and
`TI`/`TE` enter/exit-keypad and ca-mode behavior.

### 2. Pure Rust, terminfo-driven

| Crate | Version / status | Notes |
|-------|------------------|-------|
| `terminfo` (meh/wez) | 0.9.0, May 2024, 18.5M downloads, **WTFPL** | Parser for the *compiled terminfo database* with typed getters — reads the same DB the C build reads. You would still reimplement the emit path: termcap-name lookup, parameterized-capability expansion (`tgoto` semantics: `%i`, `%+`, `%d`), `tputs` padding, and the specific sequence invariants in `termcap.c` (e.g. `nullstr` handling, `nh_CM`). That reimplementation is exactly the surface byte-parity testing will probe. |
| `termwiz` (wezterm) | 0.23.3, active | Built on `terminfo`. Its model is `Surface` + cell-diffing with its own sequence-selection logic — a different output engine than NetHack's "compute cursor motion, emit it". A rewrite, not a port; byte-parity would be a fight. |

This bucket can in principle read the same terminfo entries as C, so it is
the only pure-Rust route that doesn't hardcode sequences — but it moves the
risk into code you write and must verify, and adds the WTFPL terminfo crate
as a dependency.

### 3. Pure Rust, fixed sequences (no terminfo)

| Crate | Version / status | Notes |
|-------|------------------|-------|
| `crossterm` | current, actively maintained | Most popular. Emits hardcoded VT/ANSI sequences; never consults terminfo. Cannot reproduce per-`TERM` behavior. |
| `termion` | low maintenance | Unix-only, hardcoded sequences. |
| `ratatui`, `cursive` | active | Full TUI frameworks with their own widget/render models — wrong abstraction for porting `wintty.c` message-line/`--More--`/status-line logic. ratatui sits on crossterm/termion/termwiz anyway. |

This bucket contradicts the "same terminfo database as C" hint in the plan
and cannot meet the eventual byte-stream surface. Listed for completeness.

### 4. Supporting crates (needed under any option)

`libc`, `nix`, or `rustix` for termios (`tcgetattr`/`tcsetattr`,
`TIOCGWINSZ`) and `signal-hook` for SIGWINCH/SIGTSTP/SIGCONT — mirrors
`sys/share/unixtty.c` directly. Also needed: `SIGWINCH` handling for the
resize path in `topl.c`/`wintty.c`.

## Comparison against the decision criteria

| Option | Byte-parity with C later | Window-port-trace fidelity today | Effort/risk |
|--------|--------------------------|-----------------------------------|-------------|
| libc/nix FFI to ncurses | **Exact** (same code path) | Exact (call-for-call port of `termcap.c`) | Lowest; small `unsafe` FFI, system dep on ncurses (already true for the C build) |
| `terminfo` crate + own emitter | Achievable, must be re-verified capability by capability | Good if the emit path is faithful | Medium-high; reimplements tputs/tgoto/expansion |
| `termwiz` | Unlikely without fighting its model | Poor fit | High |
| crossterm / termion | No | Fine for trace-only, wrong for later | Low but wrong target |
| curses-shaped wrappers (pancurses, ncurses-rs) | Same as bucket 1 underneath, via wrong API | Awkward | Low value added over direct FFI |

## Observations for the ADR

- The C code's dependency is *ncurses as a termcap provider*, plus POSIX
  termios. "Link ncurses as C does" and "libc FFI" are the same decision, not
  two different ones.
- The playground already requires system ncurses for the C reference build,
  so a system dependency is not a new deployment burden for the lane.
- A thin internal `term` module (≈ the ~25 operations `termcap.c` performs:
  init, capability fetch, cursor move, clear-EoL/screen, attributes,
  keypad mode, standout) isolates whichever backend wins behind one seam;
  the porting work above it (message line, `--More--`, menus, status) does
  not depend on the choice.
- ADR 0005's "tty byte stream is Later" means the decision can be made on
  trace fidelity + maintenance risk now, with byte-parity as a constraint to
  preserve, not necessarily to prove immediately. Choosing fixed-sequence
  output now would silently foreclose the byte-stream surface later.
- License note if the `terminfo` crate is chosen: WTFPL.

## Option: write the needed terminfo subset from scratch in Rust

The C tty code uses only ncurses' termcap emulation, and only a fixed
subset of it, so a purpose-built Rust replacement is small.

### Exact surface used by `termcap.c`

- **About 40 capabilities**, looked up by termcap name: `ae AF as bc bs cd
  ce cl cm co Co eA ho Ic ke ks le li mb md me mh mr nd os pc se Sf sg so
  te ti ue ul up us ve vi vs xd ZH ZR`.
- **Five functions**: `tgetent`, `tgetstr`/`tgetnum`/`tgetflag`, `tgoto`
  (cursor movement), `tputs` (output with padding, through `xputs`), and
  `tparm` (colours from `AF`/`Sf` in `init_hilite`, and `Ic` for colour
  init).

### Pieces to write

| Piece | Work | Rough Rust lines |
|-------|------|-----------------:|
| Terminfo database lookup | Search order `$TERMINFO`, `~/.terminfo`, `$TERMINFO_DIRS`, then the compiled-in default. Linux names the subdirectory by first letter (`x/xterm`); macOS uses hex (`78/xterm`). | ~100 |
| Compiled terminfo parser | Legacy format (magic `0432`) and the 32-bit format (`01036`), with the boolean, number and string tables and the string table offsets. The extended-names section is probably not needed, since these are all standard capabilities. | ~250 |
| Termcap-to-terminfo name table | For example `cm`→`cup`, `AF`→`setaf`, `ZH`→`sitm`, `xd`→`cud1`. The obsolete termcap capabilities (`bs`, `bc`, `pc`, `sg`/`ug`) are the tricky part: ncurses derives some of them, so copy its rules exactly. | ~100 |
| `tparm` interpreter | The terminfo `%` language: a stack machine with `%p`, `%d`, `%c`, `%{n}`, `%'c'`, arithmetic and logic, `%?%t%e%;` and `%i`. It's fully specified in terminfo(5), and xterm-256color's `setaf` exercises the conditionals. | ~250 |
| `tgoto` | ncurses' version swaps the arguments (`tgoto(cm, col, row)` becomes `tparm(cup, row, col)`). | ~20 |
| `tputs` | Remove or apply `$<n>` padding using `ospeed`, `pad_char` and `xon_xoff`, the way ncurses does. | ~80 |
| termios | Needed under every option (port of `unixtty.c`), not part of this layer. | — |

That's roughly **700–1000 lines of Rust plus tests**, likely one to two
focused weeks. It's small next to `wintty.c`/`topl.c`/`getline.c` (~6.4k
lines of C), which has to be ported whichever option is chosen.

### Why it's tractable

**It's easy to test against the real thing.** These functions are pure:
(terminal name, capability, parameters) in, bytes out. An oracle can call
the real libncursesw and the Rust version on the same inputs and compare,
for every entry in the lane's terminfo database (the `ncurses-native` crate
claims it did this for 2,563 entries). That fits the project's existing
C-oracle approach and could confirm byte-for-byte parity of this layer long
before Phase 12.

### Where it can go wrong

1. **Which database C actually reads.** The macOS reference binary links
   Homebrew's `libncursesw`. Its compiled-in default terminfo directory is
   probably Homebrew's own, not `/usr/share/terminfo`, and the entries in
   the two can differ. The Rust version must find the same directory per
   lane, or parity fails silently. (Unverified; check before relying on it.)
2. **Obsolete termcap capabilities.** `bs`, `bc`, `pc` and `sg` aren't
   stored directly in terminfo. ncurses computes them, and NetHack branches
   on them in `termcap.c` (for example backspace versus `BC`).
3. **Padding.** ncurses only sends `$<n>` padding under certain baud-rate
   and `xon_xoff` conditions. That's invisible to the window-port trace but
   matters for byte parity.
4. **The no-entry path.** When `tgetent` fails, the C code prints an error.
   The Rust version must fail in the same cases.
5. **Wide output.** The C build links `ncursesw`, but for this termcap
   subset that doesn't change capability output. UTF-8 output goes through
   NetHack's own code.

### Trade-off against plain FFI

Calling libncursesw directly gives parity for free, with about 50 lines of
`unsafe` code and a system dependency the C build already has. Writing it
from scratch removes the dependency and the `unsafe`, at the cost of about
1k lines plus an oracle to maintain. The oracle is what makes the
from-scratch option safe, and building it would also be the test bench for
Phase 12's byte-stream work.

A reasonable order: FFI first, then the Rust version behind the same
internal `term` interface, switched over only once the oracle passes on
every lane.

## Long-term direction and where the seam belongs

The maintainer's stated direction: first a faithful drop-in replacement for
C (no architectural improvements that would make compatibility hard to
verify), then, once the port is proven, refactoring the Rust code to be
"better" without C baggage, possibly with a no-compat build or runtime flag.
That reframes the terminal library question as one about seam placement.

### The future UI probably won't sit on terminfo

A post-compat UI would likely not want termcap-style output (capability
strings, `tputs`, hand-computed cursor motion). It would more likely keep a
cell grid and diff it, using `crossterm`/`ratatui`, or `termwiz` for
terminfo awareness. So both a hand-written terminfo subset and FFI to
ncurses are **compat-only code**: they serve the drop-in phase and neither
carries into the "better" version.

- **FFI to ncurses**: cheapest way to parity; throwaway once compat is gone,
  or permanent but tiny if a compat mode is kept.
- **Own subset**: worth it only to keep the compat mode pure Rust with no
  system dependency, or for the oracle bench Phase 12 needs anyway.

Either way it should not drive the long-term architecture.

### The window-port interface is the natural fork point

`windowprocs` is already the required compatibility surface (the
window-port call trace), and C selects a port at runtime via the
`windowtype` option. A plan that uses that:

1. **Now**: port `tty` faithfully behind a Rust `WindowPort` trait that
   mirrors `windowprocs`, keeping the terminal calls inside the tty port
   behind a small internal `term` module.
2. **Later**: add a new window port (for example `windowtype:modern`) built
   on ratatui or crossterm, with tty kept as the compat UI. This is a
   runtime flag NetHack users already understand, with no `cfg` scattered
   through the code, and the trace oracle still checks that game logic
   drives the window port the same way.
3. **Then**: change the `WindowPort` trait itself (richer events,
   structured status and menus instead of string calls) — the first real
   break from C, done after the new port proves out.

For display, a no-compat mode is mostly just another window port: cheap,
and no risk to verification.

### Gameplay compat is the hard part

A no-compat flag for **game logic** is different. RNG call order, the save
format and C-shaped data structures run through everything. A runtime flag
there means two behaviours in every refactored function, and the oracle can
say nothing about the no-compat path. Options:

- **Branch or major version** (simplest): tag the verified drop-in release,
  then refactor freely on the next major version. The oracle stays useful
  only until the first intentional divergence, so record that point.
- **Narrow compat seams**: keep compat only at specific boundaries (save
  codec, RNG stream, `record`/`xlogfile`) as swappable components, for
  example a C-format save codec next to a native one (see
  [rust-only-save-format-analysis.md](rust-only-save-format-analysis.md)).
- **Avoid** a global `--no-compat` switch that changes game rules: the cost
  of two games with the verification of neither.

### Implications for ADR 0010 and the plan

- Choose the terminal backend for the compat phase only, and state in the
  ADR that the future UI is expected to be a separate window port, not a
  replacement backend under tty.
- Make the `WindowPort` trait plus `windowtype` selection an explicit
  decision; it costs nothing now and keeps the future open.
- Defer the gameplay-compat strategy (branch vs seams) to a later ADR after
  the drop-in release; deciding now would be speculative.

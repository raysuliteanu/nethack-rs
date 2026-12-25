# Feasibility of a WebAssembly build

Research date: 2026-12-24. Scope: what it would take to play the port in a
browser as WebAssembly. This is raw material for a proof of concept, not a
plan or a decision. It comes from reading the code and the ADRs; nothing was
built, so every statement about a toolchain is from its documentation and
not from a trial.

Goal and constraints, as the maintainer set them:

- The tty stays the only interface. A WebAssembly build is a novelty ("play
  it in a browser and say it is WASM"), not a supported platform lane.
- A WebAssembly build may differ from upstream C. None of the surfaces of
  [ADR 0005](adr/0005-platform-lanes.md) or
  [ADR 0014](adr/0014-tty-byte-stream.md) applies to it.
- A proof of concept is enough. Someone else may fork it and take it
  further.

## Summary

It is feasible, and keeping the tty as the only interface makes it easier:
the WebAssembly build is the tty window port, writing its escape sequences
to a terminal emulator in the page ([xterm.js](https://xtermjs.org)). No new
window port is needed.

The recommended route is the Rust target `wasm32-unknown-emscripten`, with
the game running in a Web Worker. A playable proof of concept is roughly one
to two weeks of work, most of it in the build and in three places: Lua, the
terminal capabilities, and blocking input.

## What the port depends on

| Dependency | Where | In a browser |
|------------|-------|--------------|
| C Lua 5.5.1, a static library ([ADR 0015](adr/0015-game-data-files.md)) | `src/lua.rs`, `build.rs`, `scripts/build-lua.sh` | Must be compiled to WebAssembly with a C toolchain; needs a libc and `setjmp`/`longjmp` |
| ncurses, for the termcap calls ([ADR 0010](adr/0010-terminal-library.md)) | `crates/nethack-tty/src/capabilities.rs` | Cross-build it, or replace the module with a fixed table |
| termios, `ioctl`, `fcntl`, `read`/`write` on the terminal | `crates/nethack-tty/src/modes.rs` (32 `libc::` uses) | Mostly stubbed by Emscripten; input needs its own path |
| Users, groups, setuid, signals, `getpwuid` | `src/program/unix.rs` (27 uses), `src/program/playground.rs` | Stub or compile out |
| POSIX regular expressions (`regcomp`) | `crates/nethack-data/src/support/regular_expression.rs` | Emscripten's libc has them |
| The platform's `qsort()` ([ADR 0007](adr/0007-libc-qsort-order.md)) | `crates/nethack-data/src/support/c_qsort.rs` | Emscripten's libc has one, with its own order of ties |
| `localtime_r` | `crates/nethack-data/src/support/calendar.rs` | Emscripten's libc has it |
| Files: `nhdat`, `sysconf`, saves, bones, `record`, `xlogfile`, locks | `src/program/`, `src/persistence/` | A virtual filesystem, kept in the browser's storage |
| Ending the process when a game ends ([ADR 0011](adr/0011-blocking-input.md)) | `src/program/command_line.rs`, the `end_hook` | One WebAssembly instance for each game |
| Panic unwinding (`catch_unwind`) | `src/lua.rs`, `src/program/command_line.rs`, `src/persistence/restore.rs` | The Emscripten target supports unwinding |

The crates the port uses (`bitflags`, `thiserror`, `libc`) pose no problem.
The calls to the operating system are few: about 90 `libc::` call sites in 7
files, out of roughly 239,000 lines, and nearly all of them in the three
files named above. Saved files are not a concern either: the save codec lays
out C's structures with explicit sizes and offsets
(`src/persistence/save_layout.rs`), so a 32-bit target does not change them.
`c_long` appears in four files, which should be looked at, since C's `long`
is 32 bits on `wasm32`.

## Choosing a target

| Target | Verdict |
|--------|---------|
| `wasm32-unknown-emscripten` | Recommended. Emscripten brings a libc (with `qsort`, `regcomp`, `localtime_r`, stubs for termios, users and signals), `setjmp`/`longjmp` for Lua, a virtual filesystem with a backend on IndexedDB, and `emcc` to compile Lua. |
| `wasm32-wasip1` (WASI) | Harder. No termios or signals; `setjmp`/`longjmp` needs the WebAssembly exception-handling support of a recent WASI SDK; a browser needs a WASI shim written in JavaScript. It would also run outside a browser (wasmtime), which is of no use here. |
| `wasm32-unknown-unknown` (with wasm-bindgen) | Not viable while Lua is C: there is no libc. It would need a Lua interpreter written in Rust, which is a different project. |

## The work

### 1. Build

`build.rs` expects a native `liblua.a`, links `ncurses`, `m` and (on Linux)
`dl`, and runs `brew`. It needs a branch for the target that links only what
exists there. `scripts/build-lua.sh` needs a variant that builds Lua with
`emcc` and without `LUA_USE_DLOPEN`. The pinned Rust toolchain needs the
target added (`rust-toolchain.toml`), and the Emscripten SDK needs to be
installed, through `mise` by the repository's convention.

This is where the unknowns are, so a proof of concept should start here:
get the binary to link, then get it to run under Node before touching a
browser.

### 2. Terminal capabilities

`capabilities.rs` calls ncurses for `tgetent()`, `tgetstr()`, `tgoto()`,
`tparm()` and `tputs()`. Two ways:

- Cross-build ncurses with Emscripten, with the `xterm-256color` entry
  compiled in. It keeps the bytes that the native build writes, at the cost
  of a second C library to build.
- Give the module a second implementation with a fixed table for
  `xterm-256color`. ADR 0010 foresees replacing the module's contents, and
  the rest of the port only sees the module's own type.

For a proof of concept that need not match C, the fixed table is less work.
xterm.js acts as an `xterm-256color` terminal, the one type that ADR 0014
fixes, so the native byte stream is what it expects.

### 3. Blocking input

This is the one real design problem. The game asks for a key deep inside
its code and waits ([ADR 0011](adr/0011-blocking-input.md)); a browser's
main thread cannot wait. Three ways, none of which changes game code:

- **A Web Worker that blocks (recommended).** The game runs in a worker.
  The page writes keys into a `SharedArrayBuffer`, and the worker's read
  waits on it with `Atomics.wait`. ADR 0011 holds as it is. The page must be
  served with the cross-origin isolation headers (`Cross-Origin-Opener-Policy`
  and `Cross-Origin-Embedder-Policy`); hosts that cannot set headers, such
  as GitHub Pages, need a service worker that adds them.
- **Asyncify.** Emscripten rewrites the compiled code so that it can unwind
  and resume its stack at a read. No worker or headers are needed, but the
  binary grows and slows, and with a program this large the cost is unknown.
- **JSPI** (JavaScript Promise Integration). The engine suspends the stack
  itself. It is cheaper than Asyncify, but which browsers ship it needs
  checking at the time.

In the terminal port, only the read of a key and the two sleeps
(`crates/nethack-tty/src/lib.rs`, `src/persistence/score_file.rs`) need the new
path. Output is a write of bytes, which the worker posts to the page.

### 4. Files

Emscripten's in-memory filesystem can be loaded with the playground
(`nhdat`, `sysconf`, `license`, `symbols`, empty `record` and `xlogfile`)
when the module starts. Mounting the playground's `save` directory and the
bones on IndexedDB keeps them between visits. That backend writes only when
asked, so something must ask after each save: the `saved_file_hook` of
`Interface` is called at the right moments.

### 5. The process

The game ends by ending the process. Under Emscripten that ends the module,
and the page starts a new instance for a new game. This fits ADR 0011
without change.

### 6. Unix features to stub or compile out

- Users and groups (`getuid`, `getpwuid`, `setuid` and the rest): Emscripten
  returns fixed values; the playground's permission checks may need to be
  skipped.
- Signals: no interrupt, suspend or hangup. A change of the terminal's size
  would come as a message from xterm.js in place of `SIGWINCH`.
- Mail, the `O_NOFOLLOW` checks, shell escapes: compile out.

## What a WebAssembly build would not have

- **A save on hangup.** C saves the game on `SIGHUP`. Closing the tab ends
  the worker without warning. The checkpoint files that C writes at each
  level change could be recovered at the next start, if someone wanted that.
- **Agreement with C under a seed.** Emscripten's `qsort()` orders ties its
  own way (ADR 0007), so a seed gives other levels than on the native lanes.
  The game is still a correct NetHack. Nothing can check it against C,
  unless upstream's own WebAssembly build (`win/shim`, see
  [upstream-architecture.md](upstream-architecture.md)) were made into an
  oracle, which is far beyond a proof of concept.
- **Saves shared with C.** Not a goal here. The layout code does not depend
  on the target, but nobody would have compared the files.

## Effort

| Step | Estimate |
|------|----------|
| Link for Emscripten: Lua, `build.rs`, stubs | 2 to 4 days |
| Fixed capability table | 1 to 2 days |
| Worker, input buffer, xterm.js page | 2 to 3 days |
| Playground files and saves in IndexedDB | 1 to 2 days |
| Proof of concept in total | 1 to 2 weeks |
| Polish (resize, mobile keyboards, hosting, recovery after a closed tab) | several more weeks, for whoever wants it |

All the changes can sit behind `cfg(target_os = "emscripten")`, so the
native build and its verification are unaffected.

## The alternative without WebAssembly

[ttyd](https://github.com/tsl0922/ttyd) is a small server that runs a
command-line program and shares its terminal on a web page (it uses
xterm.js too). `ttyd nethack` would put the native binary in a browser
today with no change to the port, as public NetHack servers do over SSH. The
game then runs on the server, one process per visitor, so it needs a host
that runs programs, and it is not WebAssembly, which was the point.

# Unsafe audit

The result of Phase 12, item 6 of the [porting plan](porting-plan.md): every
`unsafe` block in the game crate (`src/`), what it relies on, and which test
runs it under AddressSanitizer. The oracle crates (`crates/nethack-oracle*`)
call the C engine and are test-only; they are not part of the shipped binary
and are not covered here.

Audited at Phase 12 (December 2026). Re-check a module here when its `unsafe`
code changes.

## Where the unsafe code is

The plan expected all of it in the Lua FFI. Most of it is, but the program
also calls the C library and the terminal library directly, as C does:

| Module | What it calls | Why |
| --- | --- | --- |
| `lua.rs`, `lua/des.rs` and `lua/des/*.rs`, `lua/selection.rs`, `lua/obj.rs`, `lua/core_state.rs`, `lua/quest.rs` | Lua 5.5.1 C API | Level scripts, `nhcore.lua` and `quest.lua` run unchanged in the pinned Lua (ADR 0008) |
| `crates/nethack-tty/src/capabilities.rs` | ncurses `tgetent`, `tgetstr`, `tgoto`, `tparm`, `tputs`, `PC`, `ospeed` | The tty port uses C's terminal library (ADR 0010) |
| `crates/nethack-tty/src/modes.rs` | `tcgetattr`, `tcsetattr`, `cfgetospeed`, `ioctl(TIOCGWINSZ)`, `sigaction`, `read` | Terminal modes, window size, signals and input |
| `program/unix.rs` | `getlogin`, `getpwnam`, `getpwuid`, `setuid`, `setgid`, `seteuid`, `setegid`, `access`, `signal`, `kill`, `atexit`, `ioctl(VT_GETMODE)`, `write`, `pre_exec` | `sys/unix`: the player's name, privileges, the shell and the Linux console |
| `support/c_qsort.rs` | `qsort` | Ties sort in the platform's C order (ADR 0007) |
| `support/calendar.rs` | `localtime_r`, `mktime` | The C library's local time, as C's `getlt()` |
| `support/regular_expression.rs` | `regcomp`, `regexec`, `regerror`, `regfree` | POSIX regular expressions for message types and menu colors, as C |
| `persistence/score_file.rs` | `lockf` | C's lock on the score file |
| `program/playground.rs` | `umask`, `getuid` (declared `safe`) | File permissions and the user id |

## What each relies on

- **Lua FFI.** Every native callback gets its game from the state's
  `GameCell` upvalue, which the state owns and which is set while the game is
  borrowed. Stack indices are checked by Lua's own `luaL_check*`. Lua reports
  errors by `longjmp`, so a callback may hold nothing that needs dropping when
  it calls something that can raise. The rules are at "Native callbacks and Lua
  errors" in `lua.rs`. A Rust panic in a callback is caught by `guard()` and
  raised as a Lua error, because a panic must not unwind through Lua's C frames.
- **Terminal library.** Single-threaded. Results that the library keeps in
  static memory (`tgetstr` without an area, `tgoto`, `tparm`) are copied
  before the next call. `PC` and `ospeed` are written only on the game's
  thread, before `tputs` reads them.
- **C library calls.** Each struct passed out is zeroed or fully
  initialized first (`termios`, `winsize`, `tm`, `regex_t`, `sigaction`), and
  each string passed in ends with a NUL. Signal handlers only store to atomics.
  Code between `fork` and `exec` makes only async-signal-safe calls.
- **`c_qsort`.** The comparator is passed to `qsort` through a thread-local
  pointer that lives only while `qsort` runs. A panic in it aborts instead of
  unwinding into C.

## Found and fixed

- `lua.rs`, `guard()`: when it turned a panic into a Lua error, the panic's
  payload was still alive in its frame when Lua longjmped out. It is now
  dropped before the error is raised.
- `lua.rs`, `raise_error()`: callers passed messages that they had built as
  `String`s, which were still owned by their frames when Lua longjmped out. It
  now takes the message by value and drops it before raising
  (`des.level_flags`, `get_table_int_or_random()`, `selection` with bad
  arguments).
- `lua/selection.rs`, `selection_two_coords()`: copied the selection before
  checking the coordinates, which can raise; it now checks them first.
- `support/c_qsort.rs`: a comparator that itself called `c_qsort` cleared the
  outer sort's comparator, and the outer sort then aborted. Each sort now
  restores the outer comparator when it ends (test `a_sort_inside_a_comparator_keeps_the_outer_one`).
- `program/unix.rs`: as in C, the program ignored a failure of `setgid` or
  `setuid` when it gave up its rights, and then ran the shell or mailer, or
  played on, with the rights of a setuid or setgid game. The port now runs nothing, or
  stops ([UB-101](upstream-bugs.md)).

## What remains, and why it is accepted

- **Leaks when Lua runs out of memory.** Some callbacks hold a `CString`,
  `Vec` or `Selection` while they push a result, and pushing allocates. If the
  push hits the state's 1 MiB limit, Lua longjmps out and the value leaks. The
  same holds for errors that a script provokes in a few large callbacks
  (`des.map`, `des.object` and `des.monster` keep their argument text while
  they check the rest of their table). Leaking is safe Rust, and it happens
  only on an error path.
- **`longjmp` across `guard()`.** Every callback runs its body inside
  `catch_unwind`, and `luaL_check*` longjmps across that frame. RFC 2945 says a
  forced unwind across a frame that is not a "plain old frame" (no pending
  destructors and no `catch_unwind`) is undefined behaviour. `longjmp` on
  macOS and glibc restores registers and runs no unwinder, so nothing in the
  skipped `catch_unwind` frame runs or is observed. Removing the risk means not
  calling raising Lua functions from Rust at all, which would mean rewriting
  the callbacks as `mlua` does. That is not worth it while the callbacks must
  stay line-by-line ports of C's. The ASAN tests run across this path.

## Coverage under ASAN

`just check-asan` runs the library tests under AddressSanitizer. Before this
audit they reached little of the Lua FFI: `cargo llvm-cov --lib` showed 5% of
the lines of `lua/des.rs`, 6% of `lua/selection.rs`, 9% of `lua/obj.rs`, and
none of `lua/core_state.rs` or `lua/quest.rs`. The test
`lua::tests::every_level_script_runs_through_the_callbacks` now builds every
level of a dungeon, runs `nhcore.lua` and shows a quest text, so the same
measure gives 79% of `lua/des.rs`, 66% of `lua/selection.rs`, 64% of
`lua/quest.rs`, 40% of `lua/obj.rs`, 21% of `lua/core_state.rs` and 78% of
`lua.rs`. The `lua` fuzz target (`just fuzz lua`, Phase 12 item 1) runs
hostile scripts through the same callbacks under ASAN, with LeakSanitizer off
for the leaks above.

| Module | Under `check-asan` |
| --- | --- |
| Lua FFI | Yes, as above |
| `support/c_qsort.rs`, `support/regular_expression.rs` | Yes, by their own tests |
| `crates/nethack-tty/src/capabilities.rs` | Yes: `tgetent` and capability lookup for a fixed `TERM` |
| `support/calendar.rs`, `program/unix.rs`, `persistence/score_file.rs`, `program/playground.rs` | Partly: the calls in the paths that tests take. The rest are single C library calls with stack-owned arguments |
| `crates/nethack-tty/src/modes.rs` | No: it needs a terminal on standard input. `just compare-tty` and `just exchange-tty` run it in the real program, not under ASAN |

`just check-miri` runs the library tests without the Lua ones, since Miri
cannot call C. It checks the safe Rust around the FFI, not the FFI.

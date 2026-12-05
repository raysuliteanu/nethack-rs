# 0011. Input blocks in the window port; running out of input is a `Result`

- Status: proposed
- Date: 2026-12-05
- Deciders: project maintainer
- Supersedes: none

## Context

C asks for input deep inside game code and waits for it: `rhack()` reads a
command with `nh_poskey()`, prompts call `yn_function()` and `getlin()`,
and Lua code can ask too (`nh.getlin()`). The upstream architecture notes
(§13.11) warn that a simple request/response engine cannot express this.
[ADR 0004](0004-game-state-model.md) already puts the window port in the
game (`Box<dyn WindowPort>`), so game code can call it synchronously, as
C does.

What is left is how a game stops when its input runs out. The C oracle
replays a keystroke script and, when the script ends, dumps its traces and
exits the process. The Rust replay driver must instead stop the game
wherever it asked for input, return to the driver and write the same
traces. Phase 5 only reaches the first keystroke, but the choice binds
every input call from Phase 7 on, including those reached through Lua
callbacks, which are `extern "C"` functions behind Lua's `longjmp`-based
error handling.

## Decision

Input calls return a `Result`. A window port that has no more input (the
headless port at the end of its script) returns an error, `InputEnd`, and
every caller propagates it with `?` up to the driver, which treats it as a
normal end of the game. Game code that reads input, and everything that
calls it, returns `Result<_, InputEnd>` (or an error type that wraps it).

Where input is asked for inside a Lua callback, the callback turns
`InputEnd` into a Lua error as it does any other error, and the Rust code
that called into Lua turns that failed call back into `InputEnd`.

## Considered options

### A — `Result` on the input path (chosen)

Pros: the stop is explicit in every signature that can reach input, so the
compiler finds every caller that must handle it; it crosses the Lua
boundary like any other error; no unwinding is involved.
Cons: `Result` and `?` spread up the call chain from every input call,
including through code that only sometimes asks for input.

### B — Unwind to the driver

Pros: input calls stay plain values; little code changes outside the
driver.
Cons: a panic cannot unwind out of the `extern "C"` Lua callbacks (the
process aborts) or through Lua's C frames, so every callback must catch
the unwind, raise a marked Lua error, and every call into Lua must
recognize the marker and resume the unwind. The stop must also be told
apart from real panics ("not ported yet", broken invariants), and any
later `catch_unwind` must not swallow it. A missed marker check is silent.

### C — Invert control (a state machine or coroutine per input)

Pros: the engine never blocks; a caller drives it one key at a time.
Cons: far from C's structure, where input happens mid-function in hundreds
of places; it would be a rewrite of every input site and break the
"order is behaviour" porting rule's line-by-line correspondence.

## Consequences

- Functions on the input path gain `Result` return types as they are
  ported; functions that never reach input are unchanged.
- The state dump and traces for a replay are taken when input is asked
  for, before the error propagates, as the C oracle does, so a game left
  partway through an operation is never inspected afterwards.
- The headless window port reports the end of its script instead of
  returning `None`; an interactive port (Phase 11) never ends input this
  way.
- Verified by the replay comparison (`just replay-compare`), from the
  Phase 5 exit on.

## Links

- [ADR 0004](0004-game-state-model.md): the window port lives in `Game`.
- [upstream-architecture.md §13](../upstream-architecture.md), item 11.
- C: `allmain.c:moveloop_core()`, `cmd.c:rhack()`, `oracle/shim_oracle.c`
  `next_input()`

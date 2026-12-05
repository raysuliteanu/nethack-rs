# 0011. Input blocks in the window port; the replay driver exits at the end of its script

- Status: accepted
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

What is left is how a game stops when its input ends. In interactive play
input only ends on a hangup or end of file, and C then saves the game and
ends the process from where input was asked for (`cmd.c:end_of_input()`).
The C oracle does the same at the end of a keystroke script: its window
port dumps the state, writes its traces and calls `exit()`
(`oracle/shim_oracle.c:next_input()`). The Rust replay driver must stop a
game at the same point and leave the same traces. Input asked for inside a
Lua callback goes through `extern "C"` functions and Lua's
`longjmp`-based error handling, so any way of stopping must cross that
boundary.

## Decision

Input calls return the key, as in C; game code has no error path for
input ending. A window port whose input ends finishes the run itself:

- The replay driver's port (in `src/bin/replay.rs`, not the library) does
  what the C oracle does: at the end of its script it writes the state
  line and the traces, then exits the process.
- An interactive port (Phase 11) handles hangup and end of file as C's
  `end_of_input()` does: save, close the windows, end the process.
- Ports used by in-process tests panic when they run out of input; a test
  that runs out has a bug.

The library itself never ends the process.

## Considered options

### A — Input calls return `Result`; the end of input propagates with `?`

Pros: explicit in every signature that can reach input; crosses the Lua
boundary as an ordinary error; the game can stop and the process go on.
Cons: `Result` spreads up every call chain that can reach input, for a
case that only test drivers need; C has no such path to follow.

### B — Unwind to the driver

Pros: input calls stay plain values.
Cons: a panic cannot unwind out of the `extern "C"` Lua callbacks or
through Lua's C frames, so every callback and every call into Lua needs a
marker protocol to stop and resume the unwind, which must also be told
apart from real panics; a missed check is silent.

### C — Invert control (a state machine or coroutine per input)

Pros: the engine never blocks.
Cons: far from C's structure, where input happens mid-function in hundreds
of places; it would break the line-by-line correspondence the porting
rules rely on.

### D — The port ends the run, as C does (chosen)

Pros: game code matches C, with no error path to forget; the Lua boundary
is never crossed by a stop; the replay driver behaves exactly like the C
oracle; interactive hangup follows C's `end_of_input()`.
Cons: a game cannot be stopped at the end of its input and the process go
on, for example to run several replays in one process. No current tool
needs that: `replay-compare` runs one process per seed, and the in-process
oracle tests call single functions, not whole games.

## Consequences

- `WindowPort` input methods return a key, never "no input".
  `HeadlessWindowPort` panics at the end of its queue; the replay driver
  has its own port that writes the traces and exits.
- The replay's state line and traces are taken when input is asked for,
  as in the C oracle, so nothing inspects a game partway through an
  operation.
- If running many games in one process is ever needed, this decision is
  revisited (option A is the fallback).
- Verified by the replay comparison (`just replay-compare`), from the
  Phase 5 exit on.

## Links

- [ADR 0004](0004-game-state-model.md): the window port lives in `Game`.
- [upstream-architecture.md §13](../upstream-architecture.md), item 11.
- C: `cmd.c:end_of_input()`, `allmain.c:moveloop_core()`, `cmd.c:rhack()`,
  `oracle/shim_oracle.c` `next_input()`

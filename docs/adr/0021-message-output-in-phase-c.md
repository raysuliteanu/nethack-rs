# 0021. Message output keeps taking the game in phase C

- Status: accepted
- Date: 2026-12-24
- Deciders: project maintainer
- Supersedes: none

## Context

Phase C of the [stage 2 plan](../refactoring-plan-stage-2.md) wants
functions to borrow the parts of `Game` they use. Its first step was to
give message output a receiver that is not the whole game, because 939
functions call `print_message()` and so take the game to say what
happened. The plan asked for a spike and this record before that step.

Two things were found (NH-171, NH-174).

- **A message is not only output.** Before the text reaches the window,
  `print_message()` recalculates vision if needed and flushes the screen:
  the status lines are computed from the hero, the map's changed glyphs
  are sent and the cursor is placed. C does the same. The flush reaches
  all 21 fields of `Game`. What the player sees before each message is
  the game as it is at that moment.
- **Messages are not what ties the functions together.** With every call
  to `print_message()` taken out of the call graph, the share of functions
  that reach four or more parts of `Game` falls from 71% to 68%; with all
  output and prompts taken out, to 64%. Making and placing objects and
  monsters, and naming them, hold the rest.

## Decision

- Message output stays a method of `Game` in phase C. No message queue
  and no lending wrapper is added.
- Phase C does what needs no such receiver: the functions that reach one
  group struct become its methods (NH-176), the RNG is passed as
  `&mut GameRng` where that lets a function stop taking the game, and the
  phase ends with the measurement and the list of what still takes the
  game and why.
- A display whose state is pushed when the game changes, so that a
  message needs only the window and that state, is the change that would
  free messages. It is not part of stage 2; it gets a task of its own.

## Considered options

### A. Messages borrowed beside the parts, lending them back to print

A wrapper holds the game with the borrowed parts taken out; each message
call swaps them back in, prints as today, and swaps them out.

- For: order, flushes and `--More--` are exactly today's; the spike
  passed `just check`, 65 of 65 played games and 1,365 of 1,365 feature
  games.
- Against: nothing is decoupled, since the wrapper calls back into the
  whole game; a part not lent back is drawn from a placeholder (a panic
  with the spike's guard); the hero and the RNG, about 11 KB, are swapped
  twice per message.

### B. A queue of message events that the caller drains

- For: plain disjoint borrows, no wrapper.
- Against: the flush happens at the drain, with later state. In the spike
  a healing prayer showed the new hit points before "You feel much
  better" where C shows the old ones, and every sweep still passed, so
  the comparisons do not catch it. At least 369 functions report and then
  change what the flush shows, which is C's usual order.

### C. Push display state as the game changes, then free messages

- For: the only option that removes the dependency.
- Against: it changes when the status lines and the map are computed
  across the game, which is the kind of reordering stage 2 forbids
  wherever it shows; its size is unknown; and by the numbers above it
  would free about 3% of the functions.

### D. Messages keep taking the game (chosen)

- For: no risk to matching C; phase C still delivers the methods that
  are free today; the effort goes to phases that do not depend on it.
- Against: a function that reports still takes `&mut Game`, so most
  rules cannot be tested without a game. Tests in phase G build a game
  with the headless window port, as the spike's tests did.

## Consequences

- Phase C is short. About 30% of the functions end up borrowing less than
  the game, close to today's 29%; the plan's steps C.1c and C.3c are
  cancelled and the exit says so.
  Note of 2026-12-24, after NH-176: the steps cancelled are the ones that
  waited for messages. Functions that print nothing and reach one loose
  field of `Game` (424) or two parts (521) are still phase C's, as NH-184
  and NH-185.
  Second note of 2026-12-24: those two counts came from a list made with a
  stale index. The right ones were 269 and 455; "Phase C as done" in the
  stage 2 plan has what moved.
- Phase D (the tty port and the program as crates) does not need
  messages freed: `interface/terminal` does not name `Game` today. It
  needs the window port's trait and types on the engine's public surface.
- Phase G tests rules through a small game fixture and not through
  borrowed parts.

## Links

- The two spike commits (shape A, a borrowed subsystem; shape B, an event
  queue) were never merged and were discarded on 2026-12-24. What they
  showed is in "Context" and "Considered options" above.
- Measurements: "Where phase C starts" in the stage 2 plan.

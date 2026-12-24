# 0017. The C: markers become a many-to-many index

- Status: accepted
- Date: 2026-12-23
- Deciders: project maintainer
- Supersedes: none

## Context

Every Rust function that ports C carries `/// C: file.c:function()` lines.
`just port-coverage` checks that each names a real function of the pinned
C source and reports how many C functions are covered (4,825 of 5,392);
`just naming-check` rejects markers that name nothing. Until now a marker
meant "this body follows that C function".
[0016](0016-stage-2-frees-structure.md) ends that correspondence: one C
function may be spread over several Rust functions, and several may become
one.

## Decision

- The markers stay, as an index in both directions: a Rust function lists
  every C function it carries part of, and a C function may be named by
  several Rust functions.
- `just port-coverage` keeps its meaning as "every C function is named
  somewhere", and its number must not fall because of a refactoring.
- `just naming-check` keeps checking that every marker names a real C
  function.
- Nothing is dropped. When a function is split, each part that carries C
  behaviour gets the marker; when functions are joined, the result carries
  all their markers.

## Considered options

### A. Keep the markers as a many-to-many index (chosen)

- Pros: a divergence found by the RNG trace can still be traced to the C
  function and from there to every Rust function that carries it; coverage
  stays a number that can be checked.
- Cons: a marker no longer promises that the body reads like the C; a
  split can leave a marker on a part that holds little of the function.

### B. Drop the markers once bodies diverge

- Pros: less to maintain; no marker that half applies.
- Cons: stage 2 makes divergences more likely, and this removes the means
  of tracing them; coverage could no longer be measured.

### C. Move the index out of the code, into a generated table

- Pros: the code is free of C names.
- Cons: a table beside the code goes stale when functions move, which is
  what stage 2 does most.

## Consequences

- A commit that splits or joins functions is checked with
  `just port-coverage`: the total stays the same.
- Reviewers read a marker as "look here for this C function's behaviour",
  not as "compare line by line".

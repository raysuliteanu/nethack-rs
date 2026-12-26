# AGENTS.md

## Naming

The port keeps C's behaviour, not C's names. Name everything for a reader
who knows Rust and NetHack the game but has not read the C source.

- Follow Rust conventions: `snake_case` modules, functions, fields and
  variables; `CamelCase` types; `SCREAMING_CASE` constants.
- Do not copy C names. Choose descriptive names for files, types, fields,
  methods, functions, variables and parameters, and spell words out:
  `monster.rs`, not `monst.rs`; `level_generation.rs`, not `mklev.rs`;
  `hit_points`, not `mhp`; `shopkeeper`, not `shk`.
- Do not repeat the type in its members: `Monster::id`, not
  `Monster::m_id`. Drop C's struct prefixes (`m`, `m_`, `o`, `u`, ...).
- Expand C's type prefixes into words: C `struct edog` is `PetMemory` or
  similar, not `EDog`; C `struct mextra` is `MonsterExtensions`, not
  `MExtra`.
- Names that look related must be related. If two modules or types could
  be confused (an object instance and the object class table, say), name
  each for what it holds.
- Real game vocabulary stays as words (tame, peaceful, bones, mimic,
  shopkeeper); only abbreviations of it are expanded.
- Keep C's names where they are part of an external interface: text the
  player sees, the Lua API that level scripts call, and the C-side types
  of the oracle crates. Item and monster constants (`BOULDER`, `NON_PM`)
  keep their C names; expand cryptic constant prefixes
  (`M_AP_NOTHING` becomes `APPEARANCE_NOTHING`).

Trace every renamed item back to C with a doc comment naming the original:

- modules: `//! C: mklev.c` (one line per C file the module covers);
- types: `/// C: struct monst`;
- fields and constants: `/// C: nmon`;
- functions: `/// C: file.c:function()`, one line per C function it covers,
  so divergences found by the RNG trace can be traced back.
  `just port-coverage` checks that each marker names a real function in
  the pinned C source and reports coverage.

When a doc comment already explains an item, put the `C:` line last. Do not
write `// C:` notes inside functions: code that covers a C function gets that
function's marker in the doc comment of the Rust function it is in.

`just naming-check`, part of `just check`, enforces this: it rejects names
built from C identifiers (`uwep`, `ltyp`, `seenv` instead of `weapon`,
`terrain`, `seen_angles`) and markers that name nothing in the C source. Name
things as you port them, and run it before each commit. Put a word in
`scripts/naming-exceptions.txt` only if it is an ordinary word or a name that
must stay, under the heading with the reason. The check cannot tell whether a
name is misleading, so when a phase ends, review the names it added.

Porting work follows `docs/porting-plan.md` and is tracked in
`docs/porting-checklist.md`. Before starting, pick an open item from the
checklist and read its phase in the plan. Mark it in progress, tick it in the
same commit that completes it, and follow the rules at the top of the
checklist. Do not tick an item whose verification has not passed.

When a commit completes a whole phase (ticks its `N.exit` item), also update
the "Porting status" section of `README.md` and check whether
`docs/porting-plan.md`, especially "Where the port stands", needs updating.
Do this for phases only, not for individual items.

## Refactoring

A refactoring changes how the code is structured, never what the game does:
it must still match C. `docs/refactoring-plan.md` plans the work; these rules
hold for any refactoring, planned there or not.

- Make one kind of change in a commit: a move, a rename, a visibility change
  or a type change. A move changes paths and `mod`/`use` lines only, so its
  diff shows as renames. A commit that splits a file may also make an item
  `pub(super)` where the split parts it from its caller.
- Never change an expected output, a baseline, an oracle patch or a sweep's
  seeds to make a refactoring pass. If a comparison fails, the commit is
  wrong.
- Rename with the IDE (RustRover's `rename_refactoring`), not by search and
  replace, and build afterwards.
- When a path or name changes, change its users with it (the oracle and fuzz
  crates, benches, scripts, docs). Leave no `pub use` at the old path.
- A type that replaces an integer wraps the same integer type, and must hold
  every value C can put there (damaged saves and the bugs kept from C
  included): otherwise use a newtype with constants, not an `enum`. Saved
  layouts do not change; convert at the save codec.
- Commit with the type `refactor`, so that the changelog shows nothing.
- Run `just check` and the sweep nearest the change for each commit, and
  `just verify` on every lane before saying a group of changes is done.

Stage 2 (`docs/refactoring-plan-stage-2.md`) adds, by ADRs 0016 to 0019:

- A function need not follow the body of one C function, and state need
  not sit in one `Game`. The order of effects stays C's wherever it shows:
  RNG draws, messages and display flushes, list order, file bytes.
- When a function is split, each part that carries C behaviour gets the
  `C:` marker; when functions are joined, the result carries all of them.
  `just port-coverage` must not fall.
- No integer width, signedness or fixed capacity changes.

## Panics

Every place where the game's own code can panic shows which of two kinds it
is, and `just panic-check`, part of `just check`, rejects the forms that
show neither (`panic!`, `.unwrap()`, `todo!`, an assert or `unreachable!`
without a message):

- C's own `panic()` is a call of `game_panic()` with C's text. C's
  `impossible()` is `Game::impossible()`, which reports and goes on.
- What cannot happen in the port is an `.expect("...")`, `unreachable!("...")`
  or assert whose message says why it cannot, not what failed.

A value from a save or bones file is neither: the game's code may not panic
on one. Where C's behaviour on the same bytes is undefined, the save codec
refuses the file with a `SaveError` (or the code that uses the value is made
unable to panic); where C calls `impossible()` and goes on, so does the port.
Such a fix is a `fix(save):` commit with a test that fails before it, and is
not an entry of `docs/upstream-bugs.md`.

## Changelog

`just changelog VERSION` writes a release's section of `CHANGELOG.md` with
git-cliff, from the subjects of the `feat`, `fix` and `perf` commits. Use those
types only for what a player can notice, and write their subjects for players;
use another type, or the scope `oracle`, `fuzz`, `test` or `ci`, for the rest.
Known differences from C go in `docs/compatibility.md`.

`scripts/release` makes a release: it sets the version, writes the changelog
section, runs `just check`, pushes, and tags once CI has passed; the `release`
workflow then drafts the GitHub release, to be published by hand. Never run
`scripts/release --release` unless the user asks for a release. Without
`--release` it is a dry run, which is always safe.

## Tracking work

Track new feature work and bug fixes in Tracker, with the `/tracker` skill,
in the project `nethack-rs` (key `NH`). `.tracker.toml` chooses it for
commands run in the repository (and for the Tracker plugin for Neovim); pass
`--project nethack-rs` when running Tracker from anywhere else, where the
default project is another one.

- Before starting, look for a task (`tracker --json next --project
  nethack-rs`, or `tracker find <text> --project nethack-rs`), or add one
  (`tracker add "<title>" --project nethack-rs`), and `tracker start` it. If
  it is already active, someone else may be on it: ask first.
- Name the task (`NH-12`) in the commit message that completes it, and run
  `tracker done` once that commit's verification has passed. Work that turns
  out not to be needed is `tracker cancel`led, not done.
- Something found along the way that is not part of the task gets its own
  task rather than being fixed in passing.

The porting phases stay in `docs/porting-checklist.md`, and bugs in upstream
NetHack in `docs/upstream-bugs.md` (below); Tracker holds the rest.

When the port turns up a bug in upstream NetHack (code, build, data, or docs
that disagree with the code), add it to `docs/upstream-bugs.md` in the same
change, with its location, a reproduction, and how the port handles it. Port
gameplay bugs faithfully; do not fix them in the Rust code. Where Rust code
reproduces one, add a comment there naming its `UB-NNN` ID and saying that
the behaviour is bug-compatible with C. Upstream's `doc/fixes*.txt` files are
the DevTeam's own log: never report a mismatch with one, cite one as evidence
in a report, or suggest changing one.

That document is the only list of upstream bugs: do not make Tracker tasks
for them. When a bug is found, draft its report and ask the user before
filing it upstream: never open a GitHub issue without their approval. Put
the issue's link in its entry once it is filed. A bug that upstream has fixed stays reproduced until the port
moves to a NetHack release with the fix ("Keeping up with upstream" in the
document); never adopt a fix before its release.

Use `just` and a Justfile for convenient target execution particularly for
non-trivial commands. For example, no need to add a `just run` for `cargo run`
but if there were multiple commands to run in addition to `cargo run` then a
`just` command would be warranted.

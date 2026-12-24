# Contributing

This is an unofficial port, not the NetHack DevTeam's, so send everything
here, not upstream.

## What is accepted for now

For now, only **bug reports and bug fixes** are accepted: a fix makes the
port do what C NetHack 5.0.0 does, and passes the compatibility tests. Small
corrections to the documentation count as fixes.

Everything else is on hold: new features, refactoring, and above all changes
that are not compatible with C (a portable save format, say, or new
gameplay). Two reasons:

- **Compatibility comes first.** Nothing that fails the comparisons with C
  will be merged at this stage.
- **The code is still moving.** The first stage of a large refactoring is
  done ([docs/refactoring-plan.md](docs/refactoring-plan.md)): the modules
  are grouped into directories, the verification code is in crates of its
  own, and C's constant families are types. A second stage, which takes the
  game's state apart, is planned. A larger change written against today's
  layout would have to be redone on top of it.

If you have an idea, open an issue to propose it; it will be kept for later.
You are welcome to work on it in a fork, but it will not be merged for now,
and the refactoring may mean reworking it. This section will change once the
second stage is done.

## The compatibility rule

The port must play exactly as C NetHack 5.0.0 does: the same rules, random
numbers, messages, screens and files
([ADR 0002](docs/adr/0002-compatibility-scope.md),
[ADR 0005](docs/adr/0005-platform-lanes.md)). That includes C's own bugs:

- A difference from C 5.0.0 is a bug in the port. Fix it so that the port
  does what C does.
- A bug that C 5.0.0 has too is kept on purpose. It belongs in
  [docs/upstream-bugs.md](docs/upstream-bugs.md), with its location, a
  reproduction and how the port handles it, and the Rust code that
  reproduces it names its `UB-NNN` ID. Report it to the DevTeam as well, if
  that file does not say it is reported.

## Reporting a bug

Use the [bug report form](https://github.com/raysuliteanu/nethack-rs/issues/new/choose).
It asks for the `--version` line, your system, what happened, your options,
any save file, and whether C NetHack 5.0.0 does the same. That last answer
decides whether it is the port's bug or a C bug the port keeps.

## Setting up

[docs/install.md](docs/install.md) lists what building the game needs, and
what working on the port needs on top: the C reference (`just reference`),
the tools of the checks, and what the comparisons with C use.
[docs/oracle-workflow.md](docs/oracle-workflow.md) explains how the port is
compared with C: the in-process C engine the tests link, and the sweeps.

## Before you open a pull request

- **Run `just check`**: formatting, clippy, the tests, the naming check and
  the NetHack notices. A change to how the game behaves must also pass the
  comparisons with C that cover it (`just oracle-test`, or the parts of
  `just verify`). CI runs all of `just verify` on Linux x86-64 and arm64
  for every pull request that changes more than Markdown files; macOS, the
  fuzzers and the soak run nightly.
- **Optionally, run the Linux lane on another machine**:
  `NETHACK_RS_REMOTE_HOST=host just linux-remote verify` sends your working
  copy's commit to a machine of yours and runs the lane there, which gives
  a native x86-64 run from an arm64 computer before you push. It relies on
  the Rex terminal's `rex` command, installed here, and on a Rex server
  running on that machine, with Podman or Docker there; without Rex the script stops
  with an error. Nobody needs it: CI covers both architectures.
- **Add a test** that reproduces the bug.
- **Keep the fix small**: touch only what the bug needs, so that it survives
  the refactoring.
- **Name things for a reader of Rust**, not of C: the "Naming" section of
  [AGENTS.md](AGENTS.md) applies to everyone. Code that covers a C function
  says so with a `C: file.c:function()` line in its doc comment.
- **Keep NetHack's notices**: a file derived from NetHack's source carries
  its notice at the top; `scripts/source-notices.py --fix` writes it.
- **Write commit messages as conventional commits** (`fix: ...`,
  `docs: ...`).

## AI-assisted contributions

The port itself was written with AI coding agents, and contributions made
that way are welcome. Say so in the pull request. They are held to the same
tests and the same comparisons with C as any other.

## License

By contributing, you agree that your contribution is licensed under the
NetHack General Public License, as the rest of the project is
([LICENSE](LICENSE), [LICENSE.nethack](LICENSE.nethack)).

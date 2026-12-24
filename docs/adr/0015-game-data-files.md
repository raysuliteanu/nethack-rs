# 0015. The port keeps C's built data files and writes the archive itself

- Status: accepted
- Date: 2026-12-18
- Deciders: project maintainer
- Supersedes: none
- Note (2026-12-24): with the move to NetHack 5.0.1
  ([ADR 0020](0020-move-to-nethack-5.0.1.md)), `vendor/lua` is Lua 5.5.1
  (tag `v5.5.1`, the release C 5.0.1 carries in `nhlua/lua`), built into
  `target/lua-5.5.1`, and `data/` holds C 5.0.1's files. The Lua 5.4.8 and
  the commit C pinned, below, are those of 5.0.0.

## Context

A player who builds from source should get a working game from `git clone`
and `just install` (porting plan, item 12.10). Until now the install took the
game's data files from the C build of `just reference-build`: the data archive
`nhdat`, `license`, `symbols` and `sysconf`. The build linked the Lua that
`just reference-lua` built from C's submodule.

C makes `nhdat` in two steps. Its `makedefs` turns some sources into data files
(`data`, `oracles`, `rumors`, `engrave`, `epitaph`, `bogusmon`, `options`),
and its `dlb` packs them into the archive with the help texts and Lua scripts
as they are. Two of those files depend on the build: `options` lists what was
compiled in, and `engrave` has a mail message where mail is built in (Linux).
The other members are the same on every lane. NetHack's General Public License
covers all of them. Lua is a separate project, which C pins as a submodule.

## Decision

- Lua 5.4.8 is the port's own git submodule, `vendor/lua`, of the official
  repository at the commit C pins (`6e22fedb`, tag `v5.4.8`).
  `scripts/build-lua.sh` exports it into `target/lua-5.4.8` and builds it there
  with C's flags, and initializes the submodule if a clone lacks it.
- `data/` holds the files of C's build: the members of `nhdat` in
  `data/archive/`, their order in `data/archive.txt`, the two that depend on
  the build in `data/macos/` and `data/linux/`, and `license`, `symbols` and
  C's `sys/unix/sysconf`. The `license` file is NetHack's General Public
  License.
- The `data_archive` program writes `nhdat` from them in C's `dlb` format, byte
  for byte. `scripts/make-sysconf.sh` edits `sysconf` on the player's machine
  as C's `make install` does.
- `just check-data`, part of `just check`, compares all of these with the C
  build of the lane when there is one.

## Considered options

### Check in the built data files, and write the archive (chosen)

- Pros: the files are C's own output, so nothing of `makedefs` needs porting,
  and their text can be reviewed and compared. The check proves that the
  archive is C's byte for byte. Following 5.0.1 means extracting the new
  build's members again.
- Cons: the members are build output, not sources; a change to C's `dat/`
  reaches the port only through a new C build. 1.5 MB of text is in the
  repository.

### Check in each lane's `nhdat` as it is

- Pros: no code; the simplest copy.
- Cons: two binary archives, nearly the same, whose differences cannot be
  reviewed. Each would have to be replaced whole.

### Check in C's `dat/` sources and port `makedefs` and `dlb`

- Pros: the port builds from sources, as C does.
- Cons: `makedefs` is a program of its own (encrypted rumors and engravings,
  the encyclopedia index, the list of build options). It is code to write and
  check that the game never runs, only to make files that C's build already
  makes.

## Consequences

- `just verify-saves`, which builds C for its comparisons, runs
  `just check-data` too, so CI compares `data/` with each Linux lane's C
  build; `just check` alone skips it where there is no C build.
- A clone builds and installs with the Rust toolchain, `just`, a C compiler,
  `make` and ncurses. The `standalone` CI job checks this, with no
  `reference/` tree: it installs, then plays, saves and restores a game.
- `just reference-lua` is now `just lua`; the oracle and the game link the same
  `target/lua-5.4.8/liblua.a`.
- Following 5.0.1 means moving the submodule to its tag, rebuilding C, and
  refreshing `data/` until `just check-data` passes.
- jj, which this repository uses, ignores submodules: `jj commit` records
  `.gitmodules` but not the commit that `vendor/lua` points to, and a moved
  submodule stays at its old commit without a warning. Write the link into
  the commit with git, as the commit that added it did: make a tree with
  `git mktree` holding `160000 commit <sha>` for `vendor/lua`, make a commit
  of it with `git commit-tree`, and rebase onto it with jj. Later jj rebases
  and commits keep the link. Check it with `git ls-tree HEAD vendor/lua`.

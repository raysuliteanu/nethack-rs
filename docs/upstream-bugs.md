# Upstream bugs to report

Bugs found in NetHack 5.0.0 (`16ff591`, see
[compatibility-baseline.md](compatibility-baseline.md)) during the port: code,
build, data, and documentation that disagrees with the code. Each entry should
be enough to file a report without re-investigating.

Upstream's `doc/fixes*.txt` files are not part of this. They are the
DevTeam's own running log, provided "as is" and not revised as the code
changes ([NetHack#1912](https://github.com/NetHack/NetHack/issues/1912)). Never
report a mismatch with one as a bug, cite one as evidence of a bug, or suggest
changing one. Judge the code by its own history instead: what the last release
did, and which commit changed it.

The port reproduces gameplay bugs faithfully, because drop-in compatibility
needs the same behaviour ([ADR 0001](adr/0001-porting-strategy.md)). Each entry
says how the port handles the bug.

Each entry has a permanent ID, `UB-NNN`, numbered in the order found and
never reused. Rust code that reproduces a bug says so in a comment at that
spot, naming the ID, for example:

```rust
// Upstream bug UB-007 (docs/upstream-bugs.md): bug-compatible with C,
// which checks the wrong bound here.
```

`rg UB-007` then finds the entry and every place the port depends on it.

Every entry was checked again in December 2026, against 5.0.0 and against
the head of upstream's `NetHack-5.0` branch (`6f2edd957`, 2026-12-18), where
5.0.1 is being made. An entry that branch fixes says so in an **Upstream**
line; it needs no report. A search of the issues and pull requests of
NetHack/NetHack on GitHub, by each open entry's functions, found none of
them reported.

When the port moved to NetHack 5.0.1 (`08eef34d8`), every entry was checked
against it. An entry that 5.0.1 fixes ends with a line "Fixed in NetHack
5.0.1", saying how, and its bug-compatible code is gone from the port; the
places an entry names are those of 5.0.1 where they moved.

## Keeping up with upstream

The port matches a release of NetHack, not the branch a release is made
from. A bug that upstream has fixed is still a bug in the release the port
matches, and the port still reproduces it, until the port moves to a
release that has the fix.

- **This document** says what each bug is and how the port handles it. It
  is the only list: bugs are not copied into Tracker.
- **The GitHub issue** an entry links (its **Reported** line) says where
  upstream is with it. Whether an issue is open or closed is not recorded
  here; `just upstream-status` (NH-186) asks GitHub. When upstream fixes
  an entry, it gets an **Upstream** line naming the commit, so that the
  next move knows what is coming.
- **Tracker** holds the work: one task for each upstream release the port
  moves to, as NH-143 was for 5.0.1.

When upstream tags a release, the port moves to it as it moved to 5.0.1
([upstream-5.0.1-plan.md](upstream-5.0.1-plan.md),
[ADR 0020](adr/0020-move-to-nethack-5.0.1.md)): every entry is checked
against the release, the fixes are ported, the bug-compatible code that
`rg UB-NNN` finds is removed, and the entry ends with "Fixed in NetHack
X". A fix is never adopted before its release: the port would then match
no released NetHack, and the comparisons with C would fail.

## Open

### UB-004: the RNG functions accept non-positive bounds in a release build

- **Where:** `src/rnd.c`, `rn2()`, `rnl()`, `rnd()` and `d()`; the checks
  are compiled only when `NH_DEVEL_STATUS != NH_STATUS_RELEASED`, and 5.0.0
  and 5.0.1 are released.
- **Bug:** `RND(x)` is `isaac64_next_uint64() % x` with `x` converted to
  64-bit unsigned (in 5.0.1, `rng_mod()` takes that remainder, the same
  way). A negative `x` wraps to a divisor near 2^64, so the result
  is the raw draw truncated to `int`, which can be negative or past `x`.
  `x == 0` divides by zero, which is undefined. In the builds tested, x86-64
  trapped (SIGFPE) and aarch64's `udiv` yielded 0, so the result was again
  the raw draw. `d(n, x)`
  with a negative `n` loops `while (n--)` until signed overflow.
- **Symptom:** a caller that passes a computed bound of zero or less gets a
  wild value or a crash (in the builds tested, a wild value on aarch64 and a
  crash on x86-64), instead of the
  `impossible()` the development build reports.
- **Fix:** keep the checks in release builds.
- **Upstream:** not reported by us: [NetHack#1863](https://github.com/NetHack/NetHack/pull/1863)
  (2026-12-23, by someone else, open on 2026-12-24) describes it and makes
  this fix.
- **Port:** bug-compatible. `GameRng` takes `i32` bounds and computes
  `RND()` the same way, per lane: a zero bound returns the raw draw on
  aarch64 and panics elsewhere, and a negative dice count panics. The Lua
  `nh.rn2` and `nh.random` callbacks cast their bound to `int` and draw as
  C does. The in-process RNG oracle compares negative bounds on every lane
  and zero on aarch64.

### ~~UB-012: health food stores can stock meat corpses~~

Withdrawn: not a bug. `veggy_item()` does let corpses into `shkveg()`'s
list, but `shkveg()` picks by `oc_prob`, and a corpse's is 0 in
`objects.h`, so the pick never lands on one.

### ~~UB-019: the first Baalzebub's lair of a game misses a wall fix-up~~

Withdrawn: not a bug. `decl.c` initializes `gb.bughack` to
`{COLNO, ROWNO, 0, 0}`, the value `baalz_fixup()` resets it to, so the
first fix-up works. The entry came from the in-process oracle, which
zeroed `bughack` for each game to match the port rather than C; the
full-dungeon sweep (Phase 4.6), which runs C's real startup, showed the
fix-up working.

### UB-029: a pyrolisk egg eaten by a monster never explodes

- **Where:** `src/mon.c`, `m_consume_obj()`.
- **Bug:** `if (otmp->otyp == EGG && corpsenm == PM_PYROLISK)` uses the
  local `corpsenm`, which is `NON_PM` for anything but a corpse, so the
  test never succeeds. It also reads `otmp` after `delobj(otmp)`.
- **Reproduction:** let a pet that eats eggs and likes fire eat a pyrolisk
  egg.
- **Symptom:** the egg is eaten without the explosion it gives the hero.
- **Fix:** save the egg's type and species before `delobj()`.
- **Upstream:** fixed on the `NetHack-5.0` branch by `9de45e513` (2026-10-27,
  "Fix: eaten pyrolisk eggs never explode."). No report needed.
- **Port:** bug-compatible: `Game::monster_consumes()`.
- Fixed in NetHack 5.0.1 (`m_consume_obj()` saves `pyroegg` before
  `delobj()`, and `meatobj()` stops after such an egg); the port does the
  same.

### UB-041: gaining a level in another form gives its hit points nothing

- **Where:** `src/exper.c`, `pluslvl()`.
- **Bug:** for a polymorphed hero, `hpinc = monhp_per_lvl(&gy.youmonst)` is
  added to `u.mh`, followed by `setuhpmax(u.mhmax, FALSE)`. That passes the
  old maximum, where `u.mhmax + hpinc` was meant (the next lines do this for
  the hero's own form), and caps `u.mh` at it again.
- **Reproduction:** polymorph, stay at full hit points and gain a level.
- **Symptom:** the form's hit points and their maximum stay as they were.
- **Fix:** `setuhpmax(u.mhmax + hpinc, FALSE)`.
- **Upstream:** fixed on the `NetHack-5.0` branch by `0eb53d9e7` (2026-10-05,
  "Fix: polymorphed max HP not raised by level gain."). No report needed.
- **Port:** bug-compatible: `Game::gain_experience_level()`.
- Fixed in NetHack 5.0.1 (by that commit); the port does the same.

### UB-046: a vault guard who leaves the map is redrawn at <0,0>

- **Where:** `src/vault.c`, `gd_move_cleanup()`, and `src/monmove.c`,
  `postmov()`.
- **Bug:** `gd_move_cleanup()` parks the guard at <0,0> and returns 1, "guard
  moved". `m_move()` then calls `postmov()` with `MMOVE_MOVED`, which tests
  `mon_offmap()` to see whether the monster is still there. A parked guard has
  no `MON_OFFMAP` flag, so `postmov()` goes on, and redraws <0,0>.
- **Reproduction:** let a vault guard disappear while the hero is in the
  guard's corridor or sees the place.
- **Symptom:** "newsym: attempting screen update for <0,0>", "Program in
  disorder!".
- **Fix:** have `postmov()` return when `mtmp->mx` is 0.
- **Upstream:** fixed on the `NetHack-5.0` branch by `c42d35eac` (2026-05-11,
  "avoid newsym(0,0) for vault guard"). No report needed.
- **Port:** bug-compatible: `Game::after_monster_move()`, and
  `Game::update_location()` reports the misuse like C.
- Fixed in NetHack 5.0.1 (`postmov()` calls `newsym()` only when `mtmp->mx`
  is not 0); the port does the same.

### UB-047: the hero's goods in a shop become the shop's when the hero returns

- **Where:** `src/restore.c`, `getlev()` and `find_lev_obj()`;
  `src/mkobj.c`, `place_object()`.
- **Bug:** `place_object()` clears `no_charge` for an object that is not in a
  shop. `getlev()` places the floor objects while no shop has a resident yet
  (`rest_rooms()` clears them, and `set_residency()` comes later), so
  `costly_spot()` is false everywhere and every object loses the mark.
- **Reproduction:** drop something in a shop and decline to sell it, leave the
  level, and come back.
- **Symptom:** the thing, "no charge" before, is for sale.
- **Fix:** set the shopkeepers' residency before `find_lev_obj()`.
- **Upstream:** fixed on the `NetHack-5.0` branch by `055caaffb` (2026-05-31,
  "revisit shop_keeper() readiness"): `getlev()` calls `find_lev_obj()` after
  `set_residency()`. No report needed.
- **Port:** was bug-compatible in `Game::load_saved_level()`.
- Fixed in NetHack 5.0.1 (by that commit: `getlev()` sets
  `level_status.shkready` and calls `find_lev_obj()` after the monster loop,
  which brought UB-115); the port does the same.

### UB-067: throwing at a distant spot from the `#therecmdmenu` menu reads before the direction keys

- **Where:** `src/cmd.c`, `act_on_act()`, `getdir()`.
- **Bug:** `MCMD_THROW_OBJ` queues the whole distance to the spot, not its
  signs. `getdir()` looks it up with `xytodir()`, which answers `DIR_ERR` (-1)
  for anything but a single step, and reads `gc.Cmd.dirchars[-1]`.
- **Reproduction:** `#therecmdmenu`, answer the direction with `_`, pick a spot
  in line with you two or more squares away with `,` and choose "Throw
  something".
- **Symptom:** undefined: the byte depends on the binary. It is usually 0, and
  nothing is thrown; the Linux arm64 build says "Invalid direction key!" first.
- **Fix:** use the signs of `dx` and `dy` for throwing.
- **Upstream:** fixed on the `NetHack-5.0` branch by `6d0aae607` (2026-11-06,
  "Fix #therecmdmenu directional inputs and when used with mouse"): `getdir()`
  takes the signs first. No report needed.
- **Port:** not reproduced, since it is undefined: `Game::get_direction()` gives
  no direction. Oracle patch 0006 made C do so in replays; it went with the
  move of the oracle to 5.0.1, which has the fix, so the port is to throw
  as 5.0.1 does (phase 4 of [upstream-5.0.1-plan.md](upstream-5.0.1-plan.md)).
- Fixed in NetHack 5.0.1 (`getdir()` takes the signs of a queued direction);
  the port does the same.

### UB-068: the help on menu keys says "Exter a target string"

- **Where:** `src/options.c`, `show_menu_controls()`.
- **Bug:** "Exter" should be "Enter".
- **Reproduction:** `?`, then "List menu control keys."
- **Upstream:** fixed on the `NetHack-5.0` branch by `2b331affe` (2026-12-13,
  "typofix"). No report needed.
- **Port:** bug-compatible: `Game::put_menu_controls()`.
- Fixed in NetHack 5.0.1 ("Enter"); the port follows.

### UB-069: turning into something bright and back at once reports a missing light

- **Where:** `src/polyself.c`, `polyself()`, `rehumanize()`.
- **Bug:** `polyself()` adds the light of the new form after `polymon()`
  returns. If `polymon()` already ends the new form, as when an artifact's
  blast kills it, `rehumanize()` removes a light that was never added.
- **Reproduction:** in wizard mode, carry an artifact that blasts the hero's
  new form, such as the Orb of Detection, and `#polyself` into a yellow light.
- **Symptom:** "del_light_source: not found type=2, id=0x..." and "Program in
  disorder!".
- **Fix:** add the light in `polymon()`.
- **Upstream:** fixed on the `NetHack-5.0` branch by `e21c87732` (2026-09-18,
  "polyself: let the form installation own the hero's light source"). No
  report needed.
- **Port:** bug-compatible: `Game::delete_light_source()`. It prints the address
  as 0, and `scripts/compare-replay.sh` does the same to C's.
- Fixed in NetHack 5.0.1 (the new `uasmon_light()` changes the light right
  after `set_uasmon()` in `polyman()` and `polymon()`); the port does the
  same.

### UB-081: restoring a game overwrites the role's name

- **Where:** `src/restore.c`, `get_plname_from_file()`, as `dorecover()` calls
  it.
- **Bug:** it copies `PL_NSIZ_PLUS` bytes, the name with room for role, race,
  gender, alignment and the mode, to `svp.plname`, which has `PL_NSIZ`. The rest
  goes over `svp.pl_character`, which follows it.
- **Reproduction:** save a game, restore it, save again, and look for the role's
  name in the two files.
- **Symptom:** `svp.pl_character` is empty in the second file. Nothing uses it
  by then.
- **Fix:** read into a local buffer and copy the name.
- **Upstream:** fixed on the `NetHack-5.0` branch by `19c85c198` (2026-06-06,
  "Don't overflow svp.plname on restore"). No report needed.
- **Port:** was bug-compatible in `HeroExtras::restore_player_name()`.
- Fixed in NetHack 5.0.1 (by that commit: `get_plname_from_file()` reads into
  a local buffer and copies no more than its caller's buffer holds, and
  `restgamestate()` gives an empty `svp.pl_character` the role's name); the
  port does the same.

### ~~UB-090: files for macOS are looked for on every Unix~~

Withdrawn: not a bug. C looks in `~/Library/Preferences` only under
`#if defined(__APPLE__)`. The port looked there on every system, which was
its own bug; `Game::open_player_config()` now looks there on macOS only.

### UB-091: status highlights of the last fields get mixed up

- **Where:** `src/botl.c`, `initblstats[]`.
- **Bug:** the last four fields are not at the places that their numbers say,
  while most code looks them up by number.
- **Reproduction:** `OPTIONS=hilite_status:weapon/always/red`, then look at the
  list of highlights.
- **Symptom:** the rule is listed for the version.
- **Fix:** put the array in the order of the numbers.
- **Upstream:** fixed on the `NetHack-5.0` branch by `2afa1fcd2` (2026-11-03,
  "fix issue #1680 and pull #1686 - highlight menu"). No report needed.
- **Port:** bug-compatible: `STATUS_FIELDS`.
- Fixed in NetHack 5.0.1 (`initblstats[]` is in the order of the field
  numbers); the port does the same.

### UB-096: changing a key says nothing, or garbage

- **Where:** `src/cmd.c`, `handler_rebind_keys_add()`.
- **Bug:** it adds the command's name to a buffer that it did not clear. And it
  compares the old command with the new one after the binding has changed in
  place, so they are always equal.
- **Reproduction:** change a key's command with the menu of option `bind`.
- **Symptom:** "Changed key" appears only when the key loses its command.
- **Fix:** clear the buffer, and copy the old command first.
- **Upstream:** fixed on the `NetHack-5.0` branch by `6406df649` (2026-12-02,
  "Fix use of freed binding in key rebinding- #1739"). No report needed.
- **Port:** bug-compatible, but with an empty buffer:
  `Game::add_key_binding()`.
- Fixed in NetHack 5.0.1 (by that commit); the port does the same.

### UB-099: generic objects on top of piles have the wrong glyph names

- **Where:** `include/display.h`, `glyph_is_normal_piletop_obj()` and
  `glyph_is_piletop_generic_obj()`, as `src/glyphs.c`, `parse_id()`, uses them.
- **Bug:** the first macro starts the objects of a pile one past the last
  generic object, and the second ends the generic objects one before it. So the
  generic objects on piles are named without `piletop_`, and the last of them
  (`generic_venom`) is no object at all.
- **Reproduction:** `nethack --dumpglyphids`.
- **Symptom:** glyphs 7993 to 8008 have the names of glyphs 3449 to 3464, so a
  `G_` customization reaches only the latter; glyph 8009 has an empty name.
- **Fix:** make both ranges include `GLYPH_OBJ_PILETOP_OFF + FIRST_OBJECT - 1`
  and name the generic piletop glyphs `G_piletop_generic_...`.
- **Upstream:** fixed on the `NetHack-5.0` branch by `87a0bdf26` (2026-05-25,
  "display: fix off-by-one in glyph_is_normal_piletop_obj") and `5f817fe9a`
  (2026-05-28, "glyphs: code-review fixes and parse_id off-by-one"). No report
  needed.
- **Port:** bug-compatible: `glyph_customization::glyph_name()`.
- Fixed in NetHack 5.0.1 (both ranges include the last generic object, and
  `compose_glyph_name()` names the generic piletop glyphs
  `G_piletop_generic_...`); the port does the same.

### UB-103: the saved-games menu misses compressed saves under `VAR_PLAYGROUND`

- **Where:** `src/files.c`, `plname_from_file()`, as `get_saved_games()` calls
  it on Unix.
- **Bug:** it uncompresses and compresses `gs.SAVEF`, a name relative to the
  game's directory, without `fqname(..., SAVEPREFIX, ...)`, but opens it with
  the prefix. When the saved games are in another directory, as with
  `VAR_PLAYGROUND`, it uncompresses nothing, and the compressed file cannot be
  opened.
- **Reproduction:** build with `VAR_PLAYGROUND` and the hints' `COMPRESS`, save
  a game, and start the game without `-u`, so that it offers the saved games.
- **Symptom:** the saved game is not offered.
- **Fix:** NetHack PR 1629 (commit `4a04a897`), which Homebrew applies.
- **Upstream:** fixed on the `NetHack-5.0` branch by `c51286bea` (2026-12-13,
  "no window-port teardown in forked child", GitHub #1628), which uses
  `fqname()` under `VAR_PLAYGROUND`. No report needed.
- **Port:** fixed, as Homebrew's build is: `Game::saved_games()` finds each file
  by its kind's directory, like every other file.
- Fixed in NetHack 5.0.1 (`plname_from_file()` uses `fqname()` under
  `VAR_PLAYGROUND`), as the port already was.

## Reported

Move an entry here with a link to its report once it is filed.

### UB-120: resizing the terminal during character selection quits the game

- **Where:** `win/tty/wintty.c` (5.0.1, `08eef34d8`), `resize_tty()` and
  `tty_nhgetch()`; `sys/unix/unixmain.c`, `main()`; `src/role.c`,
  `genl_player_setup()` and `genl_player_selection()`.
- **Bug:** `main()` opens the game windows (`init_sound_disp_gamewindows()`)
  before `player_selection()`, so the map window is active while the role
  menus are up. When the terminal's size changes, `resize_tty()` sees an
  active map and another active window (the menu), puts "Press a key to
  continue: " on the top line, and `tty_nhgetch()` turns the next key into
  ESC. ESC in a role menu (`select_menu()` returns -1) is the "Quit" choice,
  and `genl_player_selection()` ends the program.
- **Reproduction:** start the game in Rex 1.0.4 for iPad with the on-screen
  keyboard up: that version fits a full-screen program into the pane above
  the keyboard, so the terminal shrinks just after the game has read its
  size. A pane that is still being laid out, or resizing the window by hand,
  does the same. Answer `n` to "Shall I pick ... for you?", and press a key
  at "Press a key to continue:".
- **Symptom:** the game exits without a word instead of showing the role
  menu again.
- **Fix:** have `resize_tty()` redraw an open menu rather than ask for a
  key, or not count the map as active before the game has started; at the
  least, do not let the key that answers "Press a key to continue" stand
  for ESC in a menu.
- **Reported:** 2026-12-31, [NetHack#1941](https://github.com/NetHack/NetHack/issues/1941).
- **Port:** fixed, as a known difference
  ([compatibility.md](compatibility.md#known-differences)): while a menu of
  the character selection waits for a key, `TerminalWindowPort::resize()`
  asks for none, and `run_menu()` draws the menu again at once.
  `scripts/smoke-game.py` resizes the terminal at the first menu.

### UB-001: the groff check treats any nroff as groff

- **Where:** `sys/unix/hints/include/misc.501`, lines 82 and 99
  (`misc.500`, lines 75 and 92).
- **Bug:** line 82 sets `NROFFISGROFF` to the `grep -c` count, which is `0`
  when `nroff` is not groff. Line 84 correctly tests `"0"`, but
  line 99 tests `ifneq "$(NROFFISGROFF)" ""`, which is true for `0`. The
  groff-only block then runs `expr $(GROFFMINORVERSION) \>= 23` with an empty
  version. 5.0.0 did the same when there was no `nroff` at all; 5.0.1 tests
  for that first (`NROFFEXISTS`).
- **Symptom:** where `nroff` is not groff, a build that makes the
  documentation without `USE_MANDOC` prints `expr: syntax error` and sets
  `MAN2TXTPRE` to `-Tascii -c`, which is meant for groff.
- **Fix:** compare against `"0"` on line 99, as line 84 does.
- **Reported:** 2026-12-24, [NetHack#1901](https://github.com/NetHack/NetHack/issues/1901).
- **Port:** no Rust code is affected. `scripts/build-shim-oracle.sh` passes
  `USE_MANDOC=1` to every make step, which avoids the probe.

### UB-100: `libnh.a` holds the Lua library as a member

- **Where:** `sys/unix/hints/macOS.500`, lines 571 and 572, and
  `sys/unix/hints/linux.500`, lines 515 and 516: the `libnh.a` target.
- **Bug:** the rule archives `../lib/lua/liblua-$(LUA_VERSION).a`, itself an
  archive, as a member of `libnh.a`, as if it were an object file.
- **Reproduction:** on macOS 15 with Xcode 16, build `WANT_LIBNH=1` and link
  a program against `libnh.a`.
- **Symptom:** `ld: archive member 'liblua-5.4.8.a' not a mach-o file`, and the
  link fails. GNU ld on Linux and the `ar` of some newer Xcode versions, which
  leaves the member out, hide it.
- **Fix:** link the Lua library next to `libnh.a`, or add its objects to
  `libnh.a`, not the archive.
- **Upstream:** half fixed on the `NetHack-5.0` branch: `f6afa23e2`
  (2026-05-06, "libnh: fix native build of libnh.a on macOS") builds
  `macOS.501`'s `libnh.a` with `libtool -static`. `linux.501` still archives
  `liblua.a` as a member; report only that.
- **Reported:** 2026-12-24, [NetHack#1902](https://github.com/NetHack/NetHack/issues/1902).
- **Port:** no Rust code is affected. `scripts/build-shim-oracle.sh` deletes
  the member; the shim oracle and `crates/nethack-oracle-sys` link Lua on
  their own.
- Partly fixed in NetHack 5.0.1: `macOS.501` builds `libnh.a` with
  `libtool -static`. `linux.501`, lines 596 and 597, still archives
  `../lib/lua/liblua.a` as a member, an archive that 5.0.1 no longer builds
  (UB-107).

### UB-107: `linux.501` makes `libnh.a` from a Lua archive that 5.0.1 never builds

- **Where:** `sys/unix/hints/linux.501` (5.0.1, `08eef34d8`), lines 596 and
  597: the `libnh.a` target.
- **Bug:** the rule needs and archives `../lib/lua/liblua.a`, where 5.0.0 put
  Lua. 5.0.1 builds Lua as `nhlua/lua/src/libnhlua.a` (`$(LUALIB)`), and
  nothing makes `lib/lua/liblua.a`. It still archives an archive as a member
  (UB-100).
- **Reproduction:** `sh setup.sh hints/linux.501` with `WANT_LIBNH=1`, then
  `make -C src WANT_LIBNH=1 libnh.a`.
- **Symptom:** `make: *** No rule to make target '../lib/lua/liblua.a',
  needed by 'libnh.a'.`
- **Fix:** depend on `$(LUALIB)` and add its objects, as `macOS.501` does
  with `libtool -static`.
- **Reported:** 2026-12-24, [NetHack#1902](https://github.com/NetHack/NetHack/issues/1902).
- **Port:** no Rust code is affected. `scripts/build-shim-oracle.sh` copies
  `libnhlua.a` to `lib/lua/liblua.a` first, then deletes the member as for
  UB-100.

### UB-005: `pmatchz()` is declared but not defined

- **Where:** `include/extern.h` declares `pmatchz()`; `src/strutil.c`
  mentions it in a comment but no longer defines it.
- **Bug:** a stale declaration. The skip-set branch of `pmatch_internal()`
  that it would use is unreachable, and it is also wrong: with `s == '\0'`,
  `strchr(sk, s)` finds the terminator of `sk`, so the loop reads past the
  end of the string.
- **Symptom:** none today; a caller would link-fail, and with a definition,
  read out of bounds.
- **Fix:** drop the declaration and the branch, or stop the skip loops at
  the end of the string.
- **Reported:** 2026-12-24, [NetHack#1903](https://github.com/NetHack/NetHack/issues/1903).
- **Port:** only the reachable `pmatch()` and `pmatchi()` are ported.

### UB-002: room order for equal `lx` depends on the C library

- **Where:** `src/mklev.c`, `sort_rooms()` and `mkroom_cmp()`.
- **Bug:** `sort_rooms()` `qsort()`s `svr.rooms` with `mkroom_cmp()`, which
  compares `lx` only. The C standard does not fix the order of elements that
  compare equal, so rooms with the same `lx` come out in whatever order the
  platform's `qsort()` produces, and room numbers, and everything that
  depends on them, can differ between platforms for the same seed.
- **Symptom:** on macOS, 26 of 200 random-room layouts
  (`make_rooms_matches_c`, seeds 1 to 200 on level 1) put tied rooms in a
  different order from their creation order; seed 11, for example, puts the
  room made fifth before the room made first, both at `lx` 51. That shows
  the order is not creation order; the order of two C libraries was not
  compared.
- **Fix:** break ties in `mkroom_cmp()`, for example on `roomnoidx`.
- **Reported:** 2026-12-24, [NetHack#1904](https://github.com/NetHack/NetHack/issues/1904).
- **Port:** bug-compatible ([ADR 0007](adr/0007-libc-qsort-order.md)).
  `Level::sort_rooms` sorts with the platform's own `qsort()`, through
  `c_qsort`, so tied rooms come out in the order the C binary gives them on
  that machine. `make_rooms_matches_c` compares all 200 layouts on each
  lane.

### UB-022: random draws in one call's arguments come in a platform's order

- **Where:** calls that draw from the RNG in more than one argument:
  `extralev.c` `makeroguerooms()` (`miniwalk(rn2(3), rn2(3))`),
  `do_name.c` `rndorcname()` (its `Sprintf()`), `makemon.c`
  `m_initinv()` (the arch-lich's `mksobj()`), `mkmaze.c`
  `fixup_special()` (Medusa's statues at `somex(croom), somey(croom)`),
  `uhitm.c` `passive()` (how a floating eye looks to a hallucinating hero),
  `trap.c` `trapeffect_bear_trap()` (its `set_wounded_legs()` call),
  `uhitm.c` `mhitm_knockback()` (how hard the blow is said to be), `shk.c`
  `rob_shop()` (its live log), `u_entered_shop()`, `cad()` and `dopay()` (a shopkeeper's name and what a
  deaf or hallucinating hero makes of them), `shk.c`
  `shopper_financial_report()`, `inherits()`, `stolen_value()`,
  `costly_gold()`, `donate_gold()`, `price_quote()`, `shk_chat()` and
  `globby_bill_fixup()`, `dig.c` `bury_objs()`, and `dokick.c`
  `container_impact_dmg()` and `impact_drop()` (a shopkeeper's name and the
  currency, to a hallucinating hero), `uhitm.c` `steal_it()` (two pronouns), `eat.c` `doeat_nonfood()` (its
  `poison_strdmg()` call), `wizard.c` `cuss()`, `vault.c`
  `invault()` (a deaf, hallucinating hero's message), `mkmaze.c`
  `fumaroles()` (a gas cloud's size and damage), `music.c`
  `do_improvisation()` (what beating a drum is called), `fountain.c`
  `dowaterdemon()` (two pronouns) and `drinkfountain()` (contaminated water),
  `sit.c` `throne_sit_effect()` (a cursed throne) and `dbridge.c`
  `destroy_drawbridge()` (its debris).
  To a hallucinating hero, also every message that names two monsters, or a
  monster and a trap, color or liquid, or that has two of a shopkeeper's
  name, a pronoun and a random verb in it: `mhitm.c` `missmm()`,
  `mdisplacem()`, `mattackm()`, `gulpmm()`, `mswingsm()` and `passivemm()`,
  `mhitu.c` `mswings()` and `passiveum()`, `uhitm.c` `mhitm_ad_acid()`,
  `mhitm_ad_wrap()`, `mhitm_ad_phys()` and `passive()`, `muse.c`
  `precheck()`, `use_defensive()`, `use_misc()` and `muse_unslime()`,
  `artifact.c` `artifact_hit()`, `dothrow.c` `mhurtle_step()`, `mon.c`
  `minliquid_core()`, `mthrowu.c` `ohitmon()`, `trap.c` `mintrap()`,
  `steed.c` `mount_steed()` and `dismount_steed()`, `worn.c`
  `m_dowear_type()`, and the rest of `shk.c`.
- **Bug:** C leaves the order in which a call's arguments are evaluated
  unspecified. In the builds tested, GCC on x86-64 evaluated these right to
  left, and the arm64 compilers (clang on macOS, GCC on Linux) left to
  right; no compiler promises either. So the same
  seed gives a different Rogue level, orc names, liches' gear and
  Medusa's statues on x86-64.
- **Reproduction:** generate the Rogue level for the same seed on Linux
  x86-64 and Linux arm64: the first `rn2(3)` becomes `y` on one and `x`
  on the other.
- **Symptom:** games differ between platforms for the same seed.
- **Fix:** draw into locals first, in source order.
- **Reported:** 2026-12-24, [NetHack#1905](https://github.com/NetHack/NetHack/issues/1905).
- **Port:** bug-compatible per lane (ADR 0005):
  `rng::C_ARGS_RIGHT_TO_LEFT` is true on x86-64, and each site draws in
  that order. The sites were found by scanning C's level-creation and
  object and monster code for calls with more than one drawing argument. Names,
  colors and liquids draw from the display stream, and pronouns,
  currencies and shopkeepers' names from the core stream, so only two of
  the same stream matter.

### UB-104: option patterns go to `regcomp()` unchecked

- **Where:** `sys/share/posixregex.c`, `regex_compile()`, as `MSGTYPE`,
  `MENUCOLOR`, `AUTOPICKUP_EXCEPTION` and the status highlights use it.
- **Bug:** a pattern from the player's options goes to the system's
  `regcomp()` as it is. glibc's grows its automaton exponentially with
  quantifiers stacked on one another: `You feel+ hungry` with 16 `+` needs
  42 MB, with 20 `+` 719 MB.
- **Reproduction:** on Linux, an options file with the line
  `MSGTYPE=stop "You feel`, 40 `+` and ` hungry"`, all joined.
- **Symptom:** the game uses all the memory it can get before it starts.
- **Fix:** refuse patterns with stacked quantifiers, or use a regular
  expression library with bounded memory.
- **Reported:** 2026-12-24, [NetHack#1906](https://github.com/NetHack/NetHack/issues/1906).
- **Port:** bug-compatible (`support/regular_expression.rs` calls `regcomp()`
  too). The `options` fuzz target skips files with stacked quantifiers
  (`nethack_fuzzing::options()`), which find only this.

### UB-108: stashing into a long-named container overflows the prompt

- **Where:** `src/invent.c`, `getobj()` (5.0.1, `08eef34d8`).
- **Bug:** when the word is "stash", `safe_qbuf()` fills `contbuf` with up to
  `QBUFSZ - 1` characters ("What do you want to stash in <container>?"), which
  is copied to `qbuf[QBUFSZ]`; then `Sprintf(eos(qbuf), " [%s or ?*]", buf)`
  appends the choices without a bound.
- **Reproduction:** name an identified sack with 55 characters, put one thing
  in it, then apply it and choose to stash one item.
- **Symptom:** 138 characters are written to the 128 bytes of `qbuf` (in wizard
  mode the paniclog has the whole prompt, as "Query truncated"). On macOS arm64
  the game goes on; elsewhere the stack protector may abort it.
- **Fix:** build the choices into the prompt with `Snprintf()`, or keep room
  for them in `safe_qbuf()`'s limit.
- **Reported:** 2026-12-24, [NetHack#1907](https://github.com/NetHack/NetHack/issues/1907).
- **Upstream:** fixed on the `NetHack-5.0` branch by `81dba7e0e` (2026-12-28,
  "fix #1907 - buffer overflow for stash in container"), after 5.0.1.
- **Port:** shows the whole prompt; no Rust code is affected beyond a comment
  in `Game::get_object()`.

### UB-114: a panic save is no longer marked as one

- **Where:** `src/save.c` (5.0.1, `08eef34d8`), `dosave0()`, which now starts
  with `set_savefile_name(TRUE)`; `src/end.c`, `panic()`, which calls
  `set_error_savefile()` and then `dosave0()`.
- **Bug:** `set_savefile_name()` makes the name again from the player's name,
  which drops the `.e` that `set_error_savefile()` has just added.
- **Reproduction:** in wizard mode, `#panic` and answer `yes`.
- **Symptom:** the game is saved as `save/<uid><name>` (`501wizard.Z`), as an
  ordinary save, which the next game restores; 5.0.0 wrote
  `501wizard.e.Z`.
- **Fix:** keep the `.e` when `program_state.panicking` is set, or call
  `set_error_savefile()` after `set_savefile_name()`.
- **Reported:** 2026-12-24, [NetHack#1908](https://github.com/NetHack/NetHack/issues/1908).
- **Port:** bug-compatible: `Game::write_save_file()` forgets that the save
  is a panic save.

### UB-115: a monster hidden under an object shows itself when its level is loaded

- **Where:** `src/restore.c` (5.0.1, `08eef34d8`), `getlev()`: the monster
  loop calls `hideunder()` for each `mundetected` monster that hides under
  objects, and `find_lev_obj()`, which puts the floor's objects on their
  squares, now comes after that loop (so that shopkeepers are in their shops
  first, the fix of UB-047).
- **Bug:** `hideunder()` finds no object on the square yet, so it clears
  `mundetected`; `hide_monst()` after it fails the same way.
- **Reproduction:** with `#wizloaddes`, load a level with a sleeping snake on
  an object's square, then save and restore: the snake is in sight, where 5.0.0
  keeps it hidden. By the code, coming back to a level does the same.
- **Symptom:** the monster is in sight on the hero's return, until it hides
  again on its next move.
- **Fix:** place the floor's objects (`find_lev_obj()`) before the monster
  loop and set the shopkeepers' residency in a loop of their own before that.
- **Reported:** 2026-12-24, [NetHack#1909](https://github.com/NetHack/NetHack/issues/1909).
- **Port:** bug-compatible: `Game::restore_level()` places the objects after
  `Game::restore_level_monsters()`, as C does.

### UB-112: `mention_decor` is read again from the wrong options file

- **Where:** `src/cfgfiles.c` (5.0.1, `08eef34d8`), `rcfile_only_this_option()`,
  which `allmain.c:moveloop()`, `maybe_do_tutorial()` and `end.c:done2()`
  call to read `mention_decor`, which `options.c:initoptions_finish()` left
  out of the first reading.
- **Bug:** it calls `rcfile()` again, but the first `rcfile()` freed
  `gc.cmdline_rcfile`, so the second reads `NETHACKOPTIONS` or
  `~/.nethackrc` instead of the file that `--nethackrc` named
  (`--no-nethackrc` names `/dev/null`).
- **Reproduction:** `mention_decor` in `~/.nethackrc`, and start with
  `--no-nethackrc` (or `--nethackrc:` a file without it).
- **Symptom:** `mention_decor` is on once the game starts; a file named on
  the command line that sets it is not heeded for it.
- **Fix:** keep the command line's file name for the later readings.
- **Reported:** 2026-12-24, [NetHack#1910](https://github.com/NetHack/NetHack/issues/1910).
- **Port:** bug-compatible: `Game::read_player_config_for()` calls
  `read_player_config()`, which forgets the command line's file as C does.

### UB-109: a giant ant corpse is always "puzzling"

- **Where:** `src/invent.c`, `check_for_puzzling_nonmerge()` (5.0.1,
  `08eef34d8`).
- **Bug:** the function compares each pair of the 52 inventory letters, by the
  species and gender of the corpse with that letter, to find corpses that did
  not stack because their genders differ. A letter with no corpse keeps
  species 0 (`PM_GIANT_ANT`) and gender 0, which no corpse has, so any giant
  ant corpse differs from it. The function also follows `nobj` from the first
  object of a floor pile, so it looks at objects all over the level, by the
  letters they had when last carried, rather than at the pile (`nexthere`).
- **Reproduction:** kill a giant ant, pick up its corpse, and look at the
  inventory.
- **Symptom:** "a female giant ant corpse" (or "male") where there is no other
  giant ant corpse to tell it from.
- **Fix:** start the species at `NON_PM`, and follow `nexthere` for a pile
  on the floor.
- **Reported:** 2026-12-24, [NetHack#1911](https://github.com/NetHack/NetHack/issues/1911).
- **Upstream:** fixed on the `NetHack-5.0` branch by pull request
  [NetHack#1938](https://github.com/NetHack/NetHack/pull/1938) ("fix gender
  shown for a lone giant ant corpse"), merged as `5f4279f99` (2026-12-30),
  after 5.0.1.
- **Port:** bug-compatible: `Context::mark_puzzling_corpses()`.

### UB-113: a wizard's terrain wishes still count as wishes

- **Where:** `src/zap.c`, `makewish()` and `tally_wish()` (5.0.1,
  `08eef34d8`).
- **Bug:** `makewish()` drops through to `tally_wish()` for `pseudo_terrain`
  and `pseudo_failedterrain`, which adds to `u.uconduct.wishes` and writes a
  livelog line. In 5.0.0 it returned before that. `b3d5afb34` (2026-11-27)
  changed it, and `71668eb0c` (2026-12-15), whose message says that these
  wishes are excluded, only removed the comments "wizard mode terrain wish:
  skip livelogging, etc".
- **Reproduction:** in wizard mode, wish for "fountain", then look at
  `#conduct`.
- **Symptom:** `#conduct` says "You have attempted 1 wish", and the livelog has
  "made his (or her) first wish - \"fountain\"".
- **Fix:** return before `tally_wish()` for the two terrain results.
- **Reported:** 2026-12-24, [NetHack#1912](https://github.com/NetHack/NetHack/issues/1912).
- **Upstream:** fixed on the `NetHack-5.0` branch by `b22c4b42a` (2026-12-25,
  "exclude terrain wishes,successful & failed (2)"), after 5.0.1.
- **Port:** bug-compatible: `Game::make_wish()` tallies them.

### UB-111: a stray command-line argument is blamed on the option before it

- **Where:** `sys/unix/unixmain.c` (5.0.1, `08eef34d8`), `process_options()`:
  `if (argc > 1 && origarg) config_error_add("Unknown option: %.60s",
  origarg);`, from commit `d44b6385d` ("Don't complain about MAXPLAYERS with
  unknown command line param").
- **Bug:** `origarg` is the last option that the loop read, not the argument
  left over that stopped it; with no option before it, nothing is said.
- **Reproduction:** `nethack -u bob extra`, or `nethack -D extra`.
- **Symptom:** "Unknown option: -u" (or "-D"); `nethack extra` says nothing.
- **Fix:** name `argv[1]`.
- **Reported:** 2026-12-24, [NetHack#1913](https://github.com/NetHack/NetHack/issues/1913).
- **Port:** bug-compatible: `Game::command_line_options()`.

### UB-110: `#wizthrowranges` misreports hand-thrown ammunition

- **Where:** `src/wizcmds.c`, `wiz_throwranges()` (5.0.1, `08eef34d8`).
- **Bug:** the command works out the "t-units" column itself instead of
  taking it from `calc_othrow_ranges()`, and for ammunition thrown by hand
  (not gems) it rounds up, `(urange + 1) / 2`, where `calc_othrow_ranges()`
  rounds down; the notes at the end of each line compare the range with
  that column. The heading marks the third column `^` when the hero levitates
  or is on the Plane of Air, but every line puts a space there.
- **Reproduction:** in wizard mode, with an odd strength such as 15 and no
  launcher wielded, use `#wizthrowranges` and read the line for "arrow".
- **Symptom:** t-units 4 where the arrow's throw is figured from 3.
- **Fix:** have `calc_othrow_ranges()` return the throw units, and print
  the marker on each line.
- **Reported:** 2026-12-24, [NetHack#1914](https://github.com/NetHack/NetHack/issues/1914).
- **Upstream:** fixed on the `NetHack-5.0` branch by `4d66d942e` (2026-12-26,
  "fix t-units shown by #wizthrowranges"), after 5.0.1.
- **Port:** bug-compatible: `Game::show_throw_ranges_command()`.

### UB-119: `des.drawbridge()` with `dir="random"`, or no `dir`, is never random

- **Where:** `src/sp_lev.c`, `lspo_drawbridge()`, and `src/dbridge.c`,
  `create_drawbridge()` (5.0.1, `08eef34d8`); `doc/lua.adoc`, "drawbridge".
- **Bug:** `lua.adoc` lists "random" as a direction, and it is the default
  when `dir` is left out. `lspo_drawbridge()` turns it into -1 and passes
  that on (the state, also -1 for "random", is drawn with `rn2(2)`), and
  `create_drawbridge()` takes any direction it does not know as its
  `default:` case: `impossible("bad direction in create_drawbridge")`,
  then west.
- **Reproduction:** by the code: `des.drawbridge({ x=5, y=5, state="open" })`
  in a level script. No script in `dat/` leaves `dir` out or uses "random",
  so players do not see it.
- **Symptom:** the impossible() report, and a bridge that always faces west.
- **Fix:** draw the direction in `lspo_drawbridge()` when it is -1, or take
  "random" out of the list and the document.
- **Reported:** not yet.
- **Port:** bug-compatible: `des_drawbridge()` in `src/lua/des/features.rs`
  gives the report and makes the bridge face west.

### UB-118: `nh.text()` drops the last word of text that ends without a space or newline

- **Where:** `src/nhlua.c` (5.0.1, `08eef34d8`), `nhl_text()`.
- **Bug:** each line is cut at the last space or newline at or before its
  77th character, or before the text's last character, whichever comes
  first. For the last stretch of text there is none to find, so the search
  stops at the stretch's first character and overwrites it with the end of
  the line: an empty line is shown and the loop goes on one character
  later, once for each remaining character. For an empty string, `lstr`
  points before the buffer and `*ptr = '\0'` writes there.
- **Reproduction:** by the code: `nh.text("Hello world")` shows "Hello"
  and five empty lines. The one caller in the game's files, `nhcore.lua`'s
  `show_getpos_tip()`, ends its text with a newline, so players do not see
  it.
- **Symptom:** the last word is missing and empty lines follow; a write
  one byte before a heap buffer for `nh.text("")`.
- **Fix:** when no space or newline is found, show the rest of the text as
  a line; return at once for an empty string.
- **Reported:** 2026-12-25, [NetHack#1919](https://github.com/NetHack/NetHack/issues/1919).
- **Port:** bug-compatible: `lua.rs:text_lines()` cuts the same lines, and
  shows one empty line for an empty string without the write.

### UB-117: a wizard's wish for a wall in the bottom row or last column panics

- **Where:** `src/objnam.c` (5.0.1, `08eef34d8`), `wizterrainwish()`, the
  wish for "wall": `fix_wall_spines(max(0,u.ux-1), max(0,u.uy-1),
  min(COLNO,u.ux+1), min(ROWNO,u.uy+1))`.
- **Bug:** the upper bounds are one too large. With the hero in the bottom
  row or the last column the area ends one past the map, and
  `mkmaze.c:fix_wall_spines()`'s own check panics. `zap.c:zap_over_floor()`
  makes the same call with `COLNO-1` and `ROWNO-1`.
- **Reproduction:** `nethack -D` on an ordinary level: `#polyself` into a
  xorn, `30j` to walk through the rock to the bottom row, `^W` and wish for
  `wall`. Run against C for the bottom row; the last column is by the code.
- **Symptom:** "Suddenly, the dungeon collapses." and
  `wall_extends: bad bounds (39,19) to (41,21)`.
- **Fix:** `min(COLNO-1,u.ux+1), min(ROWNO-1,u.uy+1)`.
- **Reported:** 2026-12-25, [NetHack#1918](https://github.com/NetHack/NetHack/issues/1918).
- **Upstream:** fixed on the `NetHack-5.0` branch by `63e670b40` (2026-12-26,
  "fix #1918 - wizard mode wish for "wall" can panic"), after 5.0.1.
- **Port:** bug-compatible: `terrain_wishes.rs` passes the same bounds and
  `Level::fix_wall_spines()` ends the game with C's text.

### UB-116: in wizard mode, sorting objects brings the status lines back after death

- **Where:** `src/invent.c` (5.0.1, `08eef34d8`), `loot_xname()`: in wizard
  mode it clears `program_state.something_worth_saving` while it names the
  object and then sets it to 1, whatever it was before. Since 5.0.1,
  `botl.c:bot()` does nothing while that flag is clear (commit `9485dd9df`).
- **Bug:** `really_done()` clears the flag once the game is over, but the
  first list of objects sorted by name after that (in the disclosure, say)
  sets it again, so later `bot()` calls update the status lines and a panic
  in the rest of the ending would make a save file.
- **Reproduction:** in wizard mode with a dumplog (`DUMPLOGFILE` in
  sysconf), die carrying objects and have them disclosed, as the wizard-mode
  sessions of `replay-sessions.py` for Barbarian seed 1 do: while
  `dump_everything()` writes the dumplog, the status lines are updated, with
  HP 0.
- **Symptom:** status updates after the game has ended; none without wizard
  mode.
- **Fix:** restore the flag's previous value rather than setting it to 1.
- **Reported:** 2026-12-24, [NetHack#1915](https://github.com/NetHack/NetHack/issues/1915).
- **Upstream:** fixed on the `NetHack-5.0` branch by `24e1c2691` (2026-12-25,
  "fix #1915"), after 5.0.1.
- **Port:** bug-compatible: `Game::loot_name()` does as C does.

### UB-106: with `WANT_LIBNH`, `recover` needs a target that 5.0.1 removed

- **Where:** `sys/unix/hints/macOS.501` (5.0.1, `08eef34d8`), lines 375 to
  380: `recover: lua_support`.
- **Bug:** 5.0.1 carries Lua in `nhlua/` and checks `include/nhlua.h` in, so
  `Makefile.top` no longer has a `lua_support` target, but the `WANT_LIBNH`
  block of the macOS hints still makes `recover` depend on it.
- **Reproduction:** `sh setup.sh hints/macOS.501` with `WANT_LIBNH=1`, then
  `make WANT_LIBNH=1 recover` at the top.
- **Symptom:** `make: *** No rule to make target 'lua_support', needed by
  'recover'.`
- **Fix:** drop the line, or make `recover` depend on `$(LUALIB)`.
- **Reported:** 2026-12-24, [NetHack#1916](https://github.com/NetHack/NetHack/issues/1916).
- **Port:** no Rust code is affected. `scripts/build-shim-oracle.sh` does not
  build `recover`, which the oracle does not use.

### UB-072: probing a trapped box calls it "trapped trapped"

- **Where:** `src/invent.c`, `cinv_doname()`, `cinv_ansimpleoname()`.
- **Bug:** `cinv_doname()` adds "trapped" to the name of a trapped box, though
  `doname()` does so since `tknown` exists, and probing sets that first.
  `cinv_ansimpleoname()` tests `strncmp()` the wrong way round, so it never adds
  the word.
- **Reproduction:** zap a wand of probing down at a trapped box with something
  in it.
- **Symptom:** "Contents of a trapped trapped locked chest:".
- **Fix:** use `doname()` and `ansimpleoname()`.
- **Upstream:** half fixed on the `NetHack-5.0` branch: `9d18b45ff`
  (2026-10-19, "Fix duplicated trapped in \"Contents\" title") fixed
  `cinv_doname()`. The backwards `strncmp()` tests in `cinv_ansimpleoname()`
  remain; report only those.
- **Reported:** 2026-12-24, [NetHack#1874](https://github.com/NetHack/NetHack/issues/1874).
- **Port:** bug-compatible: `Game::probed_container_name()`.
- Fixed in NetHack 5.0.1 for `cinv_doname()`, which adds "trapped" only when
  `doname()` cannot have said it: the port does the same. The backwards tests
  in `cinv_ansimpleoname()` remain.

### UB-074: a lone thing in use has no heading

- **Where:** `src/invent.c`, `display_pickinv()` and `sortloot()`.
- **Bug:** `sortloot()` classifies things when it compares them, so a list of
  one thing is never classified; its `orderclass` stays 0, which
  `display_pickinv()` takes for "same heading as before".
- **Reproduction:** wield something, wear nothing, and use `*`.
- **Symptom:** "Inventory in use" without "Wielded/Readied Weapons" below it.
- **Fix:** classify the only element too.
- **Reported:** 2026-12-24, [NetHack#1875](https://github.com/NetHack/NetHack/issues/1875).
- **Upstream:** fixed on the `NetHack-5.0` branch by `fcded3035` (2026-12-24,
  "fix #1875 - lone item in use has no class header"), after 5.0.1.
- **Port:** bug-compatible: `Game::add_in_use()`.

### UB-023: a checkpoint brings back an engraving's worn-off start

- **Where:** `src/engrave.c`, `save_engravings()`.
- **Bug:** when wear leaves spaces at the start of an engraving,
  `wipe_engr_at()` moves `engr_txt[actual_text]` past them. Before
  writing, `save_engravings()` resets the three text pointers to the start
  of their buffers, and does not move them back. A level being left is
  freed next, and reading it skips the spaces again, but the checkpoint
  `save_currentstate()` makes on starting a game or arriving on a level
  leaves the engraving in play with its leading spaces back.
- **Reproduction:** seed 268 (the oracle's monster-free replay), keys
  `lkks:`. The worn "ad aerarium" reads `" d ae? rium"`, with a leading
  space, although `wipe_engr_at()` had skipped it.
- **Symptom:** the text shows leading spaces, and later wear draws
  `rn2()` of a longer length, so the RNG sequence changes.
- **Fix:** keep the pointers in locals while writing.
- **Reported:** 2026-12-24, [NetHack#1876](https://github.com/NetHack/NetHack/issues/1876).
- **Port:** bug-compatible. `Engraving::unskip_spaces()` puts the spaces
  back where C saves the current level.

### UB-015: the fruit option can name the fruit after a real food

- **Where:** `src/options.c`, `fruitadd()`, called from
  `initoptions_finish()`.
- **Bug:** for the player's fruit, `fruitadd()` looks for a food object
  with the same name, starting at `svb.bases[FOOD_CLASS]`, to prefix such
  names with "candied ". At startup `init_objects()` has not run yet
  (`unixmain.c` calls `initoptions()` before `newgame()`), so
  `svb.bases[FOOD_CLASS]` is 0, `objects[0]` is not food, and the loop
  checks nothing.
- **Reproduction:** start a game with `OPTIONS=fruit:apple`; the fruit is
  named "apple", not "candied apple", and its slime molds look like real
  apples. The oracle shows it: after `initoptions_init()`,
  `fruitadd("apple")` keeps the name while the food base is 0.
- **Fix:** do the food-name check after `init_objects()`, or search the
  food objects by class rather than from `svb.bases[]`.
- **Reported:** 2026-12-24, [NetHack#1877](https://github.com/NetHack/NetHack/issues/1877).
- **Port:** the port does not read the fruit option yet and starts with
  the default fruit, "slime mold", which the check would not change
  either. Reading the option must keep the name as is.

### UB-080: the time a game began shifts by an hour

- **Where:** `src/calendar.c`, `time_from_yyyymmddhhmmss()`.
- **Bug:** it fills in today's `struct tm`, so `tm_isdst` says whether it is
  summer time now and not on the date that it converts.
- **Reproduction:** save a game in winter and restore it in summer, where the
  clocks change.
- **Symptom:** `ubirthday`, and so `starttime` in `xlogfile`, is an hour off.
- **Fix:** set `tm_isdst` to -1.
- **Reported:** 2026-12-24, [NetHack#1878](https://github.com/NetHack/NetHack/issues/1878).
- **Port:** bug-compatible: `time_from_digits()`.

### UB-083: DECgraphics is never turned on for a terminal that has it

- **Where:** `src/options.c`, `initoptions_init()`.
- **Bug:** on a `vt*` terminal it looks at what the terminal does to switch to
  line-drawing characters (`AS`), but options are read before the terminal is
  set up, so `AS` is always null.
- **Reproduction:** start with `TERM=vt100` and no options.
- **Symptom:** walls are `|` and `-`.
- **Fix:** look after `term_startup()`.
- **Reported:** 2026-12-24, [NetHack#1879](https://github.com/NetHack/NetHack/issues/1879).
- **Port:** bug-compatible: `Game::use_terminal_symbols()`.

### UB-084: a bad `pickup_types` is reported without the bad part

- **Where:** `src/options.c`, `optfn_pickup_types()`.
- **Bug:** the message shows what is left of the value, but by then all of it has
  been read.
- **Reproduction:** `OPTIONS=pickup_types:$x`.
- **Symptom:** the message names the option, then shows an empty value.
- **Fix:** keep the start of the value.
- **Reported:** 2026-12-24, [NetHack#1880](https://github.com/NetHack/NetHack/issues/1880).
- **Port:** bug-compatible: `Game::set_option()`'s part for that option.

### UB-085: `#saveoptions` reverses some lists

- **Where:** `src/options.c`, `all_options_strbuf()`.
- **Bug:** message types and autopickup exceptions are written newest first, but
  reading them puts each in front of the last. Menu colors are written in the
  right order.
- **Reproduction:** two `MSGTYPE` lines that match one message; `#saveoptions`
  and restart.
- **Symptom:** the other line now applies.
- **Fix:** write them oldest first, like the menu colors.
- **Reported:** 2026-12-24, [NetHack#1881](https://github.com/NetHack/NetHack/issues/1881).
- **Port:** bug-compatible: `Game::options_file()`.
- Still there in NetHack 5.0.1, but `all_options_strbuf()` is called only by
  `#saveoptions`, which 5.0.1 builds only with `SAVECONFIG`, off by default;
  so the game cannot show it. The port keeps `Game::options_file()` unused.

### UB-087: a saved `roguesymset` can't be read back

- **Where:** `src/options.c`, `optfn_roguesymset()`.
- **Bug:** it adds ", active" to the name even for the configuration file.
- **Reproduction:** set `roguesymset`, and use `#saveoptions` on the Rogue level.
- **Symptom:** the next start complains of the unknown option `active`.
- **Fix:** add it for the menu only, as `optfn_symset()` does.
- **Reported:** 2026-12-24, [NetHack#1882](https://github.com/NetHack/NetHack/issues/1882).
- **Upstream:** fixed on the `NetHack-5.0` branch by `8fd936f28` (2026-12-24,
  "consolidate symset,roguesymset options processing code"), after 5.0.1.
- **Port:** bug-compatible: `Display::symbol_set_text()`.
- Still there in NetHack 5.0.1, but the value for a configuration file
  (`get_cnf_val`) is asked for only by `all_options_strbuf()`, for
  `#saveoptions`, which needs `SAVECONFIG` (UB-085); so the game cannot show
  it.

### UB-086: a symbol line can read past its comma

- **Where:** `src/symbols.c`, `parsesymbols()`.
- **Bug:** it looks for the first colon in all of the text, not in the part before
  the comma.
- **Reproduction:** `SYMBOLS=S_pool=~,S_fountain:{`.
- **Symptom:** both symbols become `{`.
- **Fix:** look for the colon before the comma only.
- **Reported:** 2026-12-24, [NetHack#1890](https://github.com/NetHack/NetHack/issues/1890).
- **Port:** bug-compatible: `Game::parse_symbols()`.

### UB-089: a class of objects customizes one object

- **Where:** `src/glyphs.c`, which finds what a customization names.
- **Bug:** for an `S_` name of an object class, it compares the class's number
  with the numbers of objects.
- **Reproduction:** customize `S_weapon` and drop weapons.
- **Symptom:** one unrelated type of object changes.
- **Fix:** compare with the object's class.
- **Reported:** 2026-12-24, [NetHack#1891](https://github.com/NetHack/NetHack/issues/1891).
- **Port:** bug-compatible: `Display::named_glyphs()`.

### UB-088: the glyph of water is called "flask of nwater"

- **Where:** `src/glyphs.c`, where it names the glyphs of objects.
- **Bug:** the prefix for a potion of water is `flask of n`.
- **Reproduction:** run `nethack --dumpglyphids`.
- **Symptom:** `G_flask_of_nwater` is the only name that works in a `SYMBOLS` line.
- **Fix:** drop the `n`.
- **Reported:** 2026-12-24, [NetHack#1892](https://github.com/NetHack/NetHack/issues/1892).
- **Upstream:** fixed on the `NetHack-5.0` branch by `67a6789ee` (2026-12-24,
  "typo fix"), after 5.0.1.
- **Port:** bug-compatible: `object_glyph_name()`.

### UB-092: `>-1%` and `<101%` are refused

- **Where:** `src/botl.c`, `parse_status_hl2()`.
- **Bug:** it means to allow these two thresholds, but compares the number where
  it means the relation.
- **Reproduction:** `OPTIONS=hilite_status:hitpoints/<101%/red`.
- **Symptom:** the rule is refused as out of range.
- **Fix:** test the relation.
- **Reported:** 2026-12-24, [NetHack#1893](https://github.com/NetHack/NetHack/issues/1893).
- **Port:** bug-compatible: `Game::read_highlight_condition()`.

### UB-093: the menu gives some highlights the wrong attributes

- **Where:** `src/botl.c`, `status_hilite_menu_add()`.
- **Bug:** where only one attribute can be chosen, its `ATR_` number is used as if
  it were a set of `HL_` bits.
- **Reproduction:** add a highlight for critically low hit points with the menu
  and choose blink.
- **Symptom:** the highlight has other attributes than the one chosen.
- **Fix:** convert the number.
- **Reported:** 2026-12-24, [NetHack#1894](https://github.com/NetHack/NetHack/issues/1894).
- **Port:** bug-compatible: `Game::ask_highlight_attributes()`.

### UB-094: the symbol for pets is looked up twice

- **Where:** `src/display.c`, `reset_glyphmap()`.
- **Bug:** with `ACCESSIBILITY=1`, it uses the symbol that the player chose for
  pets as a place in the table of symbols.
- **Reproduction:** set `S_pet_override`, with a value whose place in the table
  holds a blank.
- **Symptom:** pets keep their own symbols.
- **Fix:** test the value itself.
- **Reported:** 2026-12-24, [NetHack#1895](https://github.com/NetHack/NetHack/issues/1895).
- **Port:** bug-compatible: `Game::reset_glyph_map()`.

### UB-095: `number_pad` loses the commands of meta keys

- **Where:** `src/cmd.c`, `reset_commands()`.
- **Bug:** with `number_pad`, two of the ways to move use the same meta key. The
  command that the key had is remembered twice, the second time as none.
- **Reproduction:** turn `number_pad` on and off again.
- **Symptom:** the meta keys of the digits have lost their commands.
- **Fix:** remember each key once.
- **Reported:** 2026-12-24, [NetHack#1896](https://github.com/NetHack/NetHack/issues/1896).
- **Port:** bug-compatible: `Options::reset_commands()`.

### UB-043: a monster's burning oil is drunk without a full stop

- **Where:** `src/muse.c`, `muse_unslime()`, the `POT_OIL` branch.
- **Bug:** the format is `"%s quaffs a burning %s"`, without the period that
  every other message of this kind ends in.
- **Reproduction:** let a green slime hit a monster that carries a potion of
  oil, in view of the hero.
- **Symptom:** "The nymph quaffs a burning potion of oil" ends abruptly.
- **Fix:** add the period.
- **Reported:** 2026-12-24, [NetHack#1897](https://github.com/NetHack/NetHack/issues/1897).
- **Upstream:** fixed on the `NetHack-5.0` branch by `3bb55020f` (2026-12-24,
  "fix #1897 more typos"), after 5.0.1.
- **Port:** bug-compatible: `Game::monster_drinks_burning_oil()`.

### UB-053: "seeems" in a message of Vlad's throne

- **Where:** `src/sit.c`, `special_throne_effect()`, effect 9.
- **Bug:** "The throne seeems to be calling for help!" has an "e" too many.
- **Reproduction:** sit on the throne in Vlad's Tower until it happens.
- **Fix:** "seems".
- **Reported:** 2026-12-24, [NetHack#1897](https://github.com/NetHack/NetHack/issues/1897).
- **Upstream:** fixed on the `NetHack-5.0` branch by `3bb55020f` (2026-12-24,
  "fix #1897 more typos"), after 5.0.1.
- **Port:** bug-compatible: `Game::vlads_throne_acts()`.

### UB-056: no space before "due to goop covering your face"

- **Where:** `src/attrib.c`, `from_what()`.
- **Bug:** every reason starts with a space but this one.
- **Reproduction:** in wizard mode, get a cream pie in the face and look at the
  attributes (`^X`).
- **Symptom:** "You are temporarily blinddue to goop covering your face."
- **Fix:** start the format with a space.
- **Reported:** 2026-12-24, [NetHack#1897](https://github.com/NetHack/NetHack/issues/1897).
- **Upstream:** fixed on the `NetHack-5.0` branch by `3bb55020f` (2026-12-24,
  "fix #1897 more typos"), after 5.0.1.
- **Port:** bug-compatible: `Game::source_of_property()`.

### UB-070: "Disarm this chest" has no question mark

- **Where:** `src/trap.c`, `untrap()`.
- **Bug:** `safe_qbuf()` gets a null suffix where the other question has
  " here.  Check it for traps?".
- **Reproduction:** `#untrap` a box whose trap is known, with nothing to
  force.
- **Symptom:** "Disarm this chest [ynq] (q)".
- **Fix:** pass "?" as the suffix.
- **Reported:** 2026-12-24, [NetHack#1897](https://github.com/NetHack/NetHack/issues/1897).
- **Upstream:** fixed on the `NetHack-5.0` branch by `3bb55020f` (2026-12-24,
  "fix #1897 more typos"), after 5.0.1.
- **Port:** bug-compatible: `Game::untrap()`.

### UB-050: two wounded legs are asked about as one

- **Where:** `src/steed.c`, `mount_steed()`.
- **Bug:** the wizard-mode question "Heal your leg%s?" adds the "s" if
  `HWounded_legs & BOTH_SIDES` says that both legs are hurt. The sides are
  bits of `EWounded_legs`; `HWounded_legs` is the time left.
- **Reproduction:** in wizard mode, wound both legs and `#ride`.
- **Symptom:** the question has "leg" or "legs" depending on the time left.
- **Fix:** test `EWounded_legs`.
- **Reported:** 2026-12-24, [NetHack#1898](https://github.com/NetHack/NetHack/issues/1898).
- **Port:** bug-compatible: `Game::hero_is_fit_to_ride()`.

### UB-064: wizard mode's spell list mixes up the turns of sorted spells

- **Where:** `src/spell.c`, `dospellmenu()`.
- **Bug:** every column is of spell `splnum`, its place in the sorted order, but
  the last one, `turns`, is `spellknow(i)`, of the `i`th spell learned.
- **Reproduction:** in wizard mode with two or more spells, sort them (`+`,
  then `+`) and list them again.
- **Symptom:** "turns" is that of another spell and contradicts "Retention".
- **Fix:** `spellknow(splnum)`.
- **Reported:** 2026-12-24, [NetHack#1898](https://github.com/NetHack/NetHack/issues/1898).
- **Port:** bug-compatible: `Game::spell_menu()`.

### UB-065: `#wizborn` leaves out the totals

- **Where:** `src/insight.c`, `doborn()`.
- **Bug:** the line with the totals is formatted into `buf` but never put into
  the window.
- **Reproduction:** `#wizborn` in wizard mode.
- **Symptom:** the list ends with an empty line.
- **Fix:** `putstr(datawin, 0, buf)` before showing the window.
- **Reported:** 2026-12-24, [NetHack#1898](https://github.com/NetHack/NetHack/issues/1898).
- **Port:** bug-compatible: `Game::show_births_command()`.

### UB-027: slippery fingers update the status line backwards

- **Where:** `src/potion.c`, `make_glib()`.
- **Bug:** `disp.botl |= (!Glib ^ !!xtime)` is true when the hero's fingers
  stay as they were (slippery and slippery still, or neither), and false
  when they change, because one side is negated and the other is not.
- **Reproduction:** with the `cond_slippery` status condition on, apply an
  uncursed can of grease to the hands (`-`).
- **Symptom:** the condition does not appear until something else redraws
  the status line, and the line is redrawn for nothing at other times.
- **Fix:** `!Glib ^ !xtime`.
- **Reported:** 2026-12-23, [NetHack#1865](https://github.com/NetHack/NetHack/issues/1865).
- **Upstream:** fixed on the `NetHack-5.0` branch by `d94c2a240` (2026-12-25,
  "fix #1865 - slippery fingers status condition"), after 5.0.1.
- **Port:** bug-compatible: `Game::make_glib()`.

### UB-038: a cancelled Medusa never "doesn't look all that ugly"

- **Where:** `src/mhitu.c`, `gazemu()`, case `AD_STON`.
- **Bug:** the message for a gaze that fails is chosen by
  `is_medusa && mtmp->mcan && !react`. `react` is -1 there, since nothing
  has set it yet, so `!react` is always false and the test never succeeds.
- **Reproduction:** cancel Medusa, then let her gaze at a hero who can see
  her: "Medusa gazes ineffectually."
- **Symptom:** the message "Medusa doesn't look all that ugly." never
  appears.
- **Fix:** test `react < 0`, or drop the test.
- **Reported:** 2026-12-23, [NetHack#1866](https://github.com/NetHack/NetHack/issues/1866).
- **Port:** bug-compatible. `monster_gazes_at_hero()` only has the message
  that C can give.

### UB-039: looking around inside an engulfer shows the hero as the engulfer

- **Where:** `src/invent.c`, `display_minventory()`, with `src/pickup.c`,
  `query_objlist()`.
- **Bug:** to say "weapon in claw" and the like, `display_minventory()` sets
  `gy.youmonst.data` to the engulfer's type while the menu is built. The
  entry that `INCLUDE_HERO` adds for the hero takes its glyph from
  `mon_to_glyph(&gy.youmonst)`, which then shows the engulfer.
- **Reproduction:** get engulfed by something that has swallowed an item, and
  use `:` with menu glyphs shown.
- **Symptom:** the hero's line has the right name, but the engulfer's symbol.
- **Fix:** compute the hero's glyph before changing `gy.youmonst.data`.
- **Reported:** 2026-12-23, [NetHack#1867](https://github.com/NetHack/NetHack/issues/1867).
- **Port:** bug-compatible: `Game::query_object_list()`.

### UB-048: slippery gloves are named "(being worn); slippery)"

- **Where:** `src/objnam.c`, the `Concat()` macro, and `doname_base()`.
- **Bug:** `Concat(bp, 1, text)` is meant to put `text` over the last
  character. It calls `Strncat(bp_eos - 1, ...)`, which appends to the end of
  the string that starts there, so nothing is replaced. `ConcatF1()` and
  `ConcatF2()` use `Snprintf()` and do replace it.
- **Reproduction:** eat a tin of something french fried while wearing gloves,
  then look at the inventory.
- **Symptom:** "a pair of leather gloves (being worn); slippery)", where
  "(being worn; slippery)" is meant.
- **Fix:** have `Concat()` copy instead of append.
- **Reported:** 2026-12-23, [NetHack#1868](https://github.com/NetHack/NetHack/issues/1868).
- **Upstream:** fixed on the `NetHack-5.0` branch by `45da3faf8` (2026-12-24,
  "fix #1868 - slippery gloves "(being worn); slippery)""), after 5.0.1.
- **Port:** bug-compatible: `Game::full_object_name()`.

### UB-051: a second death under a drawbridge passes an empty message

- **Where:** `src/dbridge.c`, `e_died()`.
- **Bug:** a monster that survives its death under the bridge (with an amulet
  of life saving) is killed again, with `XKILL_NOMSG`. The first
  `monkilled()` call turns that flag into a null message, but the second
  always passes `""`, which still tells of the death.
- **Reproduction:** have a monster close a drawbridge on another monster that
  wears an amulet of life saving.
- **Symptom:** the second death is told of although it is meant to be silent.
- **Fix:** use `mk_message(xkill_flags)` in the second call too.
- **Reported:** 2026-12-23, [NetHack#1869](https://github.com/NetHack/NetHack/issues/1869).
- **Port:** bug-compatible: `Game::bridge_kills_monster()`.

### UB-052: floating up while in a web is told as if in a bear trap

- **Where:** `src/trap.c`, `float_up()`.
- **Bug:** the branch for webs tests `u.utraptype == WEB`, the kind of trap,
  where `TT_WEB`, the kind of hold, is meant. `utraptype` never has the value
  `WEB`.
- **Reproduction:** get stuck in a web and put on a ring of levitation.
- **Symptom:** "You float up slightly, but your leg is still stuck."; the
  text about the web never shows.
- **Fix:** test `TT_WEB`.
- **Reported:** 2026-12-23, [NetHack#1870](https://github.com/NetHack/NetHack/issues/1870).
- **Port:** bug-compatible: `Game::trap_holds_floating_hero()`.

### UB-057: "more info" about a marauding orc cannot be asked for directly

- **Where:** `src/pager.c`, `do_supplemental_info()`.
- **Bug:** `yes_to_moreinfo` is set only by the answer to the question, and
  the question is skipped when `without_asking`. `checkfile()` tests
  `without_asking || yes_to_moreinfo`; this function tests only the latter.
- **Reproduction:** look with `/` at an orc called "Foo of Bar", and pick the
  spot with `:`.
- **Symptom:** the orc's entry is shown, but not the text about its horde.
- **Fix:** test `without_asking || yes_to_moreinfo`.
- **Reported:** 2026-12-23, [NetHack#1871](https://github.com/NetHack/NetHack/issues/1871).
- **Port:** bug-compatible: `Game::tell_of_marauder()`.

### UB-059: looking up a fruit garbles its name

- **Where:** `src/pager.c`, `checkfile()`, at `fruit_from_name()`.
- **Bug:** for a fruit, `strcpy(newstr, obj_descr[SLIME_MOLD].oc_name)` sets
  the alternate name to "fruit". `dbase_str`, the name itself, points into the
  same buffer, behind any article, so it becomes what is left of "fruit".
- **Reproduction:** look with `/` at a slime mold, or ask for "slime mold".
- **Symptom:** only the entry for fruits is shown, never the one for slime
  molds; "a slime mold" is then looked up as "uit".
- **Fix:** copy to `givenname`, as is done for " called ".
- **Reported:** 2026-12-23, [NetHack#1872](https://github.com/NetHack/NetHack/issues/1872).
- **Port:** bug-compatible: `Catalog::look_up_names()`.

### UB-062: the Staff of Aesculapius says "You feel better." twice

- **Where:** `src/artifact.c`, `invoke_healing()`.
- **Bug:** the first `if`, which the second one replaced, was not removed; it
  also compares `Blinded`, a truth value, with a number of turns.
- **Reproduction:** `#invoke` the Staff while hurt.
- **Symptom:** "You feel better." is said twice.
- **Fix:** remove the first `if`.
- **Reported:** 2026-12-23, [NetHack#1873](https://github.com/NetHack/NetHack/issues/1873).
- **Upstream:** fixed on the `NetHack-5.0` branch by `75ae1cc70` (2026-12-24,
  "The Staff of Aesculapius says "You feel better." twice"), after 5.0.1.
- **Port:** bug-compatible: `Game::invoke_healing()`.

### UB-105: shopkeepers rarely block a broken shop door

- **Where:** `src/shk.c`, `block_door()` and `block_entry()`.
- **Bug:** both test `IS_SHOP(roomno)`, which is `svr.rooms[roomno].rtype >=
  SHOPBASE`, with a number from `in_rooms()`, which includes `ROOMOFFSET`. They
  look at the room three further on, usually not a shop, and return `FALSE`.
- **Reproduction:** `oracle/scripts/wishes-wizard/shop-door-leave-1.keys` and
  `shop-door-enter-1.keys`: break a shop's door with a wand of striking, then
  step diagonally past the shopkeeper, out with an unpaid thing or in with a
  pick-axe.
- **Symptom:** the hero walks past a shopkeeper who should say "blocks your
  way!", and can rob the shop.
- **Fix:** test `IS_SHOP(roomno - ROOMOFFSET)`.
- **Reported:** 2026-12-22, by someone else,
  [NetHack#1841](https://github.com/NetHack/NetHack/issues/1841).
- **Port:** bug-compatible: `Level::blocked_door_room_is_shop()`.

### UB-013: mimics posing as eggs keep unhatchable monster types

- **Where:** `src/makemon.c`, `set_mimic_sym()`.
- **Bug:** for an egg appearance it tests `!can_be_hatched(mndx)`, but
  `can_be_hatched()` returns `NON_PM` (-1, which is true) for a type that
  cannot hatch and the type itself otherwise. The test is only true for
  monster 0, the giant ant.
- **Symptom:** a mimic posing as an egg keeps a random monster type that
  usually cannot hatch, where a generic egg was meant; only the egg's
  description shows it.
- **Fix:** test `can_be_hatched(mndx) == NON_PM`.
- **Reported:** 2026-12-23, [NetHack#1853](https://github.com/NetHack/NetHack/issues/1853).
- **Port:** bug-compatible; the port tests for a result of 0.

### UB-017: mimic boulders are never moved off traps

- **Where:** `src/sp_lev.c`, `create_monster()`.
- **Bug:** for a mimic appearing as a boulder at a random spot, C retries
  the spot when `m_bad_boulder_spot()` finds a trap, a boulder or a closed
  door there, but only `if (m->x < 0)`. A few lines earlier the function
  has already set `m->x = mtmp->mx`, the mimic's position on the map,
  which is never negative, so the retry never runs.
- **Reproduction:** Sokoban's top level (`soko1-2.lua`) places two giant
  mimics as boulders at random; with the oracle, seed 2 puts one on a
  hole, and C leaves it there without drawing for a new spot.
- **Symptom:** mimic boulders can sit on Sokoban holes and other traps.
- **Fix:** test the script's coordinate (`m->coord` is random) instead of
  `m->x`, or save it before overwriting `m->x`.
- **Reported:** 2026-12-23, [NetHack#1854](https://github.com/NetHack/NetHack/issues/1854).
- **Port:** bug-compatible; the port does not retry.

### UB-011: niche corpses are always female and skip object initialization

- **Where:** `src/mklev.c`, `makeniche()`.
- **Bug:** the corpse behind iron bars in an inaccessible niche is made with
  `mkcorpstat(CORPSE, (struct monst *) 0, mkclass(S_HUMAN, 0), xx, yy + dy,
  TRUE)`. The last argument is a set of `CORPSTAT_*` flags, not a boolean;
  `TRUE` is 1, `CORPSTAT_FEMALE`, where `CORPSTAT_INIT` (8) was evidently
  meant.
- **Symptom:** the corpse is always female, and `mksobj()` skips
  `mksobj_init()`, which changes the random draws. It is not left
  uninitialized: `mksobj()` still gives it a species and its timers, and
  `mkcorpstat()` sets the species asked for and fixes up the weight.
- **Fix:** pass `CORPSTAT_INIT`.
- **Reported:** 2026-12-23, [NetHack#1855](https://github.com/NetHack/NetHack/issues/1855).
- **Upstream:** fixed on the `NetHack-5.0` branch by `b7e87b0e0` (2026-12-24,
  "fix #1855 - niche corpses are always female"), after 5.0.1.
- **Port:** bug-compatible; `makeniche()` passes `CORPSTAT_FEMALE`.

### UB-009: `makemon()` gives an `MM_EMIN` minion a `parentmid` of 0

- **Where:** `src/makemon.c`, `makemon()`, and `src/minion.c`, `newemin()`.
- **Bug:** with `MM_EMIN`, `makemon()` calls `newemin()` before it assigns
  `mtmp->m_id`, and `newemin()` copies `m_id` into `emin->parentmid`, so the
  field is 0. An aligned cleric or Angel that `makemon()` finds without an
  extension, and gives one only after the id, gets the right value.
- **Symptom:** `parentmid`, meant to detect a minion record clobbered by
  another monster's, is useless for minions summoned with `MM_EMIN`.
- **Fix:** assign `m_id` before creating the extensions.
- **Reported:** 2026-12-23, [NetHack#1856](https://github.com/NetHack/NetHack/issues/1856).
- **Port:** bug-compatible; the `MM_EMIN` path leaves `parentmid` at 0.
  `MM_EPRI` and `MM_ESHK` have the same bug (`newepri()` and `neweshk()`
  also run before the id is assigned), so temple priests and shopkeepers
  get a `parentmid` of 0 too. So does `MM_EDOG` (`newedog()`, `dog.c`), which
  `makedog()` passes for the starting pet: its `edog->parentmid` is 0. So
  do vault guards: `MM_EGD` calls `newegd()` before the id too.

### UB-024: entering an empty shop compares pointers into one buffer

- **Where:** `src/shk.c`, `u_entered_shop()`.
- **Bug:** `in_rooms(u.ux, u.uy, SHOPBASE) != in_rooms(u.ux0, u.uy0,
  SHOPBASE)` means to ask whether the hero's old and new spots are in
  different shops, but `in_rooms()` returns a pointer into its one static
  buffer. The pointers differ only when the two spots are in a different
  number of shops, so moving from one shopkeeper-less shop straight into
  another gives no message.
- **Reproduction:** by reading the code.
- **Symptom:** "This shop is deserted." can be missing.
- **Fix:** copy the first result before the second call, and compare the
  strings.
- **Reported:** 2026-12-23, [NetHack#1857](https://github.com/NetHack/NetHack/issues/1857).
- **Port:** bug-compatible: `Game::hero_entered_shop()` compares the counts.

### UB-040: entering a throne room or zoo wakes the wrong room's monsters

- **Where:** `src/hack.c`, `check_special_room()`.
- **Bug:** after the message for a court, swamp, morgue or zoo, monsters in
  the room are to wake up now and then. The loop compares `roomno`, an index
  into `svr.rooms[]`, with `levl[x][y].roomno`, which is `ROOMOFFSET` (3)
  higher.
- **Reproduction:** enter a zoo that is room 0 without stealth: its monsters
  stay asleep, while sleeping monsters in corridors get the chance to wake
  up. Entering room 3 or later wakes monsters of the room three before it.
- **Symptom:** the inhabitants don't notice the hero's arrival.
- **Fix:** compare with `roomno + ROOMOFFSET`.
- **Reported:** 2026-12-23, [NetHack#1858](https://github.com/NetHack/NetHack/issues/1858).
- **Upstream:** fixed on the `NetHack-5.0` branch by `a78b1f16e` (2026-12-24,
  "fix #1858 - entering some special rooms without stealth wakes wrong room's
  occupants"), after 5.0.1.
- **Port:** bug-compatible: `Game::check_special_room()`.

### UB-044: a blessed potion of polymorph draws its time limit twice

- **Where:** `src/potion.c`, `peffect_polymorph()`.
- **Bug:** `u.mtimedone = min(u.mtimedone, rn2(15) + 10)` passes a random draw
  to the `min()` macro, which evaluates it once to compare and again for the
  result.
- **Reproduction:** drink a blessed potion of polymorph in your own form.
- **Symptom:** two draws in the RNG trace; the new time can be longer than the
  one that was compared, and even longer than the old time.
- **Fix:** draw into a variable first.
- **Reported:** 2026-12-23, [NetHack#1859](https://github.com/NetHack/NetHack/issues/1859).
- **Upstream:** fixed on the `NetHack-5.0` branch by `2c7415561` (2026-12-24,
  "fix #1859 - potion of polymorph consumes an extra random number"), after
  5.0.1.
- **Port:** bug-compatible: `Game::potion_effects()`.

### UB-071: force-fighting marks the wrong spot after the hero is teleported

- **Where:** `src/uhitm.c`, `do_attack()`, at `atk_done`.
- **Bug:** the marker of an unseen monster goes at `u.ux + u.dx`,
  `u.uy + u.dy`, though the attack may have moved the hero.
- **Reproduction:** `F` against a monster whose reaction, or a trap, teleports
  the hero out of its sight.
- **Symptom:** an `I` appears next to the hero, where nothing is.
- **Fix:** use the spot that was attacked.
- **Reported:** 2026-12-23, [NetHack#1860](https://github.com/NetHack/NetHack/issues/1860).
- **Port:** bug-compatible: `Game::hero_attacks()`.

### UB-073: the hero is asked about level teleporters that can't work

- **Where:** `src/trap.c`, `immune_to_trap()`.
- **Bug:** for the hero it calls `mon_has_amulet(&gy.youmonst)`, which looks in
  `youmonst.minvent`; the hero's things are in `gi.invent`, so it never finds the
  Amulet.
- **Reproduction:** with the Amulet of Yendor and `paranoid_confirmation:trap`,
  walk onto a known level teleporter or teleportation trap.
- **Symptom:** "Really step into that level teleporter?", though it has no effect
  on who carries the Amulet.
- **Fix:** test `u.uhave.amulet` for the hero.
- **Reported:** 2026-12-23, [NetHack#1861](https://github.com/NetHack/NetHack/issues/1861).
- **Port:** bug-compatible: `Game::hero_is_clearly_immune_to_trap()`.

### UB-061: a question during queued commands swallows one of them

- **Where:** `src/windows.c`, `getlin()`.
- **Bug:** it answers from the queue of canned commands, but takes an entry out
  of the queue before finding that it is no key. Any question that comes up
  between two queued commands, such as naming a potion that a monster drank,
  loses the next command and leaves the rest.
- **Reproduction:** as a samurai wielding the short sword with the bow in the
  pack, fire (`f`) while a monster that just became visible quaffs an unknown
  potion, and answer "Call a dark potion:".
- **Symptom:** "wield" is lost, its argument is taken as a key to run, and the
  next command that needs a direction says "getdir: command queue had no dir?
  Program in disorder!".
- **Fix:** look with `cmdq_peek()` and take out only keys.
- **Reported:** 2026-12-23, [NetHack#1862](https://github.com/NetHack/NetHack/issues/1862).
- **Port:** bug-compatible: `Game::ask_line()`.

### UB-035: a monster burning up changes the rest of the explosion

- **Where:** `src/explode.c`, `explode()`, the loop that does the damage.
- **Bug:** when fire kills a monster that burns completely (a paper or straw
  golem) while monsters move, the code sets `adtyp = AD_RBRE` so that
  `monkilled()` leaves no corpse. `adtyp` is the damage type of the whole
  explosion and is not set back.
- **Reproduction:** have a monster's fireball reach a paper golem and, in a
  later square of the 3x3 blast, someone with scrolls.
- **Symptom:** those hit after the golem keep their scrolls and armor
  unburnt, lose no hit points more for cold resistance, and a hero who dies
  of it "died" instead of "burned".
- **Fix:** pass the type to `monkilled()` without changing `adtyp`.
- **Reported:** 2026-12-22, [NetHack#1843](https://github.com/NetHack/NetHack/issues/1843).
- **Port:** bug-compatible: `Game::explode()`.
- Fixed in NetHack 5.0.1 (`monkilled()` gets `AD_RBRE` and `adtyp` stays);
  the port does the same.

### UB-036: swapping with a pet checks the wrong square for a boulder

- **Where:** `src/hack.c`, `domove_swap_with_pet()`.
- **Bug:** `u_with_boulder = (sobj_at(BOULDER, u.ux, u.uy) != 0)` is meant to
  ask whether the hero shares their square with a boulder that the pet would
  not fit beside. `domove_core()` has already moved `u.ux` and `u.uy` to the
  pet's square; the function itself sets them back to `u.ux0` and `u.uy0` two
  lines later.
- **Reproduction:** squeeze onto a boulder's square (by having next to nothing
  in the pack), with a little dog next to the hero, and step onto the dog.
- **Symptom:** the dog swaps onto the boulder's square. With a boulder at the
  dog's square and none at the hero's, it "won't fit into the same spot that
  you're at".
- **Fix:** use `u.ux0` and `u.uy0`.
- **Reported:** 2026-12-22, [NetHack#1844](https://github.com/NetHack/NetHack/issues/1844).
- **Port:** bug-compatible: `Game::swaps_with_pet()`.

### UB-037: a nymph waits the whole delay for armor already coming off

- **Where:** `src/do_wear.c`, `stop_donning()`.
- **Bug:** for armor that the hero was already taking off, the function is to
  return how many turns were left (`result = (int) -gm.multi`), which
  `steal()` uses to shorten the theft. It calls `cancel_don()` before that,
  which sets `gm.multi` to 0, so the result is always 0.
- **Reproduction:** start to take off plate mail, and have a nymph steal it
  when it is nearly off.
- **Symptom:** taking it off for the nymph takes the full delay again, and
  animals treat the armor as if the hero had not begun with it.
- **Fix:** save `gm.multi` before calling `cancel_don()`.
- **Reported:** 2026-12-22, [NetHack#1845](https://github.com/NetHack/NetHack/issues/1845).
- **Port:** bug-compatible: `Game::stop_dressing()`.

### UB-042: a hero can only wrap itself around a long worm's tail

- **Where:** `src/uhitm.c`, `mhitm_ad_wrap()`, the part for the hero's attack.
- **Bug:** `tailmiss` is set to `!gn.notonhead`, so it is true for a hit on
  the head, or on any monster that has no tail. The following tests treat it
  as "this hit a tail".
- **Reproduction:** polymorph into a giant eel or a python and attack
  something other than a long worm's tail.
- **Symptom:** the attack never takes hold and does no damage; the message is
  "You brush against the jackal's tail."
- **Fix:** `tailmiss = gn.notonhead`.
- **Reported:** 2026-12-22, [NetHack#1846](https://github.com/NetHack/NetHack/issues/1846).
- **Port:** bug-compatible: `Game::form_wraps()`.

### UB-045: a hero never knocks anything out of a doorway

- **Where:** `src/uhitm.c`, `mhitm_knockback()`, the part that mirrors
  `test_move()` for a monster that is hit.
- **Bug:** to see whether the push is diagonal it takes the attacker's place
  from `magr->mx` and `magr->my`. When the hero attacks, `magr` is
  `&gy.youmonst`, whose coordinates are never set and stay 0.
- **Reproduction:** polymorph into something large, and hit a small monster
  that stands in a doorway with a door, from straight in front of it.
- **Symptom:** the push counts as diagonal, so it never happens.
- **Fix:** use `dx` and `dy`, which are right for the hero.
- **Reported:** 2026-12-22, [NetHack#1847](https://github.com/NetHack/NetHack/issues/1847).
- **Port:** bug-compatible: `Game::attack_knocks_back()`.

### UB-049: a hero turned grid bug can still land diagonally from a steed

- **Where:** `src/steed.c`, `landing_spot()`.
- **Bug:** a hero whose new form cannot move diagonally (a grid bug) is meant
  to land on an orthogonal spot only. The test for a diagonal direction is
  `(j % 1) != 0`, which is never true; `j % 2` is meant.
- **Reproduction:** turn into a grid bug while riding.
- **Symptom:** the hero can land diagonally from the steed.
- **Fix:** test `(j % 2) != 0`.
- **Reported:** 2026-12-22, [NetHack#1848](https://github.com/NetHack/NetHack/issues/1848).
- **Port:** bug-compatible: `Game::landing_spot()`.

### UB-054: sitting in water never wets the boots

- **Where:** `src/sit.c`, `dosit()`, at `in_water`.
- **Bug:** after checking that the boots are not water walking boots, the code
  calls `water_damage(uarm, "armor", TRUE)`, the body armor again, where
  `uarmf` is meant.
- **Reproduction:** sit in water in boots and body armor that can rust.
- **Symptom:** the armor rusts twice as often, the boots never.
- **Fix:** `water_damage(uarmf, "boots", TRUE)`.
- **Reported:** 2026-12-22, [NetHack#1849](https://github.com/NetHack/NetHack/issues/1849).
- **Upstream:** fixed on the `NetHack-5.0` branch by `ff2d50e52` (2026-12-24,
  "fix #1849 - sitting in water never wets the boots"), after 5.0.1.
- **Port:** bug-compatible: `Game::sit_in_water()`.

### UB-055: a demon cannot pray to a chaotic god

- **Where:** `src/pray.c`, `can_pray()`.
- **Bug:** the comment says a demon may pray to a chaotic god or to Moloch. The
  test is `p_aligntyp == A_LAWFUL || p_aligntyp != A_NEUTRAL`, which is true
  for all but a neutral god; the second part should be `==`. The message then
  calls every such god lawful.
- **Reproduction:** as a chaotic hero, turn into a demon and pray.
- **Symptom:** "The very idea of praying to a lawful god is repugnant to you.";
  a neutral hero may pray.
- **Fix:** `p_aligntyp == A_NEUTRAL`.
- **Reported:** 2026-12-22, [NetHack#1850](https://github.com/NetHack/NetHack/issues/1850).
- **Upstream:** fixed on the `NetHack-5.0` branch by `aaae60188` (2026-12-24,
  "fix #1850 - a demon cannot pray to a chaotic god"), after 5.0.1.
- **Port:** bug-compatible: `Game::hero_can_pray()`.

### UB-063: Demonbane may banish a demon to the Castle

- **Where:** `src/artifact.c`, `invoke_banish()`.
- **Bug:** `dest.dlevel = rn2(dunlevs_in_dungeon(&dest))` is 0 for the first
  level and never the last. `ledger_no()` of level 0 of Gehennom is that of the
  last level of the Dungeons of Doom.
- **Reproduction:** `#invoke` Demonbane near demons, outside Gehennom, until one
  goes to level 0.
- **Symptom:** the demon waits at the Castle, not "in Gehennom".
- **Fix:** add 1.
- **Reported:** 2026-12-22, [NetHack#1851](https://github.com/NetHack/NetHack/issues/1851).
- **Port:** bug-compatible: `Game::invoke_banishment()`.

### UB-031: trap missiles hit well-armored monsters more often

- **Where:** `src/trap.c`, `thitm()`.
- **Bug:** `strike = (find_mac(mon) + tlev + obj->spe <= rnd(20))` is the
  test for a miss. `thitu()` in `src/mthrowu.c` uses the same comparison
  for the hero and treats it as a miss. A lower armor class, a lower trap
  level or a worse missile therefore all make a hit more likely.
- **Reproduction:** lead monsters of armor class 10 and -5 over arrow
  traps (level 8). C hits the first on 3 rolls of 20 and the second on 18.
- **Symptom:** arrow and dart traps rarely hit unarmored monsters and
  nearly always hit heavily armored ones.
- **Fix:** strike when `find_mac(mon) + tlev + obj->spe > rnd(20)`.
- **Reported:** 2026-12-21, [NetHack#1830](https://github.com/NetHack/NetHack/issues/1830).
- **Port:** bug-compatible: `Game::missile_hits_monster()`.

### UB-028: any gold keeps a monster from flowing under a door

- **Where:** `src/monmove.c`, `stuff_prevents_passage()`.
- **Bug:** `if (typ == COIN_CLASS && obj->quan > 100L)` compares the
  object's type (`otyp`) with a class. Type 12 is `GENERIC_COIN`, which no
  real object has, so the test never succeeds. Gold pieces then fall
  through to the list of small things, which does not name them, and count
  as too big.
- **Reproduction:** a vampire carrying one gold piece next to a closed door.
- **Symptom:** it cannot turn to fog and pass under the door, although the
  test was meant to allow up to 100 gold pieces.
- **Fix:** test `obj->oclass == COIN_CLASS`, and let smaller amounts
  through.
- **Reported:** 2026-12-21, [NetHack#1831](https://github.com/NetHack/NetHack/issues/1831).
- **Upstream:** fixed on the `NetHack-5.0` branch by `07ec59ce2` (2026-12-22,
  "Any gold keeps a monster from flowing under a door"), after 5.0.1.
- **Port:** bug-compatible: `Game::belongings_prevent_passage()`.
- Partly fixed in NetHack 5.0.1: the test is `obj->oclass == COIN_CLASS`
  now, but 100 gold pieces or fewer still fall through to the list, which
  does not name gold, so any gold still keeps a monster from passing. The
  port does the same.

### UB-030: a leashed pet is not pulled to the squares beside the hero

- **Where:** `src/dogmove.c`, `dog_move()`, the leash code at its end.
- **Bug:** when the square beside the hero on the pet's side is not free,
  the code tries the neighbouring directions with `dirtocoord(&cc, j)`,
  which sets `cc` to the direction's offset (-1 to 1), and tests it as a
  position without adding the hero's. The loops
  `for (j = DIR_LEFT(i); j < DIR_RIGHT(i); j++)` also compare directions
  after they have wrapped, so for some directions they do nothing.
- **Reproduction:** leash a pet, leave it behind in a trap or eating, and
  step away so that the square next to the hero towards it is taken.
- **Symptom:** the pet stays out of the leash's reach instead of being
  pulled to another square next to the hero.
- **Fix:** add `u.ux` and `u.uy` to the offsets, and count the turns from
  `i` with `DIR_CLAMP()`.
- **Reported:** 2026-12-21, [NetHack#1832](https://github.com/NetHack/NetHack/issues/1832).
- **Port:** bug-compatible: `Game::drag_leashed_pet()`.

### UB-058: the hero cannot walk from a pit into the next one

- **Where:** `src/hack.c`, `domove_core()`, its call of `trapmove()`.
- **Bug:** `trapmove()` lets a hero in a pit move at once to a seen pit next
  to it, given as `desttrap`. Its only caller passes a null pointer.
- **Reproduction:** dig two pits side by side and walk from one to the other.
- **Symptom:** the hero first has to climb out of the pit, and then falls into
  the other; "You move into an adjacent pit." is never seen on foot.
- **Fix:** pass `t_at(x, y)`.
- **Reported:** 2026-12-21, [NetHack#1833](https://github.com/NetHack/NetHack/issues/1833).
- **Port:** bug-compatible: `Game::hero_struggles()`.

### UB-060: zapping digging from a pit opens doors and undiggable rock

- **Where:** `src/dig.c`, `adj_pit_checks()`.
- **Bug:** `ltyp = room->typ, room->flags = 0` clears the flags before they
  are tested, so `closed_door()` is never true and `W_NONDIGGABLE` is never
  set. The flags stay cleared even when no pit can be dug; under a raised
  drawbridge, `DB_MOAT` is 0, so the span becomes moat.
- **Reproduction:** in a pit, zap a wand of digging at a closed door next to
  it, or at a fountain the watch has warned about.
- **Symptom:** the door is gone and a pit is dug in the doorway, instead of
  "The foundation is too hard to dig through from this angle."; "The rock
  glows then fades." is never seen.
- **Fix:** leave the flags alone here; `dighole()` clears them.
- **Reported:** 2026-12-21, [NetHack#1834](https://github.com/NetHack/NetHack/issues/1834).
- **Port:** bug-compatible: `Game::can_dig_adjacent_pit()`.

### UB-033: any contribution makes up for a whole robbery

- **Where:** `src/shk.c`, `sellobj()`, the block for `eshkp->robbed`.
- **Bug:** `if ((eshkp->robbed -= offer < 0L)) eshkp->robbed = 0L;` parses as
  `eshkp->robbed -= (offer < 0L)`. It subtracts 0, and then clears `robbed`
  because it is not 0. Just above, `offer += cgold` adds the boolean `cgold`
  (1) and not `gltmp`, the amount of gold in the container.
- **Reproduction:** rob a shop of much, pacify the shopkeeper in a way that
  leaves `robbed` set, enter the shop and drop one gold piece.
- **Symptom:** the shopkeeper thanks the hero, and the robbery is forgotten.
- **Fix:** `if ((eshkp->robbed -= offer) < 0L)`, and `offer += gltmp`.
- **Reported:** 2026-12-21, [NetHack#1835](https://github.com/NetHack/NetHack/issues/1835).
- **Port:** bug-compatible: `Game::sell_object()`.

### UB-032: gem prices on a bill stop updating after a missing object

- **Where:** `src/shk.c`, `gem_learned()`.
- **Bug:** the loop over the bill advances `bp` at its end, but does
  `continue` when `find_oid(bp->bo_id)` finds no object. The same entry is
  then looked at again for every entry left. The comment says this should not
  happen, but `find_oid()` never finds a used up object, which is on the
  `billobjs` list that only `bp_to_obj()` searches.
- **Reproduction:** in a shop, use up an unpaid item that stays on the bill,
  then pick up an unpaid unidentified gem, so that the gem comes later on the
  bill, and identify it.
- **Symptom:** the gem keeps the price of an unidentified one.
- **Fix:** advance `bp` in the loop's header, and look objects up with
  `bp_to_obj()`.
- **Reported:** 2026-12-21, [NetHack#1836](https://github.com/NetHack/NetHack/issues/1836).
- **Port:** bug-compatible: `Game::reprice_gems()`.

### UB-097: dropping an even number of things takes no time

- **Where:** `src/do.c`, `doddrop()`.
- **Bug:** with `menustyle:traditional`, it returns the number of
  things dropped, which the caller takes for `ECMD_` flags. The flag for time is
  the lowest bit.
- **Reproduction:** `OPTIONS=menustyle:traditional`; drop two things with `D`.
- **Symptom:** no turn passes. Dropping one or three takes a turn.
- **Fix:** return `ECMD_TIME` if anything was dropped.
- **Reported:** 2026-12-21, [NetHack#1837](https://github.com/NetHack/NetHack/issues/1837).
- **Port:** bug-compatible: `Game::multi_drop_command()`.

### UB-025: objects falling with the hero and before the hero swap places

- **Where:** `src/dokick.c`, `obj_delivery()`.
- **Bug:** `if (!near_hero ^ (where == MIGR_WITH_HERO)) continue;` skips
  the wrong objects: `!near_hero` is 1 when `near_hero` is false, so
  `obj_delivery(FALSE)` delivers only what fell with the hero, and
  `obj_delivery(TRUE)` ("deliver objects traveling with player") only the
  rest.
- **Reproduction:** drop things on a down staircase until one falls, then
  follow it. `obj_delivery(FALSE)`, before `run_timers()`, leaves it on the
  migrating list, and `obj_delivery(TRUE)` places it.
- **Symptom:** objects that fell earlier arrive after the level's overdue
  timers have run, the display is drawn and the room's entry message is
  given, instead of before.
- **Fix:** drop the `!`, and change the wizard kit's
  `obj_delivery(FALSE)` in `allmain.c` (its overflow is marked
  `MIGR_WITH_HERO`, so it relies on the inversion) to
  `obj_delivery(TRUE)`.
- **Reported:** 2026-12-21, [NetHack#1838](https://github.com/NetHack/NetHack/issues/1838).
- **Port:** bug-compatible: `Game::deliver_objects()`.

### UB-026: objects that fell down stairs never scatter

- **Where:** `src/dokick.c`, `obj_delivery()`.
- **Bug:** `noscatter = (where & MIGR_WITH_HERO) != 0` treats
  `MIGR_WITH_HERO` (9) as a flag. `MIGR_STAIRS_UP` (3), `MIGR_LADDER_UP`
  (5) and `MIGR_SSTAIRS` (7) each share a bit with it, so `noscatter` is
  true for every object with a place to arrive, and the `scatter()` call is
  never reached. `MIGR_NOSCATTER` is never tested.
- **Reproduction:** drop things down a staircase and follow them: they all
  lie on the stairs.
- **Symptom:** fallen objects never spread around the stairs.
- **Fix:** test `MIGR_NOSCATTER`, and `where == MIGR_WITH_HERO` if
  objects falling with the hero should not scatter.
- **Reported:** 2026-12-21, [NetHack#1838](https://github.com/NetHack/NetHack/issues/1838).
- **Port:** bug-compatible: `Game::deliver_objects()`.

### UB-010: `des.object()` returns an object that merged into a monster's inventory

- **Where:** `src/sp_lev.c`, `create_object()` and `lspo_object()`.
- **Bug:** for an object in a monster's inventory (`des.object()` inside
  `des.monster()`'s `inventory` function), `create_object()` calls
  `mpickobj()` and ignores its result. `mpickobj()` returns 1 when
  `add_to_minv()` merged the object into a stack the monster already has
  and freed it. `create_object()` still returns the pointer, and
  `lspo_object()` pushes it to Lua. The object is only staged on
  `go.objs_deleted`, so the pointer stays readable until `dobjsfree()` runs;
  a Lua userdata that outlives that points at freed memory. A merge on the
  floor does not have the bug: `stackobj()` keeps the new object and frees
  the old stack, despite its comment.
- **Reproduction:** by reading the code; a level script such as
  `des.monster({ id = "hill orc", inventory = function()
  des.object({ id = "arrow", buc = "uncursed", spe = 0 });
  local o = des.object({ id = "arrow", buc = "uncursed", spe = 0 })
  end })`: the second arrow merges into the first, and `o` is the deleted
  object. No level script of 5.0.0 uses such a result.
- **Fix:** have `create_object()` return the stack that the object merged
  into, or null.
- **Reported:** 2026-12-20, [NetHack#1816](https://github.com/NetHack/NetHack/issues/1816).
- **Port:** bug-compatible in effect: `lspo_object()` pushes an object that
  no longer exists as one freed while the script held it (C `OBJ_LUAFREE`),
  so script methods on it see no object.
- Fixed in NetHack 5.0.1 (`create_object()` returns null when `mpickobj()`
  merged the object, and `lspo_object()` pushes no object); the port does the
  same.

### UB-003: `split_rects()` reads removed rectangles

- **Where:** `src/rect.c`, `split_rects()`.
- **Bug:** the loop `for (i = rect_cnt - 1; i >= 0; i--)` fixes its start
  before the recursive `split_rects()` calls, which remove rectangles and
  lower `rect_cnt`. Later iterations can then read `rect[i]` with
  `i >= rect_cnt`: slots that `remove_rect()` vacated by copying the last
  rectangle down, which still hold their old contents.
- **Symptom:** no crash, because `rect[]` is a fixed allocation, but room
  generation splits rectangles that are no longer in the list. The same
  loop also misses live ones: `remove_rect()` moves the last rectangle into
  the removed slot, and if the loop has already passed that slot the moved
  rectangle is never split against the new room. Free rectangles can then
  overlap rooms. A proptest found it: with seed 9047000814714325194 (core
  stream, display seed 0) C and the port both keep the free rectangle
  (51,10)-(64,20) over the room (49,13)-(55,16). `check_room()` rejects
  rooms placed there, so the cost is wasted attempts, which still change the
  RNG stream.
- **Fix:** restart the scan after a split. Bounding it by the current
  `rect_cnt` alone stops the stale reads but still skips moved rectangles.
- **Reported:** 2026-12-20, [NetHack#1817](https://github.com/NetHack/NetHack/issues/1817).
- **Port:** bug-compatible. `RectList` is a fixed array of C's `n_rects`
  entries with a count, and `remove_rect` leaves the vacated slot as C does.

### UB-021: a memory-limited Lua state cannot allocate while its collector is stopped

- **Where:** `src/nhlua.c`, `nhl_getmeminuse()` and `nhl_alloc()`.
- **Bug:** `nhl_getmeminuse()` returns `lua_gc(L, LUA_GCCOUNT) * 1024 +
  lua_gc(L, LUA_GCCOUNTB)` as `uint32_t`. Lua 5.4's `lua_gc()` (and Lua
  5.5.1's, which 5.0.1 carries) returns -1
  while the collector is stopped internally (`GCSTPGC`, which Lua sets
  around `__gc` finalizers), so the sum is -1025, which as
  `uint32_t` is over any limit, and `nhl_alloc()` refuses every
  allocation of a limited state then.
- **Reproduction:** a level script cannot show it, because the sandbox
  (`NHL_SB_SAFE`) has no `setmetatable` or `collectgarbage`. A native test
  that opens a state with `nhl_alloc()` and a memory limit, gives a table a
  `__gc` that builds a string and runs `lua_gc(L, LUA_GCCOLLECT)` sees the
  finalizer fail with "not enough memory", however little memory is in
  use. In play, the finalizers of the game's own userdata (`obj`) fail
  this way whenever Lua must allocate to call them.
- **Symptom:** allocations in finalizers fail in every script C runs with
  a memory limit; Lua turns such a failure into a warning, and the
  finalizer does not run.
- **Fix:** check `lua_gc()`'s result for -1 (or track the memory in use
  in `nhl_alloc()` from its sizes, as Lua's own allocator reports them).
- **Reported:** 2026-12-20, [NetHack#1818](https://github.com/NetHack/NetHack/issues/1818).
- **Port:** not bug-compatible. Lua needs memory to call a finalizer
  only when it has no spare call frame then, which depends on when it
  last collected, which depends on the state's total memory; the port's
  states hold different natives than C's, so the same script would fail
  in different places. The port lets allocations through while the
  collector is stopped (`nhl_getmeminuse()` reports nothing then), as C
  effectively does whenever a frame is spare: with the bug reproduced,
  one level in 15,556 (Gehennom, seed 60) lost an `obj` finalizer that C
  ran; without it, all match.

### UB-014: vaults are filled with gold twice

- **Where:** `src/mklev.c`, `makelevel()`.
- **Bug:** the vault step calls `fill_special_room()` on the new vault,
  and the end of `makelevel()` calls it on every room again ("Fill all
  special rooms now"). Nothing marks the vault as filled, so it gets a
  second `mkgold()` on every square, which merges into the first.
- **Reproduction:** any ordinary level with a vault; the RNG trace shows
  two runs of `rn1(abs(depth) * 100, 51)` per vault square.
- **Symptom:** vaults hold about twice the gold intended.
- **Fix:** set the vault's `needfill` to `FILL_NONE` after the first fill,
  or drop the first call.
- **Reported:** 2026-12-20, [NetHack#1819](https://github.com/NetHack/NetHack/issues/1819).
- **Port:** bug-compatible; `fill_rooms()` fills the vault again.

### UB-020: the Rogue level's rooms are never filled

- **Where:** `src/mklev.c`, `add_room()` and `do_room_or_subroom()`, as
  `src/extralev.c`'s `makeroguerooms()` uses them.
- **Bug:** `fill_ordinary_room()` fills only rooms whose `needfill` is
  `FILL_NORMAL`, and `makelevel()` counts only those for the bonus
  items. Themed rooms get `needfill` from the Lua script, but
  `add_room()` never sets it, so a Rogue room keeps whatever its slot of
  `svr.rooms[]` held. `savelev()` zeroes the rooms when the hero leaves a
  level, so in play that is always `FILL_NONE`.
- **Reproduction:** reach the Rogue level: its rooms have no random
  objects, gold, traps or monsters beyond the ghost's, which 3.6 put
  there. In a process that makes levels without `savelev()` in between
  (such as the oracle), the rooms instead inherit the previous level's
  values and are filled.
- **Symptom:** a nearly empty Rogue level.
- **Fix:** set `needfill = FILL_NORMAL` for the Rogue rooms (or in
  `add_room()` for ordinary rooms).
- **Reported:** 2026-12-20, [NetHack#1820](https://github.com/NetHack/NetHack/issues/1820).
- **Port:** bug-compatible: `Level::add_generated_room()` leaves
  `needfill` at 0, and the oracle zeroes C's rooms for each game, as
  `savelev()` does.

### UB-079: subrooms of subrooms are lost when a level is reloaded

- **Where:** `src/mkroom.c`, `rest_room()`.
- **Bug:** it reads a subroom into `gs.subrooms[gn.nsubroom]` and counts it
  only afterwards, so the subrooms of that subroom are read over it.
- **Reproduction:** leave a level with the themed room "Nesting rooms", which has
  a room in a room in a room, and come back (`just save-sweep` does).
- **Symptom:** rooms with each other's data after a save or a level change.
- **Fix:** count the subroom before reading its own.
- **Reported:** 2026-12-20, [NetHack#1821](https://github.com/NetHack/NetHack/issues/1821).
- **Port:** bug-compatible: `Level::restore_rooms()`.

### UB-082: flipping a level leaves the innermost rooms where they were

- **Where:** `src/sp_lev.c`, `flip_level()`.
- **Bug:** it flips each room and the subrooms of each room, but not the subrooms
  of subrooms, as the themed room "Nesting rooms" has them.
- **Reproduction:** use `#wizfliplevel` on a level with that themed room, and look
  at the room's place in the save file (the bot's wizard-mode game `Bar`, seed 42,
  of `just save-sweep`).
- **Symptom:** the map is flipped, but the innermost room's bounds are not.
- **Fix:** flip subrooms recursively.
- **Reported:** 2026-12-20, [NetHack#1821](https://github.com/NetHack/NetHack/issues/1821).
- **Port:** bug-compatible: `Game::flip_level()`.

### UB-016: a dungeon's alignment is never used

- **Where:** `src/dungeon.c`, `init_dungeon_dungeons()`, which sets
  `svd.dungeons[].flags.align`; read by `induced_align()` and by
  `makemon.c`'s `align_shift()`, which weights the choice of random
  monsters.
- **Bug:** `get_dgn_align()` returns a `D_ALIGN_*` value, an `AM_*` mask
  shifted left four bits (`D_ALIGN_CHAOTIC` is 0x10), and C stores it in
  `flags.align`, a 3-bit bitfield. Every such value has its low three bits
  clear, so the field is always 0 (`AM_NONE`). Special levels are not
  affected: their alignment comes from the dungeon's flags, masked and
  shifted back correctly.
- **Reproduction:** on an ordinary filler level of the Gnomish Mines
  (`alignment = "lawful"` in `dungeon.lua`), `induced_align(80)` draws
  `rn2(3)` for a random alignment instead of first drawing `rn2(100)` to
  pick the dungeon's, and `align_shift()` gives every monster a shift of 0.
  (Vlad's Tower does not show it: all its floors are special levels.)
- **Symptom:** altars, temples and random monsters on ordinary levels
  ignore the alignment `dungeon.lua` gives a dungeon; for the Mines,
  lawful.
- **Fix:** store `dgn_align >> 4`, or keep the `AM_*` value from the start.
- **Reported:** 2026-12-20, [NetHack#1822](https://github.com/NetHack/NetHack/issues/1822).
- **Port:** bug-compatible; `Topology::dungeon_flags_align()` returns what
  C's bitfield holds.
- Fixed in NetHack 5.0.1 (`init_dungeon_dungeons()` stores
  `(dgn_align & D_ALIGN_MASK) >> 4`); the port returns the dungeon's `AM_*`
  mask, and save files keep it.

### UB-018: non-co-aligned altars and monsters draw their alignment twice or three times

- **Where:** `src/sp_lev.c`, `sp_amask_to_amask()`, for `AM_SPLEV_NONCO`.
- **Bug:** it returns `Align2amask(noncoalignment(u.ualignbase[A_ORIGINAL]))`.
  `Align2amask()` is a macro that uses its argument up to three times
  (`x == A_NONE ? ... : x == A_LAWFUL ? ... : x + 2`), and
  `noncoalignment()` draws `rn2(2)` each time, so C draws two or three
  times and the mask can come from a different result than the test.
- **Reproduction:** the Barbarian quest goal level (`Bar-goal.lua`,
  `align="noncoaligned"` altar); with the oracle, seed 1 draws
  `noncoalignment()` twice for the altar.
- **Symptom:** the mask can come from a later draw than the one tested,
  which changes how often each alignment is chosen. For a neutral or
  chaotic hero, a second draw that is not lawful followed by a third draw
  of 1 (lawful) gives mask 3 (`1 + 2`), chaotic and neutral together, which
  is no single alignment. A lawful hero always draws three times, but gets
  chaotic or neutral as meant.
- **Fix:** store `noncoalignment()`'s result in a variable first.
- **Reported:** 2026-12-20, [NetHack#1823](https://github.com/NetHack/NetHack/issues/1823).
- **Port:** bug-compatible; `sp_amask_to_amask()` calls `noncoalignment()`
  for each use of the macro's argument.
- Fixed in NetHack 5.0.1 (`sp_amask_to_amask()` calls `noncoalignment()` once
  and keeps the result; it now draws that `rn2(2)` on every call, whatever the
  mask asks for); the port does the same.

### UB-008: `align_shift()` keeps the previous level's alignment within a turn

- **Where:** `src/makemon.c`, `align_shift()`.
- **Bug:** it caches `Is_special(&u.uz)` in statics keyed only by
  `svm.moves`, not by the level. When the hero changes level and monsters
  are generated on the new level in the same turn (falling through a trap
  door, level teleport, a new level made on arrival), the cached special
  level, or its absence, is the old level's.
- **Symptom:** monster weights in `rndmonst()` use the wrong level's
  alignment for the rest of that turn, so a different monster mix can be
  generated on arrival.
- **Fix:** also cache `u.uz` and refresh when it changes.
- **Reported:** 2026-12-20, [NetHack#1824](https://github.com/NetHack/NetHack/issues/1824).
- **Port:** bug-compatible; `DungeonState::align_shift_cache` keeps the same
  turn-only key. The oracle tests give each game distinct turns, since the C
  statics also outlive a game in one process.
- Fixed in NetHack 5.0.1 (`align_shift()` also keeps `u.uz` in a static and
  looks the level up again when it changes); the port keys its cache by turn
  and level.

### UB-034: a price change hangs with two bills on a level

- **Where:** `src/shk.c`, `alter_cost()`.
- **Bug:** the loop's step is `shkp = next_shkp(shkp, TRUE)`, which returns
  `shkp` itself again. The other loops over shopkeepers step with
  `next_shkp(shkp->nmon, TRUE)`.
- **Reproduction:** on a level with two shops (Minetown), leave one with
  things on its bill by a way that keeps the bill, take an unpaid object in the
  other and raise its value, for instance by naming it as an artifact. If the
  first shopkeeper on the level's list is not the one with the object on the
  bill, the loop never ends.
- **Symptom:** the game hangs.
- **Fix:** step with `next_shkp(shkp->nmon, TRUE)`.
- **Reported:** 2026-12-19, [NetHack#1802](https://github.com/NetHack/NetHack/issues/1802).
- **Port:** `Game::alter_price()` goes on to the next shopkeeper. A hang gives
  no output or RNG calls to match.
- Fixed in NetHack 5.0.1 (`alter_cost()` steps with `next_shkp(shkp->nmon,
  TRUE)`); the port does the same, and like C riles only the shopkeepers it
  looks at.

### UB-076: a potion breaking on the stairs can crash a punished hero's game

- **Where:** `src/ball.c`, `set_bc()`, called by `make_blinded()`
  (`src/potion.c`).
- **Bug:** `goto_level()` calls `drag_down()` while the ball and chain are off the
  map. `litter()` may then drop and break a potion whose vapours blind the hero,
  and `set_bc(0)` takes the chain off a floor where it isn't.
- **Reproduction:** while punished and not carrying the ball, take stairs down with
  a potion of blindness until the ball drags the hero and the potion breaks (the
  bot's wizard-mode game `Arc`, seed 6709, with the supplies of that seed).
- **Symptom:** "panic: remove_object: obj where=0, not on floor", and the game
  ends.
- **Fix:** skip `set_bc()` unless `uchain` is on the floor.
- **Reported:** 2026-12-19, [NetHack#1803](https://github.com/NetHack/NetHack/issues/1803).
- **Port:** the same: `Game::remove_object()` panics.
- Fixed in NetHack 5.0.1 (`make_blinded()` calls `set_bc()` only when the
  chain is on the floor); the port does the same.

### UB-077: division by zero for a known "spell" without a level

- **Where:** `src/spell.c`, `percent_success()`; also `spelltypemnemonic()`.
- **Bug:** the spell list may hold a book with level 0 (blank paper, when the
  book changed while the hero was studying it). `15 * -difficulty /
  spellev(spell)` then divides by zero.
- **Reproduction:** the bot's wizard-mode game `Mon`, seed 5276: a studied
  book is blanked before the hero finishes, then `+` lists the spells.
- **Symptom:** "Unknown spell skill, 0;", then a crash where integer division by
  zero traps (x86-64); arm64 yields 0.
- **Fix:** don't learn from a book that is no longer a spellbook.
- **Reported:** 2026-12-19, [NetHack#1804](https://github.com/NetHack/NetHack/issues/1804).
- **Port:** as C on arm64: `Game::percent_success()`.
- Fixed in NetHack 5.0.1 (`learn()` stops when the book is gone or has
  become blank paper, `book_disappears()` stops the studying, and
  `percent_success()` adds nothing for a spell without a level); the port
  does the same.

### UB-078: `#wizfliplevel` tears a shopkeeper's long worm tail off

- **Where:** `src/sp_lev.c`, `flip_level()`.
- **Bug:** a monster is handled as a priest, a shopkeeper or a long worm, but a
  shopkeeper that was polymorphed is both of the last two. The tail's squares
  on the map are flipped, its segments' positions are not.
- **Reproduction:** in wizard mode polymorph a shopkeeper into a long worm, let
  it grow a tail, flip the level with `#wizfliplevel`, and kill it.
- **Symptom:** the old tail stays on the map; once the worm is dead,
  `level.monsters[][]` points at freed memory.
- **Fix:** flip the segments of any monster with a `wormno`.
- **Reported:** 2026-12-19, [NetHack#1805](https://github.com/NetHack/NetHack/issues/1805).
- **Port:** bug-compatible until the worm is freed, when
  `Game::free_dead_monsters()` clears its squares.
- Fixed in NetHack 5.0.1 (`flip_level()` flips the segments of any monster
  with a `wormno`, after its priest or shopkeeper data); the port does the
  same, and `Game::free_dead_monsters()` no longer clears squares.

### UB-102: `selection.randline()` off the map never ends

- **Where:** `src/selvar.c`, `selection_do_randline()`.
- **Bug:** it picks the midpoint of the line at random near the middle of its
  ends, and tries again until the point is on the map. When both ends are far
  enough off the map, no try can land on it.
- **Reproduction:** a level script with
  `selection.randline(0, 0, 3000, 3000, 7)`.
- **Symptom:** the game hangs while it makes the level.
- **Fix:** clip the ends to the map first, or give up after some tries.
- **Reported:** 2026-12-19, [NetHack#1806](https://github.com/NetHack/NetHack/issues/1806).
- **Port:** bug-compatible (`Selection::random_line()`). Only the game's own
  level scripts reach it, and none gives such ends; the `lua` fuzz target runs
  with a time limit per input so that it goes on past such scripts.

### UB-066: a magic portal that a wizard wished for reads outside `dungeons[]`

- **Where:** `src/objnam.c`, `wizterrainwish()`; `src/dungeon.c`,
  `ledger_no()`.
- **Bug:** `maketrap()` leaves the destination at dungeon -1, level -1, and the
  wish says "to nowhere", but `domagicportal()` and `mlevel_tele_trap()` go
  there anyway: `ledger_no()` reads `svd.dungeons[-1]`.
- **Reproduction:** in wizard mode, wish for a "magic portal" and step off it
  and on again, or wait for a monster to enter it.
- **Symptom:** undefined; what is in memory before `dungeons[]` decides.
- **Fix:** do nothing if the destination's dungeon is -1.
- **Reported:** 2026-12-19, [NetHack#1807](https://github.com/NetHack/NetHack/issues/1807).
- **Port:** not reproduced, since it is undefined: nobody is moved.
- Fixed in NetHack 5.0.1 for the hero (`domagicportal()` says "You feel
  nostalgic for the Great Smoky Mountains." and goes nowhere); the port does
  the same. `mlevel_tele_trap()` still sends a monster there.

### UB-075: "(null) was trapped" after a fatal riding accident

- **Where:** `src/insight.c`, `status_enlightenment()`.
- **Bug:** its local `Riding` is false when the hero died in a riding accident,
  so `steedname` is null, but the line about being trapped tests `u.usteed` and
  formats `steedname` with `%s`.
- **Reproduction:** ride a steed into a bear trap, kick it until it throws the
  hero, die of the fall, and look at the final attributes.
- **Symptom:** "(null) was trapped in a bear trap."; undefined behaviour where
  `printf()` does not accept a null string.
- **Fix:** test `Riding`, as the lines around it do.
- **Reported:** 2026-12-19, [NetHack#1808](https://github.com/NetHack/NetHack/issues/1808).
- **Port:** bug-compatible: `Game::report_status()`.
- Fixed in NetHack 5.0.1 (`status_enlightenment()` names the steed when
  `steedname` is null); the port does the same.

### UB-007: `strNsubst()` can write one byte past its work buffer

- **Where:** `src/hacklib.c`, `strNsubst()`.
- **Bug:** with an empty `orig`, each match inserts the replacement and then
  copies the current character without checking the `BUFSZ - 1` limit, so
  the result can reach `BUFSZ` characters and the terminator lands at
  `workbuf[BUFSZ]`.
- **Symptom:** `strNsubst(s, "", "x", 0)` on a 200-character string
  aborts with the stack protector on macOS; without one it corrupts the
  stack.
- **Fix:** check the limit before copying the character.
- **Reported:** 2026-12-19, [NetHack#1809](https://github.com/NetHack/NetHack/issues/1809).
- **Port:** returns the `BUFSZ`-character result C computes before the
  overflowing write. The oracle test does not call C with an empty `orig`
  on long strings.
- Fixed in NetHack 5.0.1 (the character is copied only below the limit);
  the port follows.

### UB-006: `s_suffix("")` reads before its buffer

- **Where:** `src/hacklib.c`, `s_suffix()`.
- **Bug:** `*(eos(buf) - 1) == 's'` reads the byte before the static
  buffer when the name is empty.
- **Symptom:** undefined behaviour; the result depends on memory before the
  buffer.
- **Fix:** check for an empty string first.
- **Reported:** 2026-12-19, [NetHack#1810](https://github.com/NetHack/NetHack/issues/1810).
- **Port:** an empty name gets "'s". The oracle test skips the empty name.
- Fixed in NetHack 5.0.1 (an empty name is checked first, and gets
  "'s", as the port did).

### UB-098: `#saveoptions` can overwrite the game's own files

- **Where:** `src/cfgfiles.c`, `do_write_config_file()`.
- **Bug:** it opens the file that the player named with the rights of the game.
  Before it reads the file, `fopen_config_file()` checks with `access()` that the
  player may; nothing does so before it writes.
- **Reproduction:** on a game that is installed setgid, start it with
  `NETHACKOPTIONS=@` and the path of the playground's `record`, which everyone can
  read, and use `#saveoptions`.
- **Symptom:** the score file holds options.
- **Fix:** give the rights up while opening the file.
- **Reported:** 2026-12-19, privately, through the DevTeam's contact form
  (https://www.nethack.org/common/contact.html).
- **Port:** fixed, since this is no part of the game's play: the port opens the
  file with the player's rights (`unix::with_player_rights()`).
- Fixed in NetHack 5.0.1 (`do_write_config_file()` opens the file with
  `fopen_userfile()`, and `#saveoptions` is built only with `SAVECONFIG`,
  which is off by default; the port no longer has the command).

### UB-101: a failure to give up the game's rights is ignored

- **Where:** `sys/unix/unixunix.c`, `child()`, and `sys/unix/unixmain.c`,
  `chdirx()`: `(void) setgid(getgid()); (void) setuid(getuid());`.
- **Bug:** neither checks whether the calls worked. If one fails, as `setuid()`
  can where a resource limit stops it, `child()` runs the shell or the mailer
  with the rights of a setuid or setgid game, and `chdirx()` plays on with them
  in a directory that the player chose with `-d`.
- **Reproduction:** none simple: it needs `setuid()` to fail for an installed
  setuid game, for example on a system that counts processes per user against
  `RLIMIT_NPROC` in `setuid()`.
- **Symptom:** a shell (`!`) or mailer with the game's rights.
- **Fix:** check both calls, and stop if either fails.
- **Reported:** 2026-12-19, privately, through the DevTeam's contact form
  (https://www.nethack.org/common/contact.html).
- **Port:** fixed, since this is no part of the game's play: the child is not
  run (`unix::give_up_privileges()`, so the command reports its failure) and the
  program stops (`unix::give_up_own_privileges()`).
- Fixed in NetHack 5.0.1 (`hackperm.c:nh_surrender_privs()` checks the
  switch: `child()` exits without running anything and `chdirx()` panics, and
  `chdirx()` gives the rights up whether or not `SECURE` is defined).

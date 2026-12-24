#!/usr/bin/env python3
"""Plays the C tty game and the port side by side on a terminal, and compares
their screens.

Both run in a pseudo-terminal of 80 by 24 in reference/tty-playground, as the
same player with the same options, and get the same keys: the start of a game,
then random keys of every kind. scripts/fixed-seed.c makes both read the same
random seed. After each key, the screens must be the same: the text, the colors
and attributes, and the cursor.

usage: compare-tty.py [--keys N] [--options-file FILE] [--restore] [--keep]
                      [--mail] [--bytes] [--end] [--var] [--arguments ARGUMENTS]
                      [--installed C_GAME PORT_GAME PLAYGROUND FILES] SESSION...

Each SESSION is a number, which chooses the seed and the keys. A difference
leaves both programs' output and screens in reference/tty-compare/SESSION.
With --options-file, both read FILE as the player's options file. With
--restore, each game ends by saving, and then C and the port each go on with
the game that C saved, for as many keys again. With --mail, mail comes to the
player's mailbox when the game starts, and the hero waits for the daemon, which
only C's Linux build has. With --keep, the screens of sessions that match stay
too. With --installed, the games are those given, as installed, such as a
distribution's package and the port beside it. With --var, C is the VAR_PLAYGROUND build of `just reference-build-var`
and the port is installed as Homebrew installs C, with the files that games
change in reference/tty-var. With --bytes, the bytes that each program writes to the terminal must be
the same as well, not just the screens they make (ADR 0005's tty byte stream),
but for the build's date and commit. With --end, each game ends by quitting,
through the questions of the end to the list of scores (not with --restore).
With --arguments, both programs get ARGUMENTS, split as a shell would, in place
of the usual -u and the session's name; {name} in them stands for that name.
"""

import argparse
import difflib
import re
import os
import pty
import random
import select
import shlex
import shutil
import signal
import struct
import subprocess
import sys
import time
import fcntl
import termios
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))
LANE = "macos" if sys.platform == "darwin" else "linux"
C_GAME = ROOT / f"reference/build/{LANE}-NetHack-5.0.1/src/nethack"
PLAYGROUND = ROOT / "reference/tty-playground"
PORT_GAME = PLAYGROUND / "nethack-rs"
# Where games keep the files that they change: the playground, or with --var,
# the directory of C's VAR_PLAYGROUND.
FILES = PLAYGROUND
# The programs' arguments, if not the usual -u NAME (--arguments).
ARGUMENTS: list[str] | None = None
OUTPUT = ROOT / "reference/tty-compare"
SEEDING = OUTPUT / ("fixed-seed.dylib" if sys.platform == "darwin" else "fixed-seed.so")
OPTIONS = "OPTIONS=!tutorial,!splash_screen,!legacy,!autopickup,suppress_alert:5.0.0\n"
ROWS, COLUMNS = 24, 80
# How long the screen must stay the same before the next key, and at most.
QUIET, PATIENCE = 0.25, 10
# Keys of every kind, with how often each comes.
KEYS = (
    [(key, 6) for key in "hjklyubn"]
    + [(key, 2) for key in "HJKLYUBN.s,:<>"]
    + [(key, 1) for key in "iIdDeEqrwWtTPRaAzZfFoc#xX@^_\\/;`$+-=?&OS"]
    + [("\x1b", 4), (" ", 6), ("\r", 4), ("\x10", 1), ("\x04", 1), ("\x14", 1)]
    + [(key, 1) for key in "abcdefgABC0123456789*"]
)


def keys_for(session: int, count: int) -> list[bytes]:
    """The keys of a session: start a game as chosen, then random keys."""
    rng = random.Random(session)
    chosen, weights = zip(*KEYS)
    start = [b"y", b"y", b" ", b" "]
    return start + [key.encode() for key in rng.choices(chosen, weights, k=count)]


# The build date and the commit, which differ between any two builds.
# A menu may cover the end of the date.
BUILD = re.compile(
    rb"[A-Z][a-z]{2} [ 0-9]\d \d{4} \d\d:\d\d:\d\d|\([0-9a-f]{40}\)|(?<=built )[A-Z][a-z]{0,2}( [ 0-9]?\d?)?"
)


def render(screen) -> str:
    """The screen's text, with each change of style marked, and the cursor."""
    lines = []
    for y in range(screen.lines):
        row, out, last = screen.buffer[y], [], None
        for x in range(screen.columns):
            cell = row[x]
            # Older pyte has no blink.
            blink = getattr(cell, "blink", False)
            style = (cell.fg, cell.bg, cell.bold, cell.reverse, cell.underscore, blink)
            if style != last:
                out.append("{" + ",".join(str(part) for part in style) + "}")
                last = style
            out.append(cell.data)
        lines.append("".join(out).rstrip())
    lines.append(f"cursor {screen.cursor.x},{screen.cursor.y}")
    text = "\n".join(lines).encode()
    return BUILD.sub(b"<build>", text).decode()


def player_files(session: int) -> list[Path]:
    """The files of a session's player in the playground: level files, the
    lock and saved games."""
    prefixes = [f"{os.getuid()}tty{session}"]
    # -D plays as "wizard".
    if ARGUMENTS and "-D" in ARGUMENTS:
        prefixes.append(f"{os.getuid()}wizard")
    files = [path for path in FILES.iterdir() if path.name.startswith(tuple(prefixes))]
    return files + [path for prefix in prefixes for path in (FILES / "save").glob(f"{prefix}*")]


def play(
    program: Path,
    session: int,
    keys: list[bytes],
    home: Path,
    options: str,
    save: bytes | None = None,
) -> tuple[list[str], bytes]:
    """Runs `program` with `keys`: the screen after each key, and its output.
    With `save`, the player has that saved game."""
    import pyte  # noqa: PLC0415 (only the comparison needs it)

    shutil.rmtree(home, ignore_errors=True)
    home.mkdir(parents=True)
    (home / ".nethackrc").write_text(options)
    (home / "seed").write_bytes(session.to_bytes(8, "little"))
    name = f"tty{session}"
    for leftover in player_files(session):
        leftover.unlink()
    if save is not None:
        (FILES / "save" / f"{os.getuid()}{name}{COMPRESSED}").write_bytes(save)
    preload = "DYLD_INSERT_LIBRARIES" if sys.platform == "darwin" else "LD_PRELOAD"
    environment = {
        "TERM": "xterm-256color",
        "HOME": str(home),
        "USER": name,
        "PATH": "/usr/bin:/bin",
        "LANG": "C",
        preload: str(SEEDING),
        "NETHACK_SEED_FILE": str(home / "seed"),
        "MAIL": str(home / "mailbox"),
    }
    (home / "mailbox").write_bytes(b"")
    pid, terminal = pty.fork()
    if pid == 0:
        if ARGUMENTS is None:
            arguments = [f"-u{name}"]
        else:
            arguments = [a.replace("{name}", name) for a in ARGUMENTS]
        os.execve(str(program), [str(program), *arguments], environment)
    fcntl.ioctl(terminal, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLUMNS, 0, 0))
    screen = pyte.Screen(COLUMNS, ROWS)
    stream = pyte.ByteStream(screen)
    output = bytearray()

    def settle() -> bool:
        """Reads until the program is quiet; false if it has ended."""
        give_up = time.time() + PATIENCE
        while time.time() < give_up:
            ready, _, _ = select.select([terminal], [], [], QUIET)
            if not ready:
                return True
            try:
                data = os.read(terminal, 65536)
            except OSError:
                return False
            if not data:
                return False
            output.extend(data)
            stream.feed(data)
        return True

    screens = []
    # A program's first output can be slow, as on its first run after an install.
    ready, _, _ = select.select([terminal], [], [], PATIENCE)
    alive = bool(ready) and settle()
    for key in keys:
        if not alive:
            break
        if key == MAIL:
            # A second later, so that the mailbox's time has changed.
            time.sleep(1.1)
            with open(home / "mailbox", "ab") as mailbox:
                mailbox.write(b"From someone\nSubject: hello\n\nhello\n")
            screens.append(render(screen))
            continue
        try:
            os.write(terminal, key)
        except OSError:
            break
        alive = settle()
        screens.append(render(screen))
    os.close(terminal)
    for _ in range(50):
        if os.waitpid(pid, os.WNOHANG)[0]:
            break
        time.sleep(0.1)
    else:
        os.kill(pid, signal.SIGKILL)
        os.waitpid(pid, 0)
    return screens, bytes(output)


# The playground's files that a game adds to, which each game must find as
# the other did.
SHARED = ("record", "logfile", "xlogfile", "livelog", "paniclog")
# How saved games end, as each system's hints compress them.
COMPRESSED = ".Z" if sys.platform == "darwin" else ".gz"
# Instead of a key: the mail comes.
MAIL = b"<mail>"
# What saves a game, after leaving any prompt or menu.
SAVE = [b"\x1b", b"\x1b", b"\x1b", b"S", b"y"]
# What ends it, then goes through the questions and screens of the end, down
# to the list of scores.
END = [b"\x1b", b"\x1b", b"\x1b", b"#", b"q", b"u", b"i", b"t", b"\r", b"y", b"q"] + [b" "] * 8


def first_difference(c_output: bytes, port_output: bytes) -> str:
    """Where two byte streams first differ, with the bytes around it."""
    at = next(
        (i for i, (a, b) in enumerate(zip(c_output, port_output)) if a != b),
        min(len(c_output), len(port_output)),
    )
    start = max(0, at - 60)
    return (
        f"byte {at} of {len(c_output)} (C) and {len(port_output)} (port)\n"
        f"c:    {c_output[start:at + 60]!r}\n"
        f"rust: {port_output[start:at + 60]!r}"
    )


def compare(
    session: int,
    count: int,
    options: str,
    restore: bool,
    mail: bool,
    keep: bool,
    as_bytes: bool = False,
    end: bool = False,
) -> str:
    keys = keys_for(session, count)
    if mail:
        # Searches, which monsters may cut short, until well past 50 turns:
        # the daemon comes when the hero next acts.
        keys[4:4] = [MAIL] + [b"\x1b", b"\x1b", b"2", b"0", b"s"] * 8
    place = OUTPUT / str(session)
    before = {name: (FILES / name).read_bytes() for name in SHARED if (FILES / name).exists()}

    def put_back() -> None:
        for name in SHARED:
            if name in before:
                (FILES / name).write_bytes(before[name])
            else:
                (FILES / name).unlink(missing_ok=True)

    if restore:
        keys += SAVE
    elif end:
        keys += END
    # One home for both, since messages can name it.
    home = place / "home"
    c_screens, c_output = play(C_GAME, session, keys, home, options)
    saved = FILES / "save" / f"{os.getuid()}tty{session}{COMPRESSED}"
    c_save = saved.read_bytes() if saved.exists() else None
    put_back()
    port_screens, port_output = play(PORT_GAME, session, keys, home, options)
    put_back()
    if restore and c_save is not None:
        more = [b" "] * 3 + keys_for(session + 100000, count)[4:]
        keys += more
        for screens, output, program, side in (
            (c_screens, c_output, C_GAME, "c"),
            (port_screens, port_output, PORT_GAME, "rust"),
        ):
            # Each side's screens of its own game stay, then those of C's save.
            pad = len(keys) - len(more) - len(screens)
            screens.extend(["<ended>"] * pad)
            restored, restored_output = play(program, session, more, home, options, c_save)
            screens.extend(restored)
            put_back()
            if side == "c":
                c_output += restored_output
            else:
                port_output += restored_output
    for leftover in player_files(session):
        leftover.unlink()
    if FILES != PLAYGROUND:
        stray = [p.name for p in PLAYGROUND.rglob("*") if p.name.startswith(f"{os.getuid()}tty")]
        if stray:
            return f"differs {session}: files in the game's own directory: {stray}"
    for at, (c_screen, port_screen) in enumerate(zip(c_screens, port_screens)):
        if c_screen != port_screen:
            break
    else:
        same_bytes = BUILD.sub(b"<build>", c_output) == BUILD.sub(b"<build>", port_output)
        if len(c_screens) == len(port_screens) and as_bytes and not same_bytes:
            for side, output in (("c", c_output), ("rust", port_output)):
                (place / side).mkdir(parents=True, exist_ok=True)
                (place / side / "output").write_bytes(output)
            (place / "keys").write_bytes(b"".join(keys))
            difference = first_difference(
                BUILD.sub(b"<build>", c_output), BUILD.sub(b"<build>", port_output)
            )
            return f"differs {session} in bytes, with the same screens: {place}\n{difference}"
        if len(c_screens) == len(port_screens):
            if keep:
                (place / "c").mkdir(parents=True, exist_ok=True)
                (place / "c" / "screens").write_text("\n\n".join(c_screens))
                (place / "c" / "output").write_bytes(c_output)
            else:
                shutil.rmtree(place, ignore_errors=True)
            what = " and bytes" if as_bytes else ""
            return f"same {session}: {len(c_screens)} screens{what}"
        at = min(len(c_screens), len(port_screens))
    (place / "c").mkdir(parents=True, exist_ok=True)
    (place / "rust").mkdir(parents=True, exist_ok=True)
    (place / "c" / "output").write_bytes(c_output)
    (place / "rust" / "output").write_bytes(port_output)
    (place / "c" / "screens").write_text("\n\n".join(c_screens))
    (place / "rust" / "screens").write_text("\n\n".join(port_screens))
    (place / "keys").write_bytes(b"".join(keys))
    before = c_screens[at - 1] if at else ""
    c_screen = c_screens[at] if at < len(c_screens) else "<ended>"
    port_screen = port_screens[at] if at < len(port_screens) else "<ended>"
    difference = "\n".join(
        difflib.unified_diff(c_screen.split("\n"), port_screen.split("\n"), "c", "rust", lineterm="", n=0)
    )
    return (
        f"differs {session} after key {at} ({keys[at]!r}): {place}\n"
        f"{difference}\n--- the screen before:\n{before}"
    )


def main() -> None:
    global ARGUMENTS, C_GAME, PLAYGROUND, PORT_GAME, FILES
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--keys", type=int, default=300)
    parser.add_argument("--options-file", type=Path)
    parser.add_argument("--restore", action="store_true")
    parser.add_argument("--mail", action="store_true")
    parser.add_argument("--keep", action="store_true", help="keep the screens of sessions that match")
    parser.add_argument("--bytes", action="store_true", help="compare the bytes written too")
    parser.add_argument(
        "--end", action="store_true", help="end each game by quitting, down to the scores"
    )
    parser.add_argument(
        "--var",
        action="store_true",
        help="play C's VAR_PLAYGROUND build and the port installed with --var",
    )
    parser.add_argument("--arguments", help="the programs' arguments, in place of -u NAME")
    parser.add_argument("sessions", type=int, nargs="+")
    parser.add_argument(
        "--installed",
        nargs=4,
        metavar=("C_GAME", "PORT_GAME", "PLAYGROUND", "FILES"),
        help="compare an installed C game and the port installed beside it, with"
        " their playground and the directory of the files that games change",
    )
    args = parser.parse_args()
    if args.arguments is not None:
        ARGUMENTS = shlex.split(args.arguments)
    if args.installed:
        C_GAME, PORT_GAME, PLAYGROUND, FILES = (Path(p) for p in args.installed)
    if args.var:
        C_GAME = ROOT / f"reference/build/{LANE}-NetHack-5.0.1-var/src/nethack"
        PLAYGROUND = ROOT / "reference/tty-playground-var"
        PORT_GAME = PLAYGROUND / "nethack-rs"
        FILES = ROOT / "reference/tty-var"
    options = args.options_file.read_text() if args.options_file else OPTIONS
    OUTPUT.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        ["cc", "-shared" if sys.platform != "darwin" else "-dynamiclib", "-o", str(SEEDING),
         str(ROOT / "scripts/fixed-seed.c")] + ([] if sys.platform == "darwin" else ["-ldl"]),
        check=True,
    )
    # One at a time: the C game knows one playground, and waits for others there.
    failed = 0
    for session in args.sessions:
        result = compare(
            session,
            args.keys,
            options,
            args.restore,
            args.mail,
            args.keep,
            args.bytes,
            args.end,
        )
        print(result, flush=True)
        failed += not result.startswith("same")
    print(f"Same screens in {len(args.sessions) - failed} of {len(args.sessions)} sessions")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()

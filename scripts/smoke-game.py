#!/usr/bin/env python3
"""Plays an installed game on a terminal: starts a new game, saves it, then
starts again, restores it and saves it again. Then it starts a game as
another player who chooses the character from the menus, and changes the
terminal's size while the first menu is up (UB-120). It fails unless each start
reaches the map and each save leaves a saved game. For the standalone build's
check in CI, which has no C game to compare with.

    smoke-game.py [PLAYGROUND]

Without PLAYGROUND, it plays where `just install` puts the game by default.
"""

import glob
import os
import pty
import re
import select
import signal
import struct
import sys
import tempfile
import time

import fcntl
import termios

ESCAPES = re.compile(rb"\x1b(\[[0-9;?]*[ -/]*[@-~]|[()][0-9A-Za-z]|.)")
NAME = "smoke"


def play(game, home, answers, until, name=NAME, resize_on=None):
    """Runs the game, answering what it shows, until `until` is seen in what it
    printed after the map appeared and the game ends. Returns its output. The
    first time `resize_on` is on the screen, the terminal grows instead of an
    answer."""
    pid, terminal = pty.fork()
    if pid == 0:
        environment = {
            "HOME": home,
            "PATH": "/usr/bin:/bin",
            "TERM": "xterm-256color",
            "LANG": "C",
            "USER": name,
        }
        os.execve(game, [game, "-u", name], environment)
    fcntl.ioctl(terminal, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
    output = b""
    pending = b""
    deadline = time.time() + 120
    saved = False
    while time.time() < deadline:
        ready, _, _ = select.select([terminal], [], [], 1)
        if ready:
            try:
                data = os.read(terminal, 65536)
            except OSError:
                break
            if not data:
                break
            output += data
            pending += ESCAPES.sub(b" ", data)
            continue
        # Quiet for a second: answer what is on the screen.
        text = pending.decode("latin-1")
        if resize_on and re.search(resize_on, text):
            fcntl.ioctl(terminal, termios.TIOCSWINSZ, struct.pack("HHHH", 30, 100, 0, 0))
            os.kill(pid, signal.SIGWINCH)
            resize_on = None
            pending = b""
            continue
        for pattern, keys in answers:
            if re.search(pattern, text):
                os.write(terminal, keys)
                pending = b""
                break
        else:
            if "Dlvl:" in output.decode("latin-1") and not saved:
                os.write(terminal, b"S")
                saved = True
                pending = b""
    os.close(terminal)
    _, status = os.waitpid(pid, 0)
    text = ESCAPES.sub(b" ", output).decode("latin-1")
    if until not in text:
        sys.exit(f"smoke-game: no {until!r} in what the game showed:\n{text[-2000:]}")
    if os.WEXITSTATUS(status) != 0:
        sys.exit(f"smoke-game: the game ended with status {os.WEXITSTATUS(status)}")
    return text


def main():
    if len(sys.argv) > 2:
        sys.exit(__doc__)
    if len(sys.argv) == 2:
        playground = os.path.abspath(sys.argv[1])
    elif sys.platform == "darwin":
        playground = os.path.expanduser("~/nethackdir")
    else:
        playground = os.path.expanduser("~/nh/install/games/lib/nethackdir")
    game = os.path.join(playground, "nethack")
    answers = [
        (r"Shall I pick", b"y"),
        (r"Is this ok\?", b"y"),
        (r"tutorial", b"n"),
        (r"Really save\?", b"y"),
        (r"--More--", b" "),
    ]
    with tempfile.TemporaryDirectory() as home:
        saves = os.path.join(playground, "save", f"{os.getuid()}{NAME}*")
        if glob.glob(saves):
            sys.exit(f"smoke-game: {saves} is there before the game")
        play(game, home, answers, "welcome to NetHack")
        if not glob.glob(saves):
            sys.exit("smoke-game: saving left no saved game")
        play(game, home, answers, "welcome back to NetHack")
        if not glob.glob(saves):
            sys.exit("smoke-game: saving the restored game left no saved game")
        # Each menu takes its preselected "Random".
        chooses = [(r"Shall I pick", b"n"), (r"Pick an? ", b"\r")] + answers[1:]
        name = f"{NAME}menu"
        if glob.glob(os.path.join(playground, "save", f"{os.getuid()}{name}*")):
            sys.exit(f"smoke-game: a saved game of {name} is there before the game")
        play(game, home, chooses, "welcome to NetHack", name, r"Pick a role")
    print("smoke-game: played, saved, restored and saved again; chose from menus")


if __name__ == "__main__":
    main()

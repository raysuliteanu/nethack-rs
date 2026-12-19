#!/usr/bin/env python3
"""Plays an installed game on a terminal: starts a new game, saves it, then
starts again, restores it and saves it again. It fails unless each start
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
import struct
import sys
import tempfile
import time

import fcntl
import termios

ESCAPES = re.compile(rb"\x1b(\[[0-9;?]*[ -/]*[@-~]|[()][0-9A-Za-z]|.)")
NAME = "smoke"


def play(game, home, answers, until):
    """Runs the game, answering what it shows, until `until` is seen in what it
    printed after the map appeared and the game ends. Returns its output."""
    pid, terminal = pty.fork()
    if pid == 0:
        environment = {
            "HOME": home,
            "PATH": "/usr/bin:/bin",
            "TERM": "xterm-256color",
            "LANG": "C",
            "USER": NAME,
        }
        os.execve(game, [game, "-u", NAME], environment)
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
    print("smoke-game: played, saved, restored and saved again")


if __name__ == "__main__":
    main()

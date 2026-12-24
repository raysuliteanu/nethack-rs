#!/usr/bin/env python3
"""Moves games and bones between the C tty game and Rust, and compares them.

The C game is the one that players have (`just reference-build`), run in a
pseudo-terminal, not the patched library of the other comparisons. Its random
numbers come from the system, so its games cannot be replayed. Instead, each
file that either program wrote is restored and saved at once by both, and the
two new files must have the same meaning: all but the pointers, the padding and
the time that has been played.

Each game goes C, Rust, C, Rust, and so on, with some play before each save.
Then a hero of C dies and one of Rust finds the bones, and the other way round.
"""

import argparse
import concurrent.futures
import fcntl
import importlib
import os
import pty
import random
import re
import select
import shutil
import signal
import struct
import sys
import tempfile
import termios
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.dont_write_bytecode = True
sessions = importlib.import_module("replay-sessions")

ROOT = sessions.ROOT
TTY_GAME = ROOT / f"reference/build/{sessions.LANE}-NetHack-5.0.1/src/nethack"
# The C game reads its sysconf only from here (scripts/build-reference.sh).
SYSCONF = ROOT / "reference/tty-playground/sysconf"
OPTIONS = "align:neutral,gender:female,!legacy,!tutorial,!splash_screen,!autopickup,suppress_alert:5.0.0"
TROUBLE = re.compile(
    r"trickery|mismatch|incompatib|disorder|unusable|outdated|Error |panic|Cannot|Unable"
)
# How to answer what either program asks; the first that fits counts.
ANSWERS = [
    (r"keep the save file", b"n"),
    (r"Get bones\?|Unlink bones\?|Save bones\?|Replace it\?|Really save\?", b"y"),
    (r"Do you want (to see|your|an)", b"n"),
    (r"Call [^\n]*:", b"\x1b"),
    (r"--More--|\(end\)|\(\d+ of \d+\)|Hit (space|return)", b"\n"),
]
# How long the C game must be silent, in seconds, to be waiting for a key: after
# it has shown something, and else.
QUIET = 0.1
SILENCE = 2
# How long it must be silent before it gets a command rather than an answer:
# busy, it can be silent for longer than QUIET, and take a key meant for later.
COMMAND_QUIET = 0.3
PLAYTIME = struct.calcsize("<q14s")


class Stuck(Exception):
    """A program did not do what its keys should make it do."""


def answer(text, dies):
    """The key for the question at the end of `text`, if there is one; whether
    the hero `dies` is up to the caller."""
    if re.search(r"Die\?[^\n]{0,60}$", text):
        return b"y" if dies else b"n"
    for pattern, key in ANSWERS:
        if re.search(rf"({pattern})[^\n]{{0,60}}$", text):
            return key
    return None


def play_tty(playground, commands, log, dies=False):
    """Runs the C game until it ends, and returns what it showed.

    `commands` are given one at a time, when the game waits for a key and asks
    nothing; one can be a function of the text so far.
    """
    environment = {
        "TERM": "xterm",
        "HOME": str(playground),
        "NETHACKOPTIONS": OPTIONS,
        "PATH": "/usr/bin:/bin",
        "LANG": "C",
        "TZ": "UTC",
    }
    process, screen = pty.fork()
    if process == 0:
        os.chdir(playground)
        arguments = [TTY_GAME, "-d", playground, "-D", "-pVal", "-rhum"]
        os.execve(TTY_GAME, arguments, environment)
    fcntl.ioctl(screen, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
    commands = list(commands)
    # `new` is what it has shown since the last key, so that a question that
    # comes in parts is still seen whole.
    text, new = "", ""
    asked = heard = time.monotonic()
    deadline = asked + 120
    try:
        while time.monotonic() < deadline:
            if select.select([screen], [], [], QUIET)[0]:
                try:
                    output = os.read(screen, 65536)
                except OSError:
                    break  # It has ended.
                if not output:
                    break
                output = re.sub(rb"\x1b\[[0-9;?]*[A-Za-z]|\x1b[()][0-9A-Z]", b"\n", output)
                new += output.decode("latin-1").replace("\r", "")
                heard = time.monotonic()
                continue
            # Without any answer yet it may still be busy, or the key does nothing.
            if not new and time.monotonic() - asked < SILENCE:
                continue
            key = answer(new.rstrip(), dies)
            if key is None:
                if time.monotonic() - heard < COMMAND_QUIET:
                    continue
                if not commands:
                    # It may take a while to compress the save file.
                    if time.monotonic() - asked < 5 * SILENCE:
                        continue
                    raise Stuck(f"the C game waits: {(text + new)[-300:]!r}")
                key = commands.pop(0)
                if callable(key):
                    key = key(text + new)
            text, new = text + new, ""
            os.write(screen, key)
            asked = time.monotonic()
        else:
            raise Stuck(f"the C game hangs: {text[-300:]!r}")
        text += new
        status = os.waitpid(process, 0)[1]
        process = 0
        if status != 0:
            raise Stuck(f"the C game ended with status {status}: {text[-300:]!r}")
    finally:
        if process:
            os.kill(process, signal.SIGKILL)
            os.waitpid(process, 0)
        os.close(screen)
        log.write_text(text, encoding="utf-8")
    check_trouble("the C game", text)
    return text


def check_trouble(who, text):
    """Fails if a program complained."""
    if "Unable to uncompress" in text:
        raise sessions.ProgramFailed
    trouble = TROUBLE.search(text)
    if trouble:
        near = text[max(0, trouble.start() - 80) : trouble.end() + 80]
        raise sessions.Difference(f"{who} complains: {near!r}")


def play_rust(playground, keys, output, when):
    """Runs Rust with `keys`, which also answer what it asks; returns the trace."""
    output.mkdir()
    script = output / "keys"
    script.write_bytes(keys)
    command = [ROOT / "target/debug/replay", "--seed", "7", "--role", "Val"]
    command += ["--race", "hum", "--gender", "fem", "--align", "neu"]
    command += ["--wizard", "--prompts", "--time", str(when), "--playground", playground]
    sessions.run([*command, script, output], output / "log", {"TZ": "UTC"})
    trace = (output / "trace.jsonl").read_text(encoding="utf-8")
    check_trouble("Rust", " ".join(re.findall(r'"text":"([^"]*)"', trace)))
    died = re.search(r'"query":"Die\?","choices":"yn","answer":121', trace)
    if '"event":"script_end"' in trace and b"S" in keys and not died:
        raise Stuck(f"Rust did not end; see {output}")
    return trace


def tty_commands(random_source, count):
    """Things to do in wizard mode, which leave much to save."""
    moves = [bytes([c]) for c in b"hjklyubnhjklyubns"]
    things = ["2 oil lamps", "cursed bag of holding", "statue of a newt", "3 slime molds",
              "blessed spellbook of sleep", "egg", "tin of spinach", "chest", "leash",
              "7 cursed +2 daggers named Sting", "corpse of a wraith"]
    monsters = ["newt", "shopkeeper", "long worm", "tame kitten", "vampire", "giant mimic",
                "aligned cleric", "ghost", "yellow light", "peaceful watchman"]
    commands = []
    for _ in range(count):
        kind = random_source.randrange(12)
        if kind == 0:
            commands += [b"\x16", b"%d\n" % random_source.randrange(1, 30)]
        elif kind == 1:
            commands += [b"\x17", random_source.choice(things).encode() + b"\n"]
        elif kind == 2:
            commands += [b"\x07", random_source.choice(monsters).encode() + b"\n"]
        elif kind == 3:
            commands.append(b"9s")
        else:
            commands.append(random_source.choice(moves))
    return commands


def drops_dead(text):
    """The command that makes the hero zap themselves with the last wand."""
    letters = re.findall(r"([a-zA-Z]) - [^\n]*\bwand\b", text)  # "an oak wand"
    if not letters:
        raise Stuck("no wand of death")
    return b"z" + letters[-1].encode() + b"."


def skip_messages(save, at):
    """Where the list of messages at `at` ends: each has its length before it,
    and -1 ends the list."""
    while (length := struct.unpack_from("<i", save, at)[0]) != -1:
        at += 4 + length
    return at + 4


def check_file(playground, directory, what):
    """Lets both programs restore the save file and save at once, and compares."""
    copies = {}
    for who in ("c", "rust"):
        copies[who] = directory / f"{what}-{who}"
        shutil.copytree(playground, copies[who], symlinks=True)
    when = int(time.time())
    text = play_tty(copies["c"], [b"S"], directory / f"{what}-c.txt")
    output = directory / f"{what}-rust-out"
    play_rust(copies["rust"], b"nSy", output, when)
    meaning = bytearray((output / "saved-meaning").read_bytes())
    lines = (output / "saved-parts").read_text().splitlines()
    parts = [(int(at), part) for at, part in (line.split(" ", 1) for line in lines)]
    # After the hero come when the game began, how long it has been played, and
    # since when the clock runs.
    hero = next(at for at, part in parts if part.endswith("::Hero")) + 2760
    time_played = slice(hero + 14, hero + 14 + PLAYTIME)
    meaning[time_played] = bytes(PLAYTIME)
    if "Hallu" in text:
        # What the hero sees of the map is random; it is the first field.
        for at in (at for at, part in parts if part.endswith("::SavedPlace")):
            meaning[at : at + 4] = bytes(4)
    c_save, rust_save = (sessions.save_file(copies[who]) for who in ("c", "rust"))
    if c_save is None or rust_save is None:
        raise Stuck(f"{what}: no new save file")
    # The messages that a terminal remembers are no part of the game.
    start = next(at for at, part in parts if part == "message history")
    end = next(at for at, part in parts if part == "chronicle")
    c_save = c_save[:start] + rust_save[start:end] + c_save[skip_messages(c_save, start) :]
    sessions.compare_saves(c_save, rust_save, bytes(meaning), parts, what)
    for who in copies.values():
        shutil.rmtree(who)


def exchange_saves(seed, directory):
    """Moves one game back and forth; returns how many files were compared."""
    source = random.Random(seed)
    playground = sessions.new_playground(directory / "saves")
    checked = 0
    for turn in range(6):
        what = f"save-{turn + 1}"
        if turn % 2 == 0:
            commands = [*tty_commands(source, 25), b"\x1b", b"S"]
            play_tty(playground, commands, directory / f"{what}.txt")
        else:
            # No "y", which would also mean that the hero dies.
            moves = bytes(source.choice(b"hjklubns") for _ in range(60))
            play_rust(playground, b"n" + moves + 4 * b"\x1b" + b"Sy", directory / what, int(time.time()))
        if sessions.save_file(playground) is None:
            if turn == 0:
                raise Stuck("the first session left no save file")
            break  # The hero has died.
        check_file(playground, directory, what)
        checked += 1
    return checked


def exchange_bones(directory):
    """Lets each program find the bones of the other's hero."""
    when = int(time.time())
    playground = sessions.new_playground(directory / "c-bones")
    play_tty(
        playground,
        [b"\x17", b"wand of death\n", drops_dead],
        directory / "c-dies.txt",
        dies=True,
    )
    if not sessions.bones_files(playground):
        raise Stuck("the C hero left no bones")
    trace = play_rust(playground, b"yySy", directory / "rust-finds", when)
    if "Get bones?" not in trace or sessions.bones_files(playground):
        raise sessions.Difference("Rust did not take C's bones")
    check_file(playground, directory, "c-bones-found")

    playground = sessions.new_playground(directory / "rust-bones")
    wish = b"\x17wand of death\n"
    probe = sessions.new_playground(directory / "probe")
    text = play_rust(probe, wish, directory / "rust-wishes", when)
    text = "\n".join(re.findall(r'"text":"([^"]*)"', text))
    # Die; don't look at possessions, attributes, conduct and the dungeon; leave
    # bones.
    keys = wish + drops_dead(text) + b"y" + b"nnnn" + b"y"
    play_rust(playground, keys, directory / "rust-dies", when)
    if not sessions.bones_files(playground):
        raise Stuck("the Rust hero left no bones")
    text = play_tty(playground, [b"S"], directory / "c-finds.txt")
    if "Get bones?" not in text or sessions.bones_files(playground):
        raise sessions.Difference("C did not take Rust's bones")
    check_file(playground, directory, "rust-bones-found")
    return 2


def exchange(seed):
    """As `try_exchange()`, with the number of times it had to start again:
    when the program that uncompresses save files failed, or when the game
    went wrong. On a busy machine the C game can be silent for longer than
    QUIET while it works, and take a key meant for later. The games of a seed
    are the same each time, so one that goes wrong for a real reason does so
    on every try."""
    for retries in range(3):
        try:
            why, checked = try_exchange(seed)
        except sessions.ProgramFailed:
            why, checked = f"{seed}: save files do not uncompress", 0
            continue
        if why is None:
            break
    return why, checked, retries


def try_exchange(seed):
    """One game and its bones; returns why it failed, or None, and how many
    files were compared."""
    directory = Path(tempfile.mkdtemp(prefix=f"exchange-{seed}.", dir=sessions.ORACLE))
    try:
        checked = exchange_saves(seed, directory) + exchange_bones(directory)
    except (sessions.Difference, Stuck) as why:
        return f"{seed}: {type(why).__name__}: {why}\n  in {directory}", 0
    shutil.rmtree(directory)
    return None, checked


def main():
    """Exchanges the games that the arguments ask for."""
    parser = argparse.ArgumentParser(description=__doc__.split("\n", maxsplit=1)[0])
    parser.add_argument("first", type=int)
    parser.add_argument("last", type=int)
    options = parser.parse_args()
    if not TTY_GAME.exists():
        sys.exit(f"error: no {TTY_GAME}; run `just reference-build` first")
    SYSCONF.parent.mkdir(parents=True, exist_ok=True)
    SYSCONF.write_text("# Configuration for the comparisons\nWIZARDS=*\n")
    seeds = range(options.first, options.last + 1)
    with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
        results = list(pool.map(exchange, seeds))
    failures = [why for why, _, _ in results if why]
    for why in failures:
        print(why)
    print(f"{len(seeds) - len(failures)} of {len(seeds)} games exchanged,",
          f"{sum(count for _, count, _ in results)} files compared,",
          f"{sum(retries for _, _, retries in results)} retries")
    sys.exit(bool(failures))


if __name__ == "__main__":
    main()

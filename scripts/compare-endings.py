#!/usr/bin/env python3
"""Compares the ways to end a game, in C and Rust: quitting, dying, leaving the
dungeon, and offering the Amulet to one's own god or another.

Each case is played by several roles in a playground with score files. The RNG
trace, window trace, state lines and score files must be the same, and C must
have shown the text that tells that the case happened.
"""

import argparse
import concurrent.futures
import importlib
import json
import os
import shutil
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.dont_write_bytecode = True
sessions = importlib.import_module("replay-sessions")

ROLES = {"Val": 3, "Pri": 4, "Wiz": 5, "Cav": 6}
LOOT = (
    "3 diamonds;5 worthless pieces of red glass;blessed amulet of life saving;"
    "cheap plastic imitation of the Amulet of Yendor;!Excalibur;magic lamp;"
    "300 gold pieces;candelabrum of invocation;*pony"
)
CAT = "!Schroedinger's Box"
# Answers to the questions at the end; the inventory is a menu.
NO, YES = b"n" * 12, b"y\n" + b"y" * 20
# Wizard mode, what the hero starts with, the keys, and what C must
# show (one of a tuple).
CASES = {
    "quit": (False, "", b"#quit\ny" + NO, "You quit in"),
    "stay": (False, "", b"#quit\nnss#quit\nnSy", "Saving..."),
    "quit and look": (False, LOOT, b"#quit\n" + YES, "Voluntary challenges:"),
    "quit in wizard mode": (True, "", b"#quit\nyn" + NO, "You quit in"),
    "quit silently": (True, "", b"#quit\nyq" + NO, "Dump core?"),
    "escape": (False, "", b"<y" + NO, "escaped from the dungeon with"),
    "stay in": (False, "", b"<nsSy", "Beware, there will be no return!"),
    "escape with loot": (False, LOOT, b"<y" + NO, "(worth"),
    "escape and look": (False, LOOT, b"<y" + YES, "You left from here."),
    "escape with a cat": (False, CAT, b"<y" + NO, "escaped from the dungeon with"),
    "escape and see the cat": (False, CAT, b"<y" + YES, "Contents of"),
    # Two boxes are too heavy for some.
    "escape with cats": (
        False,
        f"{CAT};{CAT}",
        b"<y" + NO,
        ("escaped from the dungeon with", "load is too heavy"),
    ),
    "cease to exist": (True, "", b"\x160\nyy" + NO, "You cease to exist."),
    "reach heaven": (True, "", b"\x16-5\nyy" + NO, "You plummet"),
}
# On a high altar the Amulet can be offered; None: see `offering()`, which takes
# the answers from the end of the case. The roles have
# different gods, so that each altar but Moloch's is a win for one of them.
for god in ("lawful", "neutral", "chaotic", "unaligned"):
    SUPPLIES = f"={god} high altar;!Amulet of Yendor;~level=14;3 diamonds;magic lamp;*pony"
    CASES[f"offer to a {god} god"] = (True, SUPPLIES, None, "points", NO)
    CASES[f"offer to a {god} god and look"] = (True, SUPPLIES, None, "points", YES)


def play_case(engine, case, role, keys, playground):
    """Plays one case in a new playground; returns its window trace."""
    wizard, supplies = case[:2]
    game = argparse.Namespace(role=role, seed=ROLES[role], wizard=wizard)
    sessions.new_playground(playground)
    script = playground / "keys"
    script.write_bytes(keys)
    output = playground / "out"
    sessions.play(engine, game, game.seed, playground, script, output, supplies)
    return (output / "trace.jsonl").read_text(encoding="utf-8", errors="replace")


def offering(case, role, directory):
    """The keys that bring the hero onto the altar next to them and offer the
    Amulet, which first grants a wish."""
    wish = b"snothing\n"
    inventory = play_case("R", case, role, wish + b"i", directory / "inventory")
    letter = next(
        bytes([event["ch"]])
        for event in map(json.loads, inventory.splitlines())
        if "Amulet of Yendor" in event.get("text", "")
        and "imitation" not in event["text"]
        and event.get("ch")
    )
    for step in (bytes([key]) for key in b"hjklyubn"):
        keys = wish + step + b"#offer\n"
        trace = play_case("R", case, role, keys, directory / f"step-{step.decode()}")
        if "are not on an altar" not in trace:
            return keys + letter + case[4]  # With NO, the hero does not die either.
    raise sessions.Difference("there is no altar next to the hero")


def compare(job):
    """Plays one case with one role; returns why it failed, or None."""
    name, role = job
    case = CASES[name]
    directory = Path(tempfile.mkdtemp(prefix="ending.", dir=sessions.ORACLE))
    try:
        keys = case[2] or offering(case, role, directory)
        playgrounds = [directory / "c", directory / "rust"]
        shown, _ = (
            play_case(engine, case, role, keys, playground)
            for engine, playground in zip("CR", playgrounds)
        )
        sessions.compare_session(*(p / "out" for p in playgrounds), name)
        sessions.compare_files(*playgrounds, name)
        files = (playgrounds[0] / "xlogfile").read_text()
        expected = case[3] if isinstance(case[3], tuple) else (case[3],)
        if not any(text in shown + files for text in expected):
            raise sessions.Difference(f"C did not show {case[3]!r}")
    except (sessions.Difference, sessions.ProgramFailed) as why:
        return f"{name}, {role}: {type(why).__name__} {why}\n  in {directory}"
    shutil.rmtree(directory)
    return None


def main():
    """Plays every case with every role."""
    jobs = [(name, role) for name in CASES for role in ROLES]
    with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
        failures = [why for why in pool.map(compare, jobs) if why]
    for why in failures:
        print(why)
    print(f"{len(jobs) - len(failures)} of {len(jobs)} endings are identical")
    sys.exit(bool(failures))


if __name__ == "__main__":
    main()

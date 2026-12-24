#!/usr/bin/env python3
"""Restores the save and bones files of an older version in C and in Rust,
and compares the games that follow.

oracle/saves-5.0.0/<lane> holds C 5.0.0's playgrounds as they were before a
restore in the save sweeps' games (`just save-corpus`), each with the keys of
the session that followed and a manifest. Each playground is copied twice;
C (the reference) plays the session in one and Rust in the other. The RNG
trace, the window trace and the state lines must be the same, as must the score
files, the save file the session leaves and the bones files it writes. The
files of the corpus are never changed.

No session of the corpus finds a bones file, so oracle/bones-5.0.0 has other
keys for some of its playgrounds, which go to a level with bones: the keys of
oracle/bones-5.0.0/<game>/<point>.keys play from the playground
<game>/<point> of the corpus.

It needs what compare-replay.sh builds; run that first, or
`just restore-corpus`.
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

CORPUS = sessions.ROOT / "oracle/saves-5.0.0" / sessions.LANE
# Other keys for playgrounds of the corpus.
BONES_KEYS = sessions.ROOT / "oracle/bones-5.0.0"


def copy_playground(point, path):
    """The playground of corpus `point`, installed for this version."""
    shutil.copytree(point, path, ignore=shutil.ignore_patterns("keys", "manifest.json"))
    for name in sessions.INSTALLED[:-1]:
        shutil.copy(sessions.BUILD / "dat" / name, path)
    shutil.copy(sessions.ORACLE / sessions.INSTALLED[-1], path)
    return path


def try_point(point, keys, directory):
    """Plays `keys` from the playground of corpus `point` in C and in Rust;
    raises sessions.Difference if they differ."""
    manifest = json.loads((point / "manifest.json").read_text())
    game = argparse.Namespace(role=manifest["role"], wizard=manifest["wizard"])
    supplies = manifest["supplies"]
    old_save = sessions.save_file(point)
    old_bones = sessions.bones_files(point)
    runs = {}
    for name, engine in (("c", "C"), ("rust", "R")):
        runs[name] = copy_playground(point, directory / name)
        output = directory / f"{name}-session"
        sessions.play(engine, game, manifest["seed"], runs[name], keys, output, supplies)
    sessions.compare_session(directory / "c-session", directory / "rust-session", "session")
    sessions.compare_files(runs["c"], runs["rust"], "session")
    saves = [sessions.save_file(runs[name]) for name in runs]
    meaning, parts = None, None
    if (directory / "rust-session/saved-meaning").exists():
        meaning = (directory / "rust-session/saved-meaning").read_bytes()
        lines = (directory / "rust-session/saved-parts").read_text().splitlines()
        parts = [(int(at), part) for at, part in (line.split(" ", 1) for line in lines)]
    if saves[0] != old_save:  # Else the player kept the old one.
        sessions.compare_saves(*saves, meaning, parts, "session")
    elif saves[1] is None and saves[0] is not None:
        raise sessions.Difference("only C kept the save file")
    bones = [sessions.bones_files(runs[name]) for name in runs]
    if bones[0].keys() != bones[1].keys():
        raise sessions.Difference(f"bones {[sorted(files) for files in bones]}")
    for file, contents in bones[0].items():
        if old_bones.get(file) != contents:
            sessions.compare_saves(contents, bones[1][file], meaning, parts, file)


def compare_point(session):
    """Plays `session`, a corpus point and keys, until the program that
    uncompresses files works; returns why it failed, or None."""
    point, keys = session
    name = f"{point.parent.name}/{point.name}"
    if keys.parent != point:
        name += f" with {keys.relative_to(sessions.ROOT)}"
    for _ in range(3):
        directory = Path(tempfile.mkdtemp(prefix="restore-corpus.", dir=sessions.ORACLE))
        try:
            try_point(point, keys, directory)
        except sessions.ProgramFailed:
            shutil.rmtree(directory)
            continue
        except (sessions.Difference, OSError) as why:
            return f"{name}: {why}\n  in {directory}"
        shutil.rmtree(directory)
        return None
    return f"{name}: save files do not uncompress"


def main():
    """Compares the points that the arguments ask for, or all."""
    parser = argparse.ArgumentParser(description=__doc__.split("\n", maxsplit=1)[0])
    parser.add_argument("points", nargs="*", help="such as Arc-1/before-session-2")
    options = parser.parse_args()
    points = [CORPUS / point for point in options.points] or sorted(
        CORPUS.glob("*/before-session-*")
    )
    if not points:
        sys.exit(f"no restore points in {CORPUS}")
    found = [(point, point / "keys") for point in points]
    for point in points:
        keys = BONES_KEYS / point.parent.name / f"{point.name}.keys"
        if keys.exists():
            found.append((point, keys))
    with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
        failures = [why for why in pool.map(compare_point, found) if why]
    for why in failures:
        print(why)
    print(f"{len(found) - len(failures)} of {len(found)} sessions from restore points play alike")
    sys.exit(bool(failures))


if __name__ == "__main__":
    main()

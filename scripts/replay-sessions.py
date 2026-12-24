#!/usr/bin/env python3
"""Plays games that are saved and restored, in C and Rust, and compares them.

The bot (crates/nethack-verification/src/bin/explore.rs) plays each game in
sessions: it saves after some commands, and the next session restores the save
file and goes on. After a hero has died, the next session is a new game in the same playground, whose hero may
find the bones of the others. Its keys are
then replayed with every session in C (the reference), with every session in
Rust, and with C and Rust taking turns, starting with either. Each session must
have the same RNG trace, window trace and state lines as C's, and leave a save
file with the same meaning: the same bytes but for padding, pointers and what
follows the end of a text. The score files and the paniclog must be the same too.

It needs what compare-replay.sh builds; run that first, or `just save-sweep`.
"""

import argparse
import bisect
import collections
import concurrent.futures
import itertools
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LANE = "macos" if sys.platform == "darwin" else "linux"
BUILD = ROOT / f"reference/build/{LANE}-libnh-5.0.1"
ORACLE = ROOT / "reference/oracle"
ROLES = "Arc Bar Cav Hea Kni Mon Pri Rog Ran Sam Tou Val Wiz".split()
TIMEOUT = 600
# What compresses save files with each ending.
PROGRAMS = {".Z": "/usr/bin/compress", ".gz": "/bin/gzip"}
# The dumplog's name, with all that can be in it; macOS's C has no dumplogs.
DUMPLOG = None if LANE == "macos" else "dumplog.%n.%N.%v.%u.%t.%T.%d.%D.%%"
# The live log has events of every kind.
LIVELOG = str(0xFFFF)
# Which engine plays each session; the first is the reference.
RUNS = {"c": "C", "rust": "R", "c-first": "CR", "rust-first": "RC"}
# The files of the game's version in a playground; the last is the oracle's.
INSTALLED = ("nhdat", "license", "symbols", "sysconf")


# What the replay driver writes for each byte of a save file: whether it has a
# meaning, and if so which (src/persistence/save_layout.rs).
VALUE, POINTER = 1, 2


class Difference(Exception):
    """A session that C and Rust play differently."""


class ProgramFailed(Exception):
    """The program that uncompresses save files failed, which macOS's rarely
    does under load, whoever starts it."""


def run(command, log, env=None):
    """Runs `command`, with its output in `log`."""
    with open(log, "wb") as output:
        result = subprocess.run(
            command,
            stdin=subprocess.DEVNULL,
            stdout=output,
            stderr=subprocess.STDOUT,
            env={**os.environ, **(env or {})},
            timeout=TIMEOUT,
            check=False,
        )
    if result.returncode != 0:
        text = Path(log).read_text(encoding="utf-8", errors="replace")
        why = re.search(r"panicked at (.*\n.*)", text)
        raise Difference(
            f"{Path(command[0]).name} failed: "
            + (why.group(1).replace("\n", " ") if why else f"see {log}")
        )


def new_playground(path):
    """An installed but unused playground."""
    path.mkdir()
    for name in INSTALLED[:-1]:
        shutil.copy(BUILD / "dat" / name, path)
    shutil.copy(ORACLE / INSTALLED[-1], path)
    (path / "save").mkdir()
    for name in ("perm", "record", "logfile", "xlogfile", "livelog"):
        (path / name).touch()
    return path


def play(engine, game, seed, playground, keys, output, supplies):
    """Plays one session and puts its traces in `output`."""
    play_once(engine, game, seed, playground, keys, output, supplies)
    if "Unable to uncompress" in (output / "trace.jsonl").read_text(errors="replace"):
        raise ProgramFailed


def play_once(engine, game, seed, playground, keys, output, supplies):
    """Plays one session, without a look at what it printed."""
    output.mkdir()
    if engine == "R":
        command = [ROOT / "target/debug/replay", "--seed", str(seed)]
        command += ["--role", game.role, "--race", "", "--gender", "", "--align", ""]
        command += ["--wizard"] if game.wizard else []
        command += ["--prompts", "--playground", playground, "--livelog", LIVELOG]
        if supplies:
            command += ["--supplies", supplies]
        if DUMPLOG:
            command += ["--dumplog", DUMPLOG]
        run([*command, keys, output], output / "log")
        return
    env = {
        "NETHACK_ORACLE_ROLE": game.role,
        "NETHACK_ORACLE_RACE": "",
        "NETHACK_ORACLE_GENDER": "",
        "NETHACK_ORACLE_ALIGN": "",
        "NETHACK_ORACLE_PROMPTS": "1",
        "NETHACK_ORACLE_LIVELOG": LIVELOG,
        "NETHACK_ORACLE_SEED": str(seed),
        "NETHACK_ORACLE_RNG_TRACE": str(output / "rng.txt"),
    }
    if game.wizard:
        env["NETHACK_ORACLE_WIZARD"] = "1"
    if supplies:
        env["NETHACK_ORACLE_SUPPLIES"] = supplies
    if DUMPLOG:
        env["NETHACK_ORACLE_DUMPLOG"] = DUMPLOG
    run([BUILD / "oracle/shim-oracle", playground, keys], output / "log", env)
    shutil.move(playground / "startup.jsonl", output / "trace.jsonl")
    shutil.move(playground / "state.jsonl", output / "state.jsonl")


def normal_trace(path):
    """A window trace without the addresses that C prints (UB-069)."""
    text = path.read_text(encoding="utf-8", errors="replace")
    text = re.sub(r"id=0x[0-9a-f]+", "id=0x0", text)
    return re.sub(r"((?:object|monster) +\w+)\(0x[0-9a-f]+\)", r"\1(0x0)", text)


def keep_playground(game, playground, session, start):
    """Copies C's playground as it is before `session`, a save file in it,
    with the keys and the manifest that play that session."""
    seed, keys, supplies = start
    name = f"{game.role}-{game.seed}" + ("-wizard" if game.wizard else "")
    kept = Path(game.keep) / LANE / name / f"before-session-{session}"
    shutil.copytree(playground, kept, ignore=shutil.ignore_patterns(*INSTALLED, "session-*"))
    shutil.copy(keys, kept / "keys")
    manifest = {
        "role": game.role,
        "seed": seed,
        "wizard": game.wizard,
        "supplies": supplies,
        "commands": game.commands,
    }
    (kept / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")


def save_file(playground):
    """The contents of the playground's save file, or None."""
    files = list((playground / "save").iterdir())
    assert len(files) <= 1, files
    return uncompressed(files[0]) if files else None


def bones_files(playground):
    """The contents of the playground's bones files, by name."""
    return {path.name.removesuffix(path.suffix) if path.suffix in PROGRAMS else path.name:
            uncompressed(path) for path in playground.glob("bon*")}


def uncompressed(path):
    """The contents of a file that may be compressed."""
    contents = path.read_bytes()
    if path.suffix in PROGRAMS:
        command = [PROGRAMS[path.suffix], "-d"]
        result = subprocess.run(command, input=contents, capture_output=True, check=False)
        if result.returncode != 0:
            raise ProgramFailed
        contents = result.stdout
    return contents


def describe(places, parts):
    """Which structs, and bytes of them, the first of `places` are in."""
    names = {}
    for place in places:
        index = bisect.bisect(parts, (place, "~")) - 1
        start, name = parts[index] if index >= 0 else (0, "start")
        name = re.sub(r"[a-z_]+::", "", name)
        names.setdefault((name, place - start), []).append(place)
    return "; ".join(
        f"{name}+{offset} ({len(found)} times, first at {found[0]})"
        for (name, offset), found in list(names.items())[:24]
    )


def compare_saves(reference, found, meaning, parts, what):
    """Compares two save files where `meaning` says that it matters."""
    if reference is None or found is None:
        if (reference is None) != (found is None):
            raise Difference(f"{what}: only one has a save file")
        return
    if len(reference) != len(found):
        first = next(
            (i for i, m in enumerate(meaning) if m == VALUE and i < len(reference) and reference[i] != found[i]),
            None,
        )
        raise Difference(
            f"{what}: save files of {len(reference)} and {len(found)} bytes, "
            f"first different in {describe([first] if first else [], parts)}"
        )
    if len(meaning) != len(reference):
        raise Difference(f"{what}: {len(meaning)} bytes are described, of {len(reference)}")
    different = [i for i, m in enumerate(meaning) if m == VALUE and reference[i] != found[i]]
    # Pointers have 8 bytes; only whether they are null counts.
    pointers = [i for i, m in enumerate(meaning) if m == POINTER]
    for i in pointers[::8]:
        if any(reference[i : i + 8]) != any(found[i : i + 8]):
            different.append(i)
    different.sort()
    if different:
        raise Difference(
            f"{what}: {len(different)} bytes of the save files differ: {describe(different, parts)}"
        )


def compare_session(reference, found, what):
    """Compares the traces of one session."""
    result = subprocess.run(
        [ROOT / "scripts/compare-rng-trace.py", reference / "rng.txt", found / "rng.txt"],
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode != 0:
        raise Difference(f"{what}: RNG: {result.stdout[:1500]}{result.stderr[:300]}")
    for name in ("trace.jsonl", "state.jsonl"):
        lines = [normal_trace(path / name).splitlines() for path in (reference, found)]
        for number, (a, b) in enumerate(zip(*lines)):
            if a != b:
                before = "".join(f"    {line[:300]}\n" for line in lines[0][max(0, number - 8):number])
                raise Difference(
                    f"{what}: {name}:{number + 1}:\n{before}  {a[:300]}\n  {b[:300]}"
                )
        if len(lines[0]) != len(lines[1]):
            raise Difference(f"{what}: {name} has {len(lines[0])} and {len(lines[1])} lines")


def compare_files(reference, found, what):
    """Compares the files of two playgrounds that tell of games."""
    dumplogs = {f.name for path in (reference, found) for f in path.glob("dumplog.*")}
    if not (reference / "livelog").stat().st_size:
        raise Difference(f"{what}: C wrote no live log")
    if DUMPLOG and (reference / "xlogfile").stat().st_size and not list(reference.glob("dumplog.*")):
        raise Difference(f"{what}: C wrote no dumplog")
    for name in ("record", "logfile", "xlogfile", "livelog", "paniclog", *sorted(dumplogs)):
        files = [path / name for path in (reference, found)]
        lines = [f.read_text(errors="replace").splitlines() if f.exists() else [] for f in files]
        if name in dumplogs:
            # C tells when it was built, as #version does (Phase 11.1).
            lines = [[re.sub(r" - last build.*", ".", t[0]), *t[1:]] if t else [] for t in lines]
        if lines[0] != lines[1]:
            a, b = next(
                pair for pair in itertools.zip_longest(*lines) if pair[0] != pair[1]
            )
            raise Difference(f"{what}: {name}:\n  {a}\n  {b}")


def play_game(game):
    """As `try_game()`, with the number of times it had to start again because
    the program that uncompresses save files failed."""
    for retries in range(3):
        try:
            return *try_game(game), retries
        except ProgramFailed:
            pass
    return f"{game.role} {game.seed}: save files do not uncompress", collections.Counter(), retries


def try_game(game):
    """Plays one game in all ways; returns why it failed, or None, and what
    happened in it."""
    counts = collections.Counter()
    directory = Path(tempfile.mkdtemp(prefix=f"sessions-{game.role}-{game.seed}.", dir=ORACLE))
    try:
        bot = new_playground(directory / "bot")
        sessions = []
        seed, alive = game.seed, False
        for session in range(1, game.sessions + 1):
            script = directory / f"{session}.keys"
            command = [ROOT / "target/debug/explore", "--seed", str(seed)]
            command += ["--role", game.role, "--race", "", "--gender", "", "--align", ""]
            command += ["--wizard"] if game.wizard else []
            command += ["--playground", bot]
            command += ["--dumplog", DUMPLOG] if DUMPLOG else []
            supplies = "" if alive else game.supplies
            if game.supplies:
                # The bot also uses them when it comes back to the game.
                command += ["--supplies", supplies or ";"]
            run(
                [*command, str(game.commands), script, str(session)],
                directory / f"bot-{session}.log",
            )
            sessions.append((seed, script, supplies))
            counts["restores"] += alive
            alive = save_file(bot) is not None
            if list(bot.glob("[0-9]*.0")):
                break  # The keys ran out before the hero could save or die.
            if not alive:
                seed += 1000
        runs = {name: new_playground(directory / name) for name in RUNS}
        old_bones, old_save = {}, None
        for number, (seed, script, supplies) in enumerate(sessions):
            meaning = parts = None
            for name, engines in RUNS.items():
                engine = engines[number % len(engines)]
                output = runs[name] / f"session-{number + 1}"
                play(engine, game, seed, runs[name], script, output, supplies)
                if name == "c":
                    continue
                what = f"session {number + 1}, {name}"
                compare_session(runs["c"] / output.name, output, what)
                compare_files(runs["c"], runs[name], what)
                if name == "rust":
                    meaning = (output / "saved-meaning").read_bytes()
                    lines = (output / "saved-parts").read_text().splitlines()
                    parts = [(int(at), part) for at, part in (line.split(" ", 1) for line in lines)]
                saves = [save_file(runs[run]) for run in ("c", name)]
                if saves[0] != old_save:  # Else the player kept the last one.
                    compare_saves(*saves, meaning, parts, what)
                elif saves[1] is None and saves[0] is not None:
                    raise Difference(f"{what}: only C kept the save file")
                bones = [bones_files(runs[run]) for run in ("c", name)]
                if bones[0].keys() != bones[1].keys():
                    raise Difference(f"{what}: bones {[sorted(files) for files in bones]}")
                for file, contents in bones[0].items():
                    if old_bones.get(file) != contents:
                        compare_saves(contents, bones[1][file], meaning, parts, f"{what}, {file}")
            bones = bones_files(runs["c"])
            counts["bones left"] += sum(old_bones.get(f) != c for f, c in bones.items())
            counts["bones found"] += sum(f not in bones for f in old_bones)
            old_bones = bones
            old_save = save_file(runs["c"])
            if game.keep and old_save is not None and number + 1 < len(sessions):
                keep_playground(game, runs["c"], number + 2, sessions[number + 1])
    except (Difference, subprocess.TimeoutExpired) as why:
        return f"{game.role} {game.seed}: {why}\n  in {directory}", counts
    shutil.rmtree(directory)
    return None, counts


def main():
    """Plays the games that the arguments ask for."""
    parser = argparse.ArgumentParser(description=__doc__.split("\n", maxsplit=1)[0])
    parser.add_argument("--commands", type=int, default=300, help="commands in each session")
    parser.add_argument("--sessions", type=int, default=4)
    parser.add_argument("--wizard", action="store_true", help="play in wizard mode")
    parser.add_argument("--supplies", help="a file with a line of things for each game's start")
    parser.add_argument("--roles", default=",".join(ROLES))
    parser.add_argument("--keep", help="a directory for C's playgrounds before each restore")
    parser.add_argument("first", type=int, help="the first seed")
    parser.add_argument("last", type=int)
    options = parser.parse_args()
    lines = Path(options.supplies).read_text().splitlines() if options.supplies else [""]
    games = [
        argparse.Namespace(
            role=role,
            seed=seed,
            commands=options.commands,
            sessions=options.sessions,
            supplies=lines[seed % len(lines)],
            wizard=options.wizard,
            keep=options.keep,
        )
        for seed in range(options.first, options.last + 1)
        for role in options.roles.split(",")
    ]
    with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
        results = list(pool.map(play_game, games))
    failures = [why for why, _, _ in results if why]
    for why in failures:
        print(why)
    counts = {"games": len(games), "identical": len(games) - len(failures)}
    counts |= sum((count for _, count, _ in results), collections.Counter())
    counts["retries"] = sum(retries for _, _, retries in results)
    print(json.dumps(counts))
    sys.exit(bool(failures))


if __name__ == "__main__":
    main()

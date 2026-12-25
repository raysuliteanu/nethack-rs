#!/usr/bin/env python3
"""Keeps NetHack's notices on the files that are derived from its C source, as
its General Public License asks (LICENSE.nethack, paragraphs 1 and 2a): each
derived file says that it is part of a modified NetHack, which C files it
comes from, and carries those files' copyright lines and the line that NetHack
may be freely redistributed, each once.

    source-notices.py          check every derived file, and fail if one
                               lacks its notice or has an outdated one
    source-notices.py --fix    write the notices

A Rust file with `C:` markers is derived from the C files that they name, or,
where they name only structs and fields, from the C files listed below, as are
the generated tables and the oracle's C files. A file with markers that names
no C file fails the check until it is listed. The
copyright lines are read from the pinned C source in reference/; without it
(just reference) there is nothing to compare with, and the check says so.
"""

import re
import sys
import textwrap
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
C_ROOT = ROOT / "reference/NetHack-5.0.1"
SEARCH = ["src", "include", "sys/unix", "sys/share", "win/tty", "util"]
RUST = ["src", "crates/nethack-data/src", "crates/nethack-tty/src", "crates/nethack-fuzzing/src", "crates/nethack-oracle/src",
        "crates/nethack-oracle/tests", "crates/nethack-verification/src"]
# Files with no `C:` markers that are made from C files all the same.
SOURCES = {
    "crates/nethack-data/src/tables/artifacts.rs": ["src/artifact.c", "include/artilist.h"],
    "crates/nethack-data/src/tables/commands.rs": ["src/cmd.c"],
    "crates/nethack-data/src/tables/enum_names.rs": ["src/earlyarg.c", "include/monsters.h", "include/objects.h", "include/defsym.h"],
    "crates/nethack-data/src/tables/glyphs.rs": ["src/display.c", "src/glyphs.c"],
    "crates/nethack-data/src/tables/ids.rs": ["include/hack.h", "include/monsters.h", "include/objects.h", "include/defsym.h", "include/display.h", "include/rm.h"],
    "crates/nethack-data/src/tables/monsters.rs": ["src/monst.c", "include/monsters.h"],
    "crates/nethack-data/src/tables/objects.rs": ["src/objects.c", "include/objects.h"],
    "crates/nethack-data/src/tables/roles.rs": ["src/role.c"],
    "crates/nethack-data/src/tables/shops.rs": ["src/shknam.c"],
    "crates/nethack-data/src/tables/symbols.rs": ["src/drawing.c", "src/symbols.c", "include/defsym.h"],
    "src/option_defaults.rs": ["src/options.c", "include/flag.h", "include/context.h"],
    # Rust versions of C's structs and typedefs, whose markers name fields.
    "crates/nethack-data/src/tables/mod.rs": ["include/objclass.h"],
    "src/action_context.rs": ["include/context.h"],
    "src/flags.rs": ["include/flag.h", "include/color.h"],
    "src/interface.rs": ["include/decl.h"],
    "src/lib.rs": ["include/global.h"],
    "src/object.rs": ["include/obj.h"],
    "src/program.rs": ["include/decl.h"],
    "oracle/libnh_services.c": ["sys/unix/unixmain.c"],
    "oracle/mondata_macros.c": ["include/mondata.h"],
    "oracle/shim_oracle.c": ["win/shim/winshim.c"],
}
MARKER = re.compile(r"C: ([A-Za-z0-9_./-]+\.[ch])\b")
# Any `C:` doc marker, naming a file, a function, a struct or a field.
ANY_MARKER = re.compile(r"^\s*//[/!] C: ", re.M)
FIRST = "Part of nethack-rs, a modified version of NetHack 5.0.1"
# The start of a notice written for any version, so that --fix replaces the
# notices of the version before.
ANY_FIRST = r"Part of nethack-rs, a modified version of NetHack \d+\.\d+\.\d+"


def c_file(name: str) -> Path:
    """The C file that a marker or the list above names."""
    if "/" in name:
        candidates = [C_ROOT / name]
    else:
        candidates = [C_ROOT / folder / name for folder in SEARCH]
    for path in candidates:
        if path.exists():
            return path
    raise SystemExit(f"source-notices: no C file {name} in {C_ROOT}")


def file_notice(path: Path) -> list[str]:
    """The copyright lines at the top of a C file, a line each, with the line
    that NetHack may be freely redistributed; or, for a file that is not
    NetHack's own, its opening comment."""
    lines = path.read_text(errors="replace").splitlines()[:15]
    texts = []
    for line in lines:
        text = re.sub(r"^\s*(/\*-?|\*|--|#)\s*", "", line)
        texts.append(re.sub(r"\s*\*/\s*$", "", text).strip())
    start = next((at for at, text in enumerate(texts) if "Copyright" in text), None)
    if start is None:
        # isaac64.c, which NetHack takes from its author.
        end = next(at for at, line in enumerate(lines) if "*/" in line)
        return [" ".join(text for text in texts[: end + 1] if text)]
    notice = []
    for text in texts[start:]:
        if text.startswith(("Copyright", "NetHack may")) or not notice:
            notice.append(text)
        elif text:
            notice[-1] += " " + text
        if "freely redistributed" in text:
            break
    return notice


def notice(names: list[str]) -> list[str]:
    """The notice of a file derived from the C files `names`."""
    files = list(dict.fromkeys(Path(name).name for name in names))
    lines, free = [], None
    for name in names:
        for line in file_notice(c_file(name)):
            if "freely redistributed" in line:
                free = line
            elif line not in lines:
                lines.append(line)
    listed = ", ".join(files[:-1]) + (" and " if len(files) > 1 else "") + files[-1]
    sentence = (
        f"{FIRST}, rewritten in Rust from 2026. This file is derived from {listed}. "
        "The Git history records each change and its date."
    )
    wrapped = [part for line in lines for part in textwrap.wrap(line, 76, subsequent_indent="    ")]
    return textwrap.wrap(sentence, 76) + [""] + wrapped + ([free] if free else [])


def sources(path: Path) -> list[str]:
    relative = path.relative_to(ROOT).as_posix()
    if relative in SOURCES:
        return SOURCES[relative]
    names = []
    for name in MARKER.findall(path.read_text()):
        if name not in names:
            names.append(name)
    return names


def comment(path: Path, lines: list[str]) -> str:
    if path.suffix == ".c":
        body = "".join(f" * {line}".rstrip() + "\n" for line in lines)
        return f"/*\n{body} */\n"
    return "".join(f"// {line}".rstrip() + "\n" for line in lines)


def with_notice(path: Path, text: str, block: str) -> str:
    """`text` with `block` as its notice, in place of any notice it has."""
    keep = ""
    if text.startswith("// @generated"):
        first, _, text = text.partition("\n")
        keep = first + "\n\n"
        text = text.lstrip("\n")
    # The notice ends at the first line that is not a plain comment: a `//!`
    # doc comment, or the blank line after it.
    old = re.match(
        r"(/\*\n \* " + ANY_FIRST + r".*?\*/\n|// " + ANY_FIRST + r".*\n(//(?!!)(?: .*)?\n)*)\n?",
        text,
        re.S if path.suffix == ".c" else 0,
    )
    if old:
        text = text[old.end():]
    return keep + block + "\n" + text


def derived_files() -> list[Path]:
    files = []
    for folder in RUST:
        for path in sorted((ROOT / folder).rglob("*.rs")):
            if path.relative_to(ROOT).as_posix() in SOURCES or ANY_MARKER.search(path.read_text()):
                files.append(path)
    files += [ROOT / name for name in SOURCES if name.endswith(".c")]
    return files


def main() -> None:
    fix = sys.argv[1:] == ["--fix"]
    if sys.argv[1:] not in ([], ["--fix"]):
        raise SystemExit(__doc__)
    if not C_ROOT.is_dir():
        print(f"source-notices: no C source in {C_ROOT} to read the notices from; skipped")
        return
    stale, unnamed = [], []
    for path in derived_files():
        if not sources(path):
            unnamed.append(path.relative_to(ROOT).as_posix())
            continue
        text = path.read_text()
        wanted = with_notice(path, text, comment(path, notice(sources(path))))
        if wanted != text:
            if fix:
                path.write_text(wanted)
            stale.append(path.relative_to(ROOT).as_posix())
    if unnamed:
        print("source-notices: derived files that name no C file; add them to SOURCES:")
        print("\n".join(unnamed))
        sys.exit(1)
    if fix:
        print(f"source-notices: wrote {len(stale)} notices")
    elif stale:
        print("source-notices: missing or outdated notices (run scripts/source-notices.py --fix):")
        print("\n".join(stale))
        sys.exit(1)
    else:
        print("source-notices: every derived file has its notice")


if __name__ == "__main__":
    main()

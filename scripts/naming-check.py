#!/usr/bin/env python3
"""Checks the Rust code against the naming rules in AGENTS.md.

- Names: a function, field, parameter, local or type may not use a word that
  is an identifier of the pinned C source, unless it is an ordinary word. The
  ordinary words are those of NetHack's own prose (Guidebook, encyclopedia,
  quest text and the like), words made from them, and those in
  scripts/naming-exceptions.txt.
- Markers: `C:` lines belong in doc comments, after the description, and name
  things that the C source has. `just port-coverage` checks the functions.

Constants are left out: their C prefixes stay until phase 5 of
docs/refactoring-plan.md types them. It cannot tell whether a name that is
spelled out also says the right thing.
"""

import re
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
C = ROOT / "reference/NetHack-5.0.0"
EXCEPTIONS = ROOT / "scripts/naming-exceptions.txt"
RUST = ("src", "crates/nethack-data/src", "crates/nethack-verification/src")
PROSE = ("doc/Guidebook.txt", "doc/Guidebook.mn", "dat/data.base", "dat/tribute",
         "dat/quest.lua", "dat/rumors.*", "dat/oracles.txt", "dat/*help")
C_CODE = ("src/*.c", "include/*.h", "win/**/*.[ch]", "util/*.c", "sys/**/*.[ch]")

# Comments, strings and character literals, which hold no names.
NOISE = re.compile(
    r'//[^\n]*|/\*.*?\*/|b?r#+".*?"#+|[bc]?r?"(?:\\.|[^"\\])*"'
    r"|b?'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]+\}|.)|[^'\\\n])'",
    re.S,
)
DECLARED = (
    re.compile(r"\b(?:fn|struct|enum|trait|type|union)\s+(\w+)"),
    re.compile(r"\blet\s+(?:mut\s+)?(\w+)"),
    re.compile(r"\blet\s+(?:\w+\s*)?[(\[{]([^=;]*?)[)\]}]\s*(?::[^=;]+)?="),
    re.compile(r"\bfor\s+([^{};]+?)\s+in\b"),
    re.compile(r"\|([^|;{}=]{1,80})\|"),
    re.compile(r"\b(?:Some|Ok|Err)\(([^()]*)\)"),
    re.compile(r"(?:^|[(,|])\s*(?:pub(?:\([a-z]+\))?\s+)?(?:mut\s+|&mut\s+|&)?([a-z_]\w*)\s*:(?!:)", re.M),
)
# C's shorthand that NetHack's prose also uses.
SHORTHAND = set("lev lvl mon mons obj objs".split())
PREFIXES = ("un", "re", "de", "dis", "non", "sub", "over", "pre")
SUFFIXES = ("s", "es", "ed", "d", "ing", "er", "r", "or", "ly", "y", "able", "less", "ness", "ment",
            "ation", "ion", "ive", "al", "ize", "izes", "ized", "izing", "ous")
KEYWORDS = set("mut ref self let if else as dyn impl move box true false fn pub crate super".split())


def read(path):
    return path.read_text(encoding="utf-8", errors="replace")


def files(patterns):
    return [p for pattern in patterns for p in C.glob(pattern) if p.is_file()]


def blank(match):
    """Blanks out a match, keeping its line breaks."""
    return re.sub(r"[^\n]", " ", match.group(0))


def words(name):
    return [w.lower() for part in name.split("_")
            for w in re.findall(r"[A-Z]+(?![a-z])|[A-Z]?[a-z]+", part) if len(w) > 1]


def is_ordinary(word, prose):
    """Whether `word` is in `prose`, or made from a word there."""
    if word in SHORTHAND:
        return False
    if word in prose:
        return True
    stems = {word}
    stems.update(word[len(p):] for p in PREFIXES if word.startswith(p))
    for stem in list(stems):
        for suffix in SUFFIXES:
            if stem.endswith(suffix):
                base = stem[: -len(suffix)]
                stems.update((base, base + "e", base + "y"))
                if base[-2:-1] == base[-1:]:
                    stems.add(base[:-1])
                if base.endswith("i"):
                    stems.add(base[:-1] + "y")
    return any(len(stem) > 3 and stem in prose for stem in stems)


def declared_names(code):
    """Each declared name that is not a constant, with its position."""
    for pattern in DECLARED:
        for match in pattern.finditer(code):
            # Types inside a pattern's parameter list are not declarations.
            group = re.sub(r":\s*[^,|]+", lambda m: " " * len(m.group(0)), match.group(1))
            for name in re.finditer(r"[A-Za-z_]\w*", group):
                text = name.group(0)
                if text not in KEYWORDS and text.upper() != text:
                    yield text, match.start(1) + name.start()


def marker_errors(lines, c_words, macros):
    for n, line in enumerate(lines, 1):
        if re.match(r"\s*// C: ", line):
            yield n, "a C: marker belongs in the doc comment of the item"
        match = re.match(r"\s*//[/!] (C(?: macro)?): (.*)", line)
        if not match:
            continue
        kind, target = match.groups()
        following = lines[n] if n < len(lines) else ""
        if re.match(r"\s*///", following) and not re.match(r"\s*/// C(?: macro)?: ", following):
            yield n, "C: markers come last in a doc comment"
        where = re.match(r"(\w+\.[ch]):(\w+)", target)
        if where and where.group(1).endswith(".c") and kind == "C":
            continue  # A function: port-coverage checks it.
        if where:
            file, name = where.groups()
            if kind != "C macro":
                yield n, f"{file}:{name} is in a header: write `C macro:`"
            elif file not in macros.get(name, ()):
                found = ", ".join(sorted(macros.get(name, ()))) or "nowhere"
                yield n, f"macro {name} is not in {file} (defined in: {found})"
            continue
        if kind == "C macro":
            yield n, "a macro marker needs its file: `C macro: file.h:NAME()`"
            continue
        # The first name; what follows may be prose, or a family such as D_*.
        name = re.match(r"(?:struct |enum |union )?&?([A-Za-z_]\w*(?:(?:\.|->|\[\]\.?)\w+)*)(\*?)", target)
        if name and not name.group(2):
            last = re.split(r"\W+", name.group(1))[-1]
            if last not in c_words:
                yield n, f"C has no `{name.group(1)}`"


def main():
    if not C.is_dir():
        sys.exit("naming-check needs the pinned C source: run `just reference`")
    c_words, macros = set(), defaultdict(set)
    for path in files(C_CODE):
        text = read(path)
        c_words.update(re.findall(r"[A-Za-z_]\w*", text))
        for name in re.findall(r"^\s*#\s*define\s+(\w+)", text, re.M):
            macros[name].add(path.name)
    # What C calls things: its words outside comments and strings.
    c_code = re.compile(r'/\*.*?\*/|"(?:\\.|[^"\\\n])*"', re.S)
    c_names = {w.lower() for p in files(C_CODE)
               for w in re.findall(r"[A-Za-z_]\w*", c_code.sub(" ", read(p)))}
    prose = {w.lower() for p in files(PROSE) for w in re.findall(r"[A-Za-z]+", read(p))}

    exceptions = {}
    heading = ""
    for n, line in enumerate(read(EXCEPTIONS).splitlines(), 1):
        if line.startswith("#"):
            heading = line
        for word in line.split("#")[0].split():
            if not heading:
                sys.exit(f"{EXCEPTIONS.relative_to(ROOT)}:{n}: `{word}` needs a heading with the reason")
            exceptions[word] = n

    used, errors = set(), []
    for path in sorted(p for folder in RUST for p in (ROOT / folder).rglob("*.rs")):
        shown = path.relative_to(ROOT)
        text = read(path)
        # The generated tables, and the types they hold (not yet checked).
        if text.startswith("// @generated") or shown.as_posix().endswith("tables/mod.rs"):
            continue
        lines = text.split("\n")
        errors += [(shown, n, what) for n, what in marker_errors(lines, c_words, macros)]
        code = NOISE.sub(blank, text)
        seen = set()
        for name, at in declared_names(code):
            if name in exceptions:
                used.add(name)
                continue
            for word in words(name):
                if word in exceptions:
                    used.add(word)
                elif word in c_names and not is_ordinary(word, prose) and (name, word) not in seen:
                    seen.add((name, word))
                    line = code.count("\n", 0, at) + 1
                    errors.append((shown, line, f"`{name}`: `{word}` is a C identifier, not an ordinary word"))
    for path, n, what in sorted(errors):
        print(f"{path}:{n}: {what}")
    for word in sorted(set(exceptions) - used):
        errors.append(word)
        print(f"{EXCEPTIONS.relative_to(ROOT)}:{exceptions[word]}: `{word}` is not used any more")
    if errors:
        sys.exit(f"{len(errors)} naming problems: see \"Naming\" in AGENTS.md. An ordinary word that the "
                 f"check does not know goes in {EXCEPTIONS.relative_to(ROOT)}.")
    print("naming-check: no problems")


if __name__ == "__main__":
    main()

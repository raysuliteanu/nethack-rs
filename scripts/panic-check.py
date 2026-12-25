#!/usr/bin/env python3
"""Checks that every place where the game can panic shows which kind it is.

docs/refactoring-plan-stage-2.md ("F. Errors") sorts them into three kinds:

- cannot happen: `.expect("...")`, `unreachable!("...")` or an assert with a
  message, each saying why it cannot;
- C's own `panic()`: a call of `game_panic()`, which carries C's text (C's
  `impossible()` is `Game::impossible()`, which does not panic);
- a value from a damaged save or bones file: none. The save codec refuses
  the file, or the code that uses the value cannot panic.

So in the game's own code, outside tests, this rejects `panic!` (except in
`game_panic()` itself), `.unwrap()`, `todo!`, `unimplemented!`,
`unreachable!()` without a message and an assert without one. It cannot tell
whether a message says why, or whether a value comes from a file.

`--list` prints every site instead: path, line, form, and the line's text.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# The game's code. The tables are data, and the other crates' panics end a
# tool, not a game.
SOURCES = "src"
LEFT_OUT = ("src/tables/", "src/bin/")
# The one function that may use `panic!`: C's panic().
PANIC_FUNCTION = "game_panic"

SITE = re.compile(
    r"\b(panic|unreachable|todo|unimplemented|assert|assert_eq|assert_ne)!\s*\("
    r"|\.(expect|unwrap)\s*\("
    r"|\b(" + PANIC_FUNCTION + r")\s*\("
)


def blank(text):
    """The text with comments, strings and character literals blanked."""
    out = []
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        if text.startswith("//", i):
            j = text.find("\n", i)
            j = n if j < 0 else j
            out.append(" " * (j - i))
            i = j
            continue
        if text.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if text.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif text.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            out.append(re.sub(r"[^\n]", " ", text[i:j]))
            i = j
            continue
        raw = re.match(r'b?r(#*)"', text[i : i + 10])
        if raw and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            close = '"' + raw.group(1)
            j = text.find(close, i + raw.end())
            j = n if j < 0 else j + len(close)
            # A string keeps its quotes, so that an empty one can be told.
            out.append('"' + re.sub(r"[^\n]", " ", text[i + 1 : j - 1]) + '"')
            i = j
            continue
        if c == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            out.append('"' + re.sub(r"[^\n]", " ", text[i + 1 : j]) + '"')
            i = j + 1
            continue
        if c == "'":
            char = re.match(r"'(\\.[^']*|[^\\'])'", text[i : i + 12])
            if char:
                out.append(" " * char.end())
                i += char.end()
                continue
        out.append(c)
        i += 1
    return "".join(out)


def closing(text, start):
    """The index of the bracket that closes the one at `start`."""
    depth = 0
    for i in range(start, len(text)):
        if text[i] in "([{":
            depth += 1
        elif text[i] in ")]}":
            depth -= 1
            if depth == 0:
                return i
    return len(text) - 1


def test_ranges(code):
    """The spans of the items under `#[cfg(test)]` or `#[cfg(all(test, ...))]`."""
    ranges = []
    for match in re.finditer(r"#\[cfg\((?:all\(\s*)?test\b[^\]]*\]", code):
        start = match.end()
        while start < len(code) and code[start] not in "{;":
            start += 1
        if start < len(code) and code[start] == "{":
            ranges.append((match.start(), closing(code, start)))
    return ranges


def arguments(code, start):
    """How many arguments the call whose `(` is at `start` has."""
    end = closing(code, start)
    inside = code[start + 1 : end]
    if not inside.strip():
        return 0
    depth, count = 0, 1
    for i, c in enumerate(inside):
        if c in "([{":
            depth += 1
        elif c in ")]}":
            depth -= 1
        elif c == "," and depth == 0 and inside[i + 1 :].strip():
            count += 1
    return count


def panic_function_span(code):
    """The span of `game_panic()`'s own body, if this file defines it."""
    match = re.search(r"\bfn\s+" + PANIC_FUNCTION + r"\b", code)
    if not match:
        return None
    start = code.find("{", match.end())
    return (match.start(), closing(code, start))


def sites(path):
    """Yields (line, form, problem or None) for each site of one file."""
    text = path.read_text()
    code = blank(text)
    tests = test_ranges(code)
    own = panic_function_span(code)
    for match in SITE.finditer(code):
        at = match.start()
        if any(start <= at <= end for start, end in tests):
            continue
        macro, method, function = match.groups()
        opening = match.end() - 1
        count = arguments(code, opening)
        problem = None
        if function:
            if own and own[0] <= at <= own[1]:
                continue  # Its definition.
            form = PANIC_FUNCTION + "()"
        elif method == "expect":
            form = ".expect()"
            if re.match(r'\(\s*""\s*\)', code[opening:]):
                problem = "an empty message"
        elif method == "unwrap":
            if count:
                continue  # Not Option's or Result's: it takes arguments.
            form, problem = ".unwrap()", "use .expect() with the reason it cannot fail"
        else:
            form = macro + "!"
            if macro == "panic":
                if own and own[0] <= at <= own[1]:
                    continue
                problem = (
                    f"use {PANIC_FUNCTION}() for C's panic(), or unreachable!() or "
                    ".expect() with the reason for what cannot happen"
                )
            elif macro in ("todo", "unimplemented"):
                problem = "not allowed in the game's code"
            elif macro == "unreachable" and count == 0:
                problem = "give the reason it cannot be reached"
            elif macro == "assert" and count < 2:
                problem = "give the reason it holds, as a message"
            elif macro in ("assert_eq", "assert_ne") and count < 3:
                problem = "give the reason it holds, as a message"
        line = code.count("\n", 0, at) + 1
        yield line, form, problem, text.split("\n")[line - 1].strip()


def main():
    listing = "--list" in sys.argv[1:]
    failures = 0
    counts = {}
    for path in sorted((ROOT / SOURCES).rglob("*.rs")):
        name = path.relative_to(ROOT).as_posix()
        if name.startswith(LEFT_OUT):
            continue
        for line, form, problem, source in sites(path):
            counts[form] = counts.get(form, 0) + 1
            if listing:
                print(f"{name}\t{line}\t{form}\t{problem or ''}\t{source}")
            elif problem:
                failures += 1
                print(f"{name}:{line}: {form}: {problem}", file=sys.stderr)
    if listing:
        return 0
    summary = ", ".join(f"{count} {form}" for form, count in sorted(counts.items()))
    if failures:
        print(f"panic-check: {failures} problems ({summary})", file=sys.stderr)
        return 1
    print(f"panic-check: no problems ({summary})")
    return 0


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
"""Compare a C oracle RNG trace with a Rust one and report the first divergence.

Both traces have one line per core RNG draw: "BOUND RESULT CALLER". The C
caller is a function name and the Rust caller is a file:line, so only bound
and result are compared; callers are printed to locate a divergence. The C
trace can contain "# begin NAME" / "# end NAME" lines; --window NAME
compares only the draws between them, and --span BEGIN END the draws from
"# begin BEGIN" to "# end END". With --windows NAME, both traces carry the
markers and each C window is compared with the Rust window in the same
place, in order.
"""

import argparse
import sys

CONTEXT = 3


def read_trace(path, begin=None, end=None):
    """The draws of the trace at `path`, or only those from the
    "# begin BEGIN" marker to the "# end END" marker."""
    draws = []
    inside = begin is None
    with open(path, encoding="utf-8") as stream:
        for line in stream:
            line = line.rstrip("\n")
            if line.startswith("# "):
                if begin is not None and line == f"# begin {begin}":
                    inside = True
                elif inside and end is not None and line == f"# end {end}":
                    return draws
                continue
            if inside and line:
                bound, result, caller = line.split(" ", 2)
                draws.append((int(bound), int(result), caller))
    if begin is not None and not inside:
        sys.exit(f"error: {path} has no '# begin {begin}' marker")
    if end is not None:
        sys.exit(f"error: {path} has no '# end {end}' marker")
    return draws


def read_windows(path, name):
    """The draws of each "# begin NAME" / "# end NAME" window of the trace
    at `path`, in order."""
    windows = []
    current = None
    with open(path, encoding="utf-8") as stream:
        for line in stream:
            line = line.rstrip("\n")
            if line == f"# begin {name}":
                current = []
            elif line == f"# end {name}":
                windows.append(current)
                current = None
            elif current is not None and line and not line.startswith("# "):
                bound, result, caller = line.split(" ", 2)
                current.append((int(bound), int(result), caller))
    return windows


def compare(c_draws, rust_draws, label=""):
    """0 if the draws agree, else 1 after reporting the first difference."""
    for index, (c_draw, rust_draw) in enumerate(zip(c_draws, rust_draws)):
        if c_draw[:2] != rust_draw[:2]:
            print(f"RNG traces diverge{label} at draw #{index}:")
            start = max(0, index - CONTEXT)
            show("C", c_draws, start, index + CONTEXT + 1)
            show("Rust", rust_draws, start, index + CONTEXT + 1)
            return 1
    if len(c_draws) != len(rust_draws):
        shorter = min(len(c_draws), len(rust_draws))
        print(
            f"RNG traces{label} agree for {shorter} draws, then C has "
            f"{len(c_draws)} and Rust has {len(rust_draws)}:"
        )
        start = max(0, shorter - CONTEXT)
        show("C", c_draws, start, shorter + CONTEXT)
        show("Rust", rust_draws, start, shorter + CONTEXT)
        return 1
    return 0


def show(label, draws, start, stop):
    print(f"  {label}:")
    for index in range(start, min(stop, len(draws))):
        bound, result, caller = draws[index]
        print(f"    #{index:<6} rn2({bound}) = {result:<6} {caller}")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("c_trace")
    parser.add_argument("rust_trace")
    windows = parser.add_mutually_exclusive_group()
    windows.add_argument("--window", help="compare only this marked C window")
    windows.add_argument(
        "--span",
        nargs=2,
        metavar=("BEGIN", "END"),
        help="compare the C draws from '# begin BEGIN' to '# end END'",
    )
    windows.add_argument(
        "--windows",
        metavar="NAME",
        help="compare each marked window of both traces, in order",
    )
    args = parser.parse_args()

    if args.windows:
        c_windows = read_windows(args.c_trace, args.windows)
        rust_windows = read_windows(args.rust_trace, args.windows)
        if len(c_windows) != len(rust_windows):
            print(
                f"C has {len(c_windows)} '{args.windows}' windows and Rust "
                f"has {len(rust_windows)}"
            )
            return 1
        for number, (c_draws, rust_draws) in enumerate(zip(c_windows, rust_windows)):
            if compare(c_draws, rust_draws, f" in window {number}"):
                return 1
        total = sum(len(w) for w in c_windows)
        print(f"Identical RNG traces: {len(c_windows)} windows, {total} core draws")
        return 0

    begin, end = args.span or (args.window, args.window)
    c_draws = read_trace(args.c_trace, begin, end)
    # A Rust trace with the same marks is cut the same way.
    with open(args.rust_trace, encoding="utf-8") as stream:
        rust_marked = begin is not None and f"# begin {begin}\n" in stream.read()
    if rust_marked:
        rust_draws = read_trace(args.rust_trace, begin, end)
    else:
        rust_draws = read_trace(args.rust_trace)
    if compare(c_draws, rust_draws):
        return 1
    print(f"Identical RNG traces: {len(c_draws)} core draws")
    return 0


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
"""Compare a C oracle RNG trace with a Rust one and report the first divergence.

Both traces have one line per core RNG draw: "BOUND RESULT CALLER". The C
caller is a function name and the Rust caller is a file:line, so only bound
and result are compared; callers are printed to locate a divergence. The C
trace can contain "# begin NAME" / "# end NAME" lines; --window NAME
compares only the draws between them.
"""

import argparse
import sys

CONTEXT = 3


def read_trace(path, window=None):
    draws = []
    inside = window is None
    with open(path, encoding="utf-8") as stream:
        for line in stream:
            line = line.rstrip("\n")
            if line.startswith("# "):
                if window is not None and line == f"# begin {window}":
                    inside = True
                elif window is not None and line == f"# end {window}":
                    return draws
                continue
            if inside and line:
                bound, result, caller = line.split(" ", 2)
                draws.append((int(bound), int(result), caller))
    if window is not None and not inside:
        sys.exit(f"error: {path} has no '# begin {window}' marker")
    if window is not None:
        sys.exit(f"error: {path} has no '# end {window}' marker")
    return draws


def show(label, draws, start, stop):
    print(f"  {label}:")
    for index in range(start, min(stop, len(draws))):
        bound, result, caller = draws[index]
        print(f"    #{index:<6} rn2({bound}) = {result:<6} {caller}")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("c_trace")
    parser.add_argument("rust_trace")
    parser.add_argument("--window", help="compare only this marked C window")
    args = parser.parse_args()

    c_draws = read_trace(args.c_trace, args.window)
    rust_draws = read_trace(args.rust_trace)

    for index, (c_draw, rust_draw) in enumerate(zip(c_draws, rust_draws)):
        if c_draw[:2] != rust_draw[:2]:
            print(f"RNG traces diverge at draw #{index}:")
            start = max(0, index - CONTEXT)
            show("C", c_draws, start, index + CONTEXT + 1)
            show("Rust", rust_draws, start, index + CONTEXT + 1)
            return 1

    if len(c_draws) != len(rust_draws):
        shorter = min(len(c_draws), len(rust_draws))
        print(
            f"RNG traces agree for {shorter} draws, then C has {len(c_draws)} "
            f"and Rust has {len(rust_draws)}:"
        )
        start = max(0, shorter - CONTEXT)
        show("C", c_draws, start, shorter + CONTEXT)
        show("Rust", rust_draws, start, shorter + CONTEXT)
        return 1

    print(f"Identical RNG traces: {len(c_draws)} core draws")
    return 0


if __name__ == "__main__":
    sys.exit(main())

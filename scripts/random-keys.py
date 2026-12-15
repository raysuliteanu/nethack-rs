#!/usr/bin/env python3
"""Writes a keystroke script of random play for compare-replay.sh.

usage: random-keys.py SEED COUNT >SCRIPT

The same SEED and COUNT always give the same COUNT commands, so the C oracle
and the Rust port can be given the same keys. Mostly the hero walks, runs,
waits and searches; now and then they fight, pick things up, use the stairs or
look around. Prompts take their defaults in the replays, so commands that need
an answer do little.
"""

import random
import sys

MOVES = "hjklyubn"
# Command, and how often it comes up.
COMMANDS = [
    (lambda r: r.choice(MOVES), 60),
    (lambda r: r.choice(MOVES).upper(), 12),
    (lambda r: "F" + r.choice(MOVES), 6),
    (lambda r: "s", 8),
    (lambda r: ".", 5),
    (lambda r: ",", 3),
    (lambda r: ">", 3),
    (lambda r: "<", 1),
    (lambda r: ":", 1),
    (lambda r: "i", 1),
]


def main() -> None:
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    seed, count = int(sys.argv[1]), int(sys.argv[2])
    rng = random.Random(seed)
    makers = [maker for maker, _ in COMMANDS]
    weights = [weight for _, weight in COMMANDS]
    for maker in rng.choices(makers, weights, k=count):
        sys.stdout.write(maker(rng))


if __name__ == "__main__":
    main()

#!/usr/bin/env bash
set -euo pipefail

# The nightly differential soak (Phase 12, item 2): the bot plays games for
# every role on COUNT seeds that the fixed sweeps never use, chosen by the
# date, at three levels of difficulty, and each game is replayed in C and
# Rust (scripts/play-sweep.sh):
#
# - plain: long games from the usual start, 5,000 commands;
# - supplied: games that start in unusual states, with the monsters and
#   things of oracle/scripts/supplies.txt, 800 commands;
# - wizard: games in wizard mode, whose commands reach deep and odd places,
#   2,000 commands.
#
# For each game that differs, it prints the start of its comparison, which
# begins with the first RNG draw that differs. FIRST, if given, replaces the
# date's first seed, to replay a night's soak.
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root

count="${1:-10}"
day=$(($(date -u +%s) / 86400))
# Above the seeds of every fixed sweep (the highest is 7000); a new block of
# seeds each night, repeating after about 13 years.
first="${2:-$((10000 + (day % 5000) * count))}"
last=$((first + count - 1))
printf 'Soak: seeds %d to %d\n' "$first" "$last"
mapfile -t seeds < <(seq "$first" "$last")

failed=0
output="$(mktemp)"
trap 'rm -f "$output"' EXIT

sweep() {
    local kind="$1"
    shift
    printf '\n=== %s\n' "$kind"
    if ! "$root/scripts/play-sweep.sh" "$@" "${seeds[@]}" | tee "$output"; then
        failed=1
    fi
    # "differs ROLE SEED: LOG"
    sed -n 's/^differs \([^ ]*\) \([^:]*\): \(.*\)$/\1 \2 \3/p' "$output" |
        while read -r role seed log; do
            printf '\n--- %s, %s on seed %s\n' "$kind" "$role" "$seed"
            head -40 "$log"
        done
}

sweep plain 5000
sweep supplied --supplies "$root/oracle/scripts/supplies.txt" 800
sweep wizard --wizard 2000
exit "$failed"

#!/usr/bin/env bash
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
# shellcheck source=scripts/lane.sh
source "$root/scripts/lane.sh"
readonly build_dir="$root/reference/build/${lane}-libnh-5.0.0"

# Plays a keystroke SCRIPT (raw bytes, used exactly as written) in the C
# shim oracle and in the Rust replay driver for each seed given (default 1),
# then compares the full RNG trace, the window trace and the state lines,
# in that order, and reports the first difference.
if [[ $# -lt 1 ]]; then
    printf 'usage: %s SCRIPT [SEED...]\n' "$0" >&2
    exit 2
fi
script="$(cd -- "$(dirname -- "$1")" && pwd)/$(basename -- "$1")"
readonly script
shift
seeds=("$@")
if [[ ${#seeds[@]} -eq 0 ]]; then
    seeds=(1)
fi

"$root/scripts/build-lua.sh"
"$root/scripts/build-shim-oracle.sh"

mkdir -p "$root/reference/oracle"
printf '# Empty oracle system configuration\n' >"$root/reference/oracle/sysconf"
cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
    "$root/reference/oracle/"
: >"$root/reference/oracle/perm"
cargo build --quiet --bin replay

for seed in "${seeds[@]}"; do
    playground="$(mktemp -d "$root/reference/oracle/replay.XXXXXX")"
    cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
        "$root/reference/oracle/sysconf" "$playground/"
    : >"$playground/perm"
    mkdir "$playground/rust"

    NETHACK_ORACLE_SEED="$seed" NETHACK_ORACLE_DUNGEON_SEED="$seed" \
        NETHACK_ORACLE_RNG_TRACE="$playground/c-rng.txt" \
        "$build_dir/oracle/shim-oracle" "$playground" "$script" \
        >"$playground/stdout.log"
    cargo run --quiet --bin replay -- --seed "$seed" "$script" "$playground/rust"

    if ! "$root/scripts/compare-rng-trace.py" \
        "$playground/c-rng.txt" "$playground/rust/rng.txt" >"$playground/compare.log" \
        || ! diff -u "$playground/startup.jsonl" "$playground/rust/trace.jsonl" \
            >>"$playground/compare.log" \
        || ! diff -u "$playground/state.jsonl" "$playground/rust/state.jsonl" \
            >>"$playground/compare.log"; then
        printf 'Seed %s differs (%s):\n' "$seed" "$playground" >&2
        head -40 "$playground/compare.log" >&2
        exit 1
    fi
    if [[ ${#seeds[@]} -eq 1 ]]; then
        cat "$playground/compare.log"
        printf 'Identical replay: %s\n' "$playground"
    else
        rm -rf "$playground"
    fi
done
if [[ ${#seeds[@]} -gt 1 ]]; then
    printf 'Identical replays for %d seeds\n' "${#seeds[@]}"
fi

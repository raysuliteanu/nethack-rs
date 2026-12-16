#!/usr/bin/env bash
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
# shellcheck source=scripts/lane.sh
source "$root/scripts/lane.sh"
readonly build_dir="$root/reference/build/${lane}-libnh-5.0.0"

"$root/scripts/build-lua.sh"
"$root/scripts/build-shim-oracle.sh"

# Builds every level of the dungeon in one game, in C (the shim oracle with
# NETHACK_ORACLE_ALL_LEVELS) and in Rust (dump_levels), for each seed given
# (default 1), and compares each level's RNG draws, then the levels.
seeds=("$@")
if [[ ${#seeds[@]} -eq 0 ]]; then
    seeds=(1)
fi

mkdir -p "$root/reference/oracle"
printf '# Oracle system configuration\nWIZARDS=*\n' >"$root/reference/oracle/sysconf"
cargo build --quiet --release --bin dump_levels
readonly dump_levels="$root/target/release/dump_levels"

for seed in "${seeds[@]}"; do
    playground="$(mktemp -d "$root/reference/oracle/levels.XXXXXX")"
    cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
        "$root/reference/oracle/sysconf" "$playground/"
    : >"$playground/perm"

    NETHACK_ORACLE_SEED="$seed" \
        NETHACK_ORACLE_ALL_LEVELS=1 \
        NETHACK_ORACLE_RNG_TRACE="$playground/c-rng.txt" \
        NETHACK_ORACLE_LEVEL_DUMP="$playground/c-levels.txt" \
        "$build_dir/oracle/shim-oracle" "$playground" \
        "$root/oracle/scripts/smoke.keys" >"$playground/stdout.log"
    "$dump_levels" --seed "$seed" \
        "$playground/rust-levels.txt" "$playground/rust-rng.txt"
    # The RNG traces go first: when a level differs, they show where.
    if ! "$root/scripts/compare-rng-trace.py" --windows mklev \
        "$playground/c-rng.txt" "$playground/rust-rng.txt" >"$playground/rng.log" \
        || ! diff -u "$playground/c-levels.txt" "$playground/rust-levels.txt" \
            >>"$playground/rng.log"; then
        printf 'Seed %s differs (%s):\n' "$seed" "$playground" >&2
        head -40 "$playground/rng.log" >&2
        exit 1
    fi
    if [[ ${#seeds[@]} -eq 1 ]]; then
        cat "$playground/rng.log"
        printf 'Identical levels: %s\n' "$playground/c-levels.txt"
    else
        rm -rf "$playground"
    fi
done
if [[ ${#seeds[@]} -gt 1 ]]; then
    printf 'Identical RNG traces and levels of every level for %d seeds\n' \
        "${#seeds[@]}"
fi

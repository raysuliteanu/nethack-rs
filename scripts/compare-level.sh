#!/usr/bin/env bash
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
# shellcheck source=scripts/lane.sh
source "$root/scripts/lane.sh"
readonly build_dir="$root/reference/build/${lane}-libnh-5.0.0"

"$root/scripts/build-lua.sh"
"$root/scripts/build-shim-oracle.sh"

# Compares level 1 from C mklev() with the Rust dump_level for each seed
# given (default 1). The seed is the game seed (NETHACK_ORACLE_SEED), which
# mklev() reseeds from, and the init_dungeons() reset seed.
seeds=("$@")
if [[ ${#seeds[@]} -eq 0 ]]; then
    seeds=(1)
fi

mkdir -p "$root/reference/oracle"
printf '# Empty oracle system configuration\n' >"$root/reference/oracle/sysconf"
cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
    "$root/reference/oracle/"
: >"$root/reference/oracle/perm"
cargo build --quiet --bin dump_level

for seed in "${seeds[@]}"; do
    playground="$(mktemp -d "$root/reference/oracle/level.XXXXXX")"
    cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
        "$root/reference/oracle/sysconf" "$playground/"
    : >"$playground/perm"

    NETHACK_ORACLE_SEED="$seed" NETHACK_ORACLE_DUNGEON_SEED="$seed" \
        NETHACK_ORACLE_RNG_TRACE="$playground/c-rng.txt" \
        NETHACK_ORACLE_LEVEL_DUMP="$playground/c-levels.txt" \
        "$build_dir/oracle/shim-oracle" "$playground" \
        "$root/oracle/scripts/smoke.keys" >"$playground/stdout.log"
    # The dump has one block per level made; level 1 is the first.
    awk 'NR > 1 && /^level / { exit } { print }' "$playground/c-levels.txt" \
        >"$playground/level.txt"
    cargo run --quiet --bin dump_level -- --seed "$seed" \
        "$playground/rust-level.txt" "$playground/rust-rng.txt"
    # The RNG trace goes first: when the level differs, it shows where.
    if ! "$root/scripts/compare-rng-trace.py" --window mklev \
        "$playground/c-rng.txt" "$playground/rust-rng.txt" >"$playground/rng.log" \
        || ! diff -u "$playground/level.txt" "$playground/rust-level.txt" \
            >>"$playground/rng.log"; then
        printf 'Seed %s differs (%s):\n' "$seed" "$playground" >&2
        head -40 "$playground/rng.log" >&2
        exit 1
    fi
    if [[ ${#seeds[@]} -eq 1 ]]; then
        cat "$playground/rng.log"
        printf 'Identical level: %s\n' "$playground/level.txt"
    else
        rm -rf "$playground"
    fi
done
if [[ ${#seeds[@]} -gt 1 ]]; then
    printf 'Identical RNG traces and levels for %d seeds\n' "${#seeds[@]}"
fi

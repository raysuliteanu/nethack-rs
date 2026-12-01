#!/usr/bin/env bash
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
# shellcheck source=scripts/lane.sh
source "$root/scripts/lane.sh"
readonly build_dir="$root/reference/build/${lane}-libnh-5.0.0"

"$root/scripts/build-lua.sh"
"$root/scripts/build-shim-oracle.sh"

# Compares C and Rust dungeon initialization for each seed given (default 1).
# The seed is the RNG state both sides reset to at the start of
# init_dungeons(); the game seed before that stays at 1.
seeds=("$@")
if [[ ${#seeds[@]} -eq 0 ]]; then
    seeds=(1)
fi

mkdir -p "$root/reference/oracle"
printf '# Empty oracle system configuration\n' >"$root/reference/oracle/sysconf"
cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
    "$root/reference/oracle/"
: >"$root/reference/oracle/perm"
cargo build --quiet --bin dump_dungeon

for seed in "${seeds[@]}"; do
    playground="$(mktemp -d "$root/reference/oracle/dungeon.XXXXXX")"
    cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
        "$root/reference/oracle/sysconf" "$playground/"
    : >"$playground/perm"

    NETHACK_ORACLE_SEED=1 NETHACK_ORACLE_DUNGEON_SEED="$seed" \
        NETHACK_ORACLE_RNG_TRACE="$playground/c-rng.txt" \
        "$build_dir/oracle/shim-oracle" "$playground" \
        "$root/oracle/scripts/smoke.keys" >"$playground/stdout.log"
    test -f "$playground/topology.txt"
    cargo run --quiet --bin dump_dungeon -- --seed "$seed" \
        "$playground/rust-topology.txt" "$playground/rust-rng.txt"
    # The RNG trace goes first: when the topology differs, it shows where.
    if ! "$root/scripts/compare-rng-trace.py" --window init_dungeons \
        "$playground/c-rng.txt" "$playground/rust-rng.txt" >"$playground/rng.log" \
        || ! diff -u "$playground/topology.txt" "$playground/rust-topology.txt" \
            >>"$playground/rng.log"; then
        printf 'Seed %s differs:\n' "$seed" >&2
        cat "$playground/rng.log" >&2
        exit 1
    fi
    if [[ ${#seeds[@]} -eq 1 ]]; then
        cat "$playground/rng.log"
        printf 'Identical dungeon topology: %s\n' "$playground/topology.txt"
    else
        rm -rf "$playground"
    fi
done
if [[ ${#seeds[@]} -gt 1 ]]; then
    printf 'Identical RNG traces and dungeon topology for %d seeds\n' "${#seeds[@]}"
fi

#!/usr/bin/env bash
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
# shellcheck source=scripts/lane.sh
source "$root/scripts/lane.sh"
readonly build_dir="$root/reference/build/${lane}-libnh-5.0.0"

"$root/scripts/build-lua.sh"
"$root/scripts/build-shim-oracle.sh"

mkdir -p "$root/reference/oracle"
playground="$(mktemp -d "$root/reference/oracle/dungeon.XXXXXX")"
printf '# Empty oracle system configuration\n' >"$root/reference/oracle/sysconf"
cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
    "$root/reference/oracle/sysconf" "$playground/"
cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
    "$root/reference/oracle/"
: >"$playground/perm"
: >"$root/reference/oracle/perm"

NETHACK_ORACLE_SEED=1 NETHACK_ORACLE_RNG_TRACE="$playground/c-rng.txt" \
    "$build_dir/oracle/shim-oracle" "$playground" >"$playground/stdout.log"
test -f "$playground/topology.txt"
cargo run --quiet --bin dump_dungeon -- \
    "$playground/rust-topology.txt" "$playground/rust-rng.txt"
# The RNG trace goes first: when the topology differs, it shows where.
"$root/scripts/compare-rng-trace.py" --window init_dungeons \
    "$playground/c-rng.txt" "$playground/rust-rng.txt"
diff -u "$playground/topology.txt" "$playground/rust-topology.txt"
printf 'Identical dungeon topology: %s\n' "$playground/topology.txt"

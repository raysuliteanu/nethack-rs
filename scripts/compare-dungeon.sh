#!/usr/bin/env bash
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
readonly build_dir="$root/target/build/macos-libnh-5.0.0"

"$root/scripts/build-lua.sh"
"$root/scripts/build-shim-oracle.sh"

playground="$(mktemp -d "$root/target/oracle/dungeon.XXXXXX")"
printf '# Empty oracle system configuration\n' >"$root/target/oracle/sysconf"
cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
    "$root/target/oracle/sysconf" "$playground/"
cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
    "$root/target/oracle/"
: >"$playground/perm"
: >"$root/target/oracle/perm"

NETHACK_ORACLE_SEED=1 "$build_dir/oracle/shim-oracle" "$playground" \
    >"$playground/stdout.log"
test -f "$playground/topology.txt"
cargo run --quiet --bin dump_dungeon -- "$playground/rust-topology.txt"
diff -u "$playground/topology.txt" "$playground/rust-topology.txt"
printf 'Identical dungeon topology: %s\n' "$playground/topology.txt"

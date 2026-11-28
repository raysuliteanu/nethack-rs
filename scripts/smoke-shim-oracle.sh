#!/usr/bin/env bash
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
readonly build_dir="$root/target/build/macos-libnh-5.0.0"

"$root/scripts/build-shim-oracle.sh"

run_once() {
    local playground
    playground="$(mktemp -d "$root/target/oracle/startup.XXXXXX")"
    printf '# Empty oracle system configuration\n' >"$root/target/oracle/sysconf"
    cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
        "$root/target/oracle/sysconf" "$playground/"
    cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
        "$root/target/oracle/"
    : >"$playground/perm"
    : >"$root/target/oracle/perm"
    rm -f "$root/target/oracle/Oracle.0" "$root/target/oracle/oracle.0" \
        "$root/target/oracle/Oracle" "$root/target/oracle/Oracle.gz"

    NETHACK_ORACLE_SEED="${NETHACK_ORACLE_SEED:-1}" \
        "$build_dir/oracle/shim-oracle" "$playground" \
        >"$playground/stdout.log"

    if ! python3 - "$playground/startup.jsonl" <<'PY'
import json
import sys

path = sys.argv[1]
with open(path, encoding="utf-8") as stream:
    events = [json.loads(line) for line in stream if line.strip()]
names = {event["event"] for event in events}
required = {
    "shim_create_nhwindow",
    "shim_putstr",
    "shim_print_glyph",
    "script_end",
}
missing = required - names
assert not missing, f"missing events: {sorted(missing)}"
print(f"validated {len(events)} events in {path}", file=sys.stderr)
PY
    then
        return 1
    fi
    printf '%s\n' "$playground"
}

mkdir -p "$root/target/oracle"
first="$(run_once)"
second="$(run_once)"
diff -u "$first/startup.jsonl" "$second/startup.jsonl"
printf 'Identical startup traces:\n  %s\n  %s\n' \
    "$first/startup.jsonl" "$second/startup.jsonl"

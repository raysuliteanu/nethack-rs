#!/usr/bin/env bash
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
# shellcheck source=scripts/lane.sh
source "$root/scripts/lane.sh"
readonly build_dir="$root/reference/build/${lane}-libnh-5.0.1"

"$root/scripts/build-shim-oracle.sh"

run_once() {
    local playground
    playground="$(mktemp -d "$root/reference/oracle/startup.XXXXXX")"
    printf '# Oracle system configuration\nWIZARDS=*\n' >"$root/reference/oracle/sysconf"
    cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
        "$root/reference/oracle/sysconf" "$playground/"
    cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
        "$root/reference/oracle/"
    : >"$playground/perm"
    : >"$root/reference/oracle/perm"
    rm -f "$root/reference/oracle/Oracle.0" "$root/reference/oracle/oracle.0" \
        "$root/reference/oracle/Oracle" "$root/reference/oracle/Oracle.gz"

    NETHACK_ORACLE_SEED="${NETHACK_ORACLE_SEED:-1}" \
        "$build_dir/oracle/shim-oracle" "$playground" \
        "$root/oracle/scripts/smoke.keys" \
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

mkdir -p "$root/reference/oracle"
first="$(run_once)"
second="$(run_once)"
diff -u "$first/startup.jsonl" "$second/startup.jsonl"
printf 'Identical startup traces:\n  %s\n  %s\n' \
    "$first/startup.jsonl" "$second/startup.jsonl"

#!/usr/bin/env bash
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
# shellcheck source=scripts/lane.sh
source "$root/scripts/lane.sh"
readonly build_dir="$root/reference/build/${lane}-libnh-5.0.0"

# Plays a monster-free keystroke SCRIPT (as move-sweep does) in the C shim
# oracle only, for every valid role, race, gender and alignment and each
# SEED, and counts the runs whose messages show each feature happening.
# A replay that matches C proves nothing about a feature it never reaches,
# so this shows what a scenario actually exercises.
if [[ $# -lt 2 ]]; then
    printf 'usage: %s SCRIPT SEED...\n' "$0" >&2
    exit 2
fi
script="$(cd -- "$(dirname -- "$1")" && pwd)/$(basename -- "$1")"
readonly script
shift

"$root/scripts/build-shim-oracle.sh" >/dev/null

# Each feature and the pattern of the message that shows it.
features=(
    "door-opens:The door opens"
    "door-resists:The door resists"
    "boulder-pushed:effort you move"
    "boulder-stuck:but in vain"
    "stairs-down:descend the stairs"
    "stairs-up:climb up the stairs"
    "hidden-found:You find a hidden"
    "objects-seen:You see here|Things that are here|There are"
    "engraving-read:You read: "
    "hunger:feel hungry|feel weak"
    "attribute-change:must have been|haven't been"
    "no-travel-path:no travel path|stop, unsure"
)
declare -A hits=()
total=0
work="$(mktemp -d "$root/reference/oracle/features.XXXXXX")"
trap 'rm -rf "$work"' EXIT
while read -r role race gender align; do
    for seed in "$@"; do
        playground="$work/run"
        mkdir "$playground"
        cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
            "$playground/"
        printf '# Empty oracle system configuration\n' >"$playground/sysconf"
        : >"$playground/perm"
        (cd "$playground" && env NETHACK_ORACLE_ROLE="$role" NETHACK_ORACLE_RACE="$race" \
            NETHACK_ORACLE_GENDER="$gender" NETHACK_ORACLE_ALIGN="$align" \
            NETHACK_ORACLE_NO_MONSTERS=1 NETHACK_ORACLE_OPTIONS=pettype:none \
            NETHACK_ORACLE_SEED="$seed" \
            "$build_dir/oracle/shim-oracle" "$playground" "$script" >/dev/null 2>&1) || true
        total=$((total + 1))
        for feature in "${features[@]}"; do
            if rg -q -- "${feature#*:}" "$playground/startup.jsonl"; then
                hits[${feature%%:*}]=$((${hits[${feature%%:*}]:-0} + 1))
            fi
        done
        rm -rf "$playground"
    done
done < <("$root/scripts/replay-sweep.sh" --list-combinations)
printf '%s: %d runs\n' "$(basename -- "$script")" "$total"
for feature in "${features[@]}"; do
    printf '  %-17s %d\n' "${feature%%:*}" "${hits[${feature%%:*}]:-0}"
done

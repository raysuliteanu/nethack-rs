#!/usr/bin/env bash
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"

# Plays a keystroke SCRIPT with compare-replay.sh for every valid role,
# race, gender and alignment, each over the seeds given (default 1-20), and
# stops at the first difference. The combinations are the ones C's
# ok_role(), ok_race(), ok_gend() and ok_align() allow, from the allow masks
# in the generated role tables. Options before SCRIPT (--options O,
# --no-monsters) are passed on to compare-replay.sh.
passed=()
list_only=""
while [[ ${1:-} == --* ]]; do
    case "$1" in
    --list-combinations)
        list_only=1
        shift
        ;;
    --options)
        passed+=("$1" "${2:?--options needs options}")
        shift 2
        ;;
    --no-monsters | --prompts)
        passed+=("$1")
        shift
        ;;
    *)
        printf 'unknown option %s\n' "$1" >&2
        exit 2
        ;;
    esac
done
if [[ -z $list_only && $# -lt 1 ]]; then
    printf 'usage: %s [--options O] [--no-monsters] SCRIPT [SEED...]\n' "$0" >&2
    exit 2
fi
script="${1:-}"
[[ $# -gt 0 ]] && shift
seeds=("$@")
if [[ ${#seeds[@]} -eq 0 ]]; then
    # shellcheck disable=SC2207 # seq prints one number a line
    seeds=($(seq 1 20))
fi

# Prints "role race gender alignment" filecodes, one combination a line.
combinations() {
    python3 -I - "$root/src/tables/roles.rs" <<'EOF'
import re, sys

text = open(sys.argv[1], encoding="utf-8").read()

def table(name, kind):
    body = text.split(f"pub static {name}:", 1)[1].split("];", 1)[0]
    return [
        (m.group(1), int(m.group(2)))
        for m in re.finditer(
            kind + r" \{.*?file_code: Some\(\"(\w+)\"\).*?allow: (\d+)", body
        )
    ]

roles = table("ROLES", "Role")
races = table("RACES", "Race")
genders = table("GENDERS", "Gender")
aligns = table("ALIGNS", "AlignmentChoice")
ROLE_RACEMASK = 0x0FF8
for role, rallow in roles:
    for race, callow in races:
        # A race's allow mask has its own race bit.
        if not rallow & callow & ROLE_RACEMASK:
            continue
        for gender, gallow in genders:
            if not (rallow & gallow and callow & gallow):
                continue
            for align, aallow in aligns:
                if rallow & aallow and callow & aallow:
                    print(role, race, gender, align)
EOF
}

if [[ -n $list_only ]]; then
    combinations
    exit 0
fi
count=0
while read -r role race gender align; do
    # compare-replay.sh reports a difference on stderr and fails.
    "$root/scripts/compare-replay.sh" --role "$role" --race "$race" \
        --gender "$gender" --align "$align" "${passed[@]}" "$script" "${seeds[@]}" \
        </dev/null >/dev/null
    count=$((count + 1))
done < <(combinations)
if [[ $count -eq 0 ]]; then
    printf 'no role combinations found in %s\n' "$root/src/tables/roles.rs" >&2
    exit 1
fi
printf 'Identical replays for %d combinations, %d seeds each\n' "$count" "${#seeds[@]}"

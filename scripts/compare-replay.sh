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
#
# With --role R, the hero is that role and role_init() picks the race,
# gender and alignment that --race, --gender and --align do not give;
# otherwise both sides use the oracle's default lawful male human
# Archeologist. With --rng-through STEP, only the draws from the start of
# newgame() to the "# end STEP" mark are compared, and
# not the window trace or state lines, for a new game ported up to STEP.
# With --no-window, the RNG trace and state lines are compared, not the
# window trace. With --map, they are compared with the map the window trace
# draws (its print_glyph events in order), not the rest of it. With
# --options O, both sides also take options O (NETHACKOPTIONS syntax); with
# --options-file F, F is the player's .nethackrc; with
# --no-monsters, no monster is made from the start of newgame() (C's
# debug_mongen), for Phase 7's monster-free scenarios. With --prompts, the
# script answers prompts and menus, which otherwise take their defaults.
# With --wizard, the game is in wizard mode.
# With --supplies S, the hero starts with the things and monsters that S
# lists (see nethack_verification::oracle_startup::OracleOptions).
role=""
race=""
gender=""
align=""
role_options=()
c_role_env=()
options_file=""
rng_through=""
no_window=""
map_only=""
game_options=()
c_game_env=()
while [[ ${1:-} == --* ]]; do
    case "$1" in
    --role)
        role="${2:?--role needs a role}"
        ;;
    --race)
        race="${2:?--race needs a race}"
        ;;
    --gender)
        gender="${2:?--gender needs a gender}"
        ;;
    --align)
        align="${2:?--align needs an alignment}"
        ;;
    --rng-through)
        rng_through="${2:?--rng-through needs a trace mark}"
        ;;
    --options)
        game_options+=(--options "${2:?--options needs options}")
        c_game_env+=(NETHACK_ORACLE_OPTIONS="$2")
        ;;
    --options-file)
        options_file="${2:?--options-file needs a file}"
        game_options+=(--options-file "$2")
        ;;
    --supplies)
        game_options+=(--supplies "${2:?--supplies needs a list}")
        c_game_env+=(NETHACK_ORACLE_SUPPLIES="$2")
        ;;
    --wizard)
        game_options+=(--wizard)
        c_game_env+=(NETHACK_ORACLE_WIZARD=1)
        shift
        continue
        ;;
    --prompts)
        game_options+=(--prompts)
        c_game_env+=(NETHACK_ORACLE_PROMPTS=1)
        shift
        continue
        ;;
    --no-monsters)
        game_options+=(--no-monsters)
        c_game_env+=(NETHACK_ORACLE_NO_MONSTERS=1)
        shift
        continue
        ;;
    --no-window)
        no_window=1
        shift
        continue
        ;;
    --map)
        map_only=1
        shift
        continue
        ;;
    *)
        printf 'unknown option %s\n' "$1" >&2
        exit 2
        ;;
    esac
    shift 2
done
if [[ -n $role ]]; then
    role_options=(--role "$role" --race "$race" --gender "$gender" --align "$align")
    c_role_env=(NETHACK_ORACLE_ROLE="$role" NETHACK_ORACLE_RACE="$race"
        NETHACK_ORACLE_GENDER="$gender" NETHACK_ORACLE_ALIGN="$align")
elif [[ -n $race$gender$align ]]; then
    printf -- '--race, --gender and --align need --role\n' >&2
    exit 2
fi
hero="$(printf '%s ' "$role" "$race" "$gender" "$align" | xargs)"
readonly hero
if [[ $# -lt 1 ]]; then
    printf 'usage: %s [--role R [--race R] [--gender G] [--align A]] [--rng-through STEP]\n       [--options O] [--options-file F] [--supplies S] [--no-monsters] [--prompts] [--wizard] [--no-window | --map] SCRIPT [SEED...]\n' \
        "$0" >&2
    exit 2
fi
script="$(cd -- "$(dirname -- "$1")" && pwd)/$(basename -- "$1")"
readonly script
shift
seeds=("$@")
if [[ ${#seeds[@]} -eq 0 ]]; then
    seeds=(1)
fi

# replay-scenarios.py builds once, then runs many of these at a time with
# REPLAY_BUILT set.
if [[ -z ${REPLAY_BUILT:-} ]]; then
    "$root/scripts/build-lua.sh"
    "$root/scripts/build-shim-oracle.sh"

    mkdir -p "$root/reference/oracle"
    printf '# Oracle system configuration\nWIZARDS=*\n' >"$root/reference/oracle/sysconf"
    cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
        "$root/reference/oracle/"
    : >"$root/reference/oracle/perm"
    cargo build --quiet -p nethack-verification --bin replay
fi

# The print_glyph events of a window trace, without their sequence numbers.
map_events() {
    python3 -c '
import json, sys
for line in open(sys.argv[1], encoding="utf-8"):
    event = json.loads(line)
    if event["event"] == "shim_print_glyph":
        del event["seq"]
        print(json.dumps(event, sort_keys=True))
' "$1"
}

for seed in "${seeds[@]}"; do
    playground="$(mktemp -d "$root/reference/oracle/replay.XXXXXX")"
    cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
        "$root/reference/oracle/sysconf" "$playground/"
    : >"$playground/perm"
    mkdir "$playground/rust"
    if [[ -n $options_file ]]; then
        cp "$options_file" "$playground/.nethackrc"
    fi

    env "${c_role_env[@]}" "${c_game_env[@]}" NETHACK_ORACLE_SEED="$seed" \
        NETHACK_ORACLE_RNG_TRACE="$playground/c-rng.txt" \
        "$build_dir/oracle/shim-oracle" "$playground" "$script" \
        >"$playground/stdout.log"
    # del_light_source() prints an address, which differs each time (UB-069).
    perl -pi -e 's/id=0x[0-9a-f]+/id=0x0/g' "$playground/startup.jsonl"
    "$root/target/debug/replay" --seed "$seed" "${role_options[@]}" "${game_options[@]}" \
        "$script" "$playground/rust"
    # So does the timer list, for objects and monsters.
    perl -pi -e 's/((?:object|monster) +\w+)\(0x[0-9a-f]+\)/$1(0x0)/g' \
        "$playground/startup.jsonl" "$playground/rust/trace.jsonl"
    "$root/scripts/normalize-version.py" \
        "$playground/startup.jsonl" "$playground/rust/trace.jsonl"

    if [[ -n $rng_through ]]; then
        compared=0
        "$root/scripts/compare-rng-trace.py" --span newgame "$rng_through" \
            "$playground/c-rng.txt" "$playground/rust/rng.txt" \
            >"$playground/compare.log" || compared=1
    elif [[ -n $map_only ]]; then
        compared=0
        "$root/scripts/compare-rng-trace.py" \
            "$playground/c-rng.txt" "$playground/rust/rng.txt" >"$playground/compare.log" \
            && diff -u "$playground/state.jsonl" "$playground/rust/state.jsonl" \
                >>"$playground/compare.log" \
            && diff -u <(map_events "$playground/startup.jsonl") \
                <(map_events "$playground/rust/trace.jsonl") \
                >>"$playground/compare.log" || compared=1
    elif [[ -n $no_window ]]; then
        compared=0
        "$root/scripts/compare-rng-trace.py" \
            "$playground/c-rng.txt" "$playground/rust/rng.txt" >"$playground/compare.log" \
            && diff -u "$playground/state.jsonl" "$playground/rust/state.jsonl" \
                >>"$playground/compare.log" || compared=1
    else
        compared=0
        "$root/scripts/compare-rng-trace.py" \
            "$playground/c-rng.txt" "$playground/rust/rng.txt" >"$playground/compare.log" \
            && diff -u "$playground/startup.jsonl" "$playground/rust/trace.jsonl" \
                >>"$playground/compare.log" \
            && diff -u "$playground/state.jsonl" "$playground/rust/state.jsonl" \
                >>"$playground/compare.log" || compared=1
    fi
    if [[ $compared -ne 0 ]]; then
        printf 'Seed %s%s differs (%s):\n' "$seed" "${hero:+ ($hero)}" "$playground" >&2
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
    printf 'Identical replays for %d seeds%s\n' "${#seeds[@]}" "${hero:+ ($hero)}"
fi

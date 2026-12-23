#!/usr/bin/env bash
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
# shellcheck source=scripts/lane.sh
source "$root/scripts/lane.sh"
readonly build_dir="$root/reference/build/${lane}-libnh-5.0.0"

# Compares C and Rust new-game setup up to the end of init_dungeons(): every
# RNG draw from the start of newgame(), then the dungeon topology, for each
# seed given (default 1). The seed is the game seed (NETHACK_ORACLE_SEED).
# With --role R, the hero is that role and role_init() picks the race,
# gender and alignment; otherwise both sides use the oracle's default
# lawful male human Archeologist.
#
# Seeds run at once, one for each CPU: the script runs itself with --one for
# each seed once everything is built.
one=""
if [[ ${1:-} == --one ]]; then
    one=1
    shift
fi
role=""
role_options=()
c_role_env=()
if [[ ${1:-} == --role ]]; then
    role="${2:?--role needs a role}"
    shift 2
    role_options=(--role "$role" --race "" --gender "" --align "")
    c_role_env=(NETHACK_ORACLE_ROLE="$role" NETHACK_ORACLE_RACE=
        NETHACK_ORACLE_GENDER= NETHACK_ORACLE_ALIGN=)
fi
seeds=("$@")
if [[ ${#seeds[@]} -eq 0 ]]; then
    seeds=(1)
fi

# Compares one seed; false if it differs. An only seed keeps its files.
compare_seed() {
    local seed="$1" playground
    playground="$(mktemp -d "$root/reference/oracle/dungeon.XXXXXX")"
    cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
        "$root/reference/oracle/sysconf" "$playground/"
    : >"$playground/perm"

    env "${c_role_env[@]}" NETHACK_ORACLE_SEED="$seed" \
        NETHACK_ORACLE_RNG_TRACE="$playground/c-rng.txt" \
        "$build_dir/oracle/shim-oracle" "$playground" /dev/null \
        >"$playground/stdout.log"
    # With no keystrokes, the shim writes topology.txt at the first input
    # request, before the hero can move (and, say, fall to level 2).
    test -f "$playground/topology.txt"
    "$root/target/debug/dump_dungeon" --seed "$seed" "${role_options[@]}" \
        "$playground/rust-topology.txt" "$playground/rust-rng.txt"
    # The RNG trace goes first: when the topology differs, it shows where.
    if ! "$root/scripts/compare-rng-trace.py" --span newgame init_dungeons \
        "$playground/c-rng.txt" "$playground/rust-rng.txt" >"$playground/rng.log" \
        || ! diff -u "$playground/topology.txt" "$playground/rust-topology.txt" \
            >>"$playground/rng.log"; then
        printf 'Seed %s%s differs (%s):\n' "$seed" "${role:+ ($role)}" "$playground" >&2
        cat "$playground/rng.log" >&2
        return 1
    fi
    if [[ -z $one && ${#seeds[@]} -eq 1 ]]; then
        cat "$playground/rng.log"
        printf 'Identical dungeon topology: %s\n' "$playground/topology.txt"
    else
        rm -rf "$playground"
    fi
}

# Any failure exits with 255, which makes xargs start no more seeds. (Not
# `compare_seed || exit 255`: that would turn off set -e inside it.)
if [[ -n $one ]]; then
    set -E
    trap 'exit 255' ERR
    compare_seed "${seeds[0]}"
    exit 0
fi

"$root/scripts/build-lua.sh"
"$root/scripts/build-shim-oracle.sh"

mkdir -p "$root/reference/oracle"
printf '# Oracle system configuration\nWIZARDS=*\n' >"$root/reference/oracle/sysconf"
cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
    "$root/reference/oracle/"
: >"$root/reference/oracle/perm"
cargo build --quiet -p nethack-verification --bin dump_dungeon

if [[ ${#seeds[@]} -eq 1 ]]; then
    compare_seed "${seeds[0]}"
else
    printf '%s\n' "${seeds[@]}" \
        | xargs -P "$(getconf _NPROCESSORS_ONLN)" -n 1 "$0" --one ${role:+--role "$role"}
    printf 'Identical RNG traces and dungeon topology for %d seeds%s\n' \
        "${#seeds[@]}" "${role:+ ($role)}"
fi

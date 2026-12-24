#!/usr/bin/env bash
set -euo pipefail

# Times the port against the C build on the same work, with hyperfine:
#
# - levels: every level of the dungeon built in one game (the shim oracle's
#   NETHACK_ORACLE_ALL_LEVELS against dump_levels);
# - turns: a game of COMMANDS commands of the bot (the verification package's
#   explore), replayed (the shim oracle against its replay);
# - save: restoring that game and saving it again at once.
#
# Both sides are the oracle drivers that the comparisons use, built as the
# lane's hints build C and as `cargo build --release` builds Rust; both write
# the same RNG and window traces, so the ratios are what counts, not the
# times. Each run gets a fresh playground. Results go to
# reference/bench/<lane>.md as well as the terminal.
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
# shellcheck source=scripts/lane.sh
source "$root/scripts/lane.sh"
readonly build_dir="$root/reference/build/${lane}-libnh-5.0.1"
readonly shim="$build_dir/oracle/shim-oracle"
readonly release="$root/target/release"

commands="${1:-1000}"
seed="${2:-1}"
role=Val

if ! command -v hyperfine >/dev/null; then
    printf 'bench-compare needs hyperfine (cargo install hyperfine)\n' >&2
    exit 1
fi

"$root/scripts/build-lua.sh"
"$root/scripts/build-shim-oracle.sh"
cargo build --quiet --release -p nethack-verification --bin dump_levels --bin replay --bin explore
mkdir -p "$root/reference/oracle" "$root/reference/bench"
printf '# Oracle system configuration\nWIZARDS=*\n' >"$root/reference/oracle/sysconf"

work="$(mktemp -d "$root/reference/bench/work.XXXXXX")"
# Everything this deletes is in $work, which mktemp has just made.
[[ $work == "$root/reference/bench/work."* ]] || exit 1
trap 'rm -rf "${work:?}"' EXIT

# An installed but unused playground, as replay-sessions.py makes one.
new_playground() {
    rm -rf "${1:?}"
    mkdir -p "$1/save" "$1/rust"
    cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" \
        "$root/reference/oracle/sysconf" "$1/"
    touch "$1"/{perm,record,logfile,xlogfile,livelog}
}

# The bot's game, then the same keys with a save at the end, played by C to
# leave the save file that the save benchmark starts from.
"$release/explore" --seed "$seed" --role "$role" --race "" --gender "" --align "" \
    "$commands" "$work/turns.keys" >/dev/null
cp "$work/turns.keys" "$work/saved.keys"
printf 'Sy' >>"$work/saved.keys"
printf 'Sy' >"$work/save.keys"
new_playground "$work/saved"
c_env=(NETHACK_ORACLE_SEED="$seed" NETHACK_ORACLE_ROLE="$role" NETHACK_ORACLE_RACE=""
    NETHACK_ORACLE_GENDER="" NETHACK_ORACLE_ALIGN="" NETHACK_ORACLE_PROMPTS=1)
env "${c_env[@]}" NETHACK_ORACLE_RNG_TRACE="$work/saved/rng.txt" \
    "$shim" "$work/saved" "$work/saved.keys" >/dev/null
if [[ -z "$(ls "$work/saved/save")" ]]; then
    printf 'bench-compare: the bot game ended before it was saved; try another seed\n' >&2
    exit 1
fi

p="$work/playground"
rust=("$release/replay" --seed "$seed" --role "$role" --race "" --gender "" --align ""
    --prompts --playground "$p")
c_run="env ${c_env[*]} NETHACK_ORACLE_RNG_TRACE=$p/rng.txt $shim $p"
results="$root/reference/bench/${lane}.md"
{
    printf '# bench-compare on %s, %s commands, seed %s\n\n' "$lane" "$commands" "$seed"
} >"$results"

compare() {
    local name="$1" prepare="$2" c_command="$3" rust_command="$4"
    printf '\n## %s\n\n' "$name" | tee -a "$results"
    hyperfine --warmup 1 --min-runs 5 --prepare "$prepare" \
        --command-name "C $name" "$c_command" \
        --command-name "Rust $name" "$rust_command" \
        --export-markdown "$work/$name.md"
    cat "$work/$name.md" >>"$results"
}

compare levels "rm -rf $p; mkdir -p $p; cp $build_dir/dat/{nhdat,license,symbols} $root/reference/oracle/sysconf $p/; touch $p/perm" \
    "env NETHACK_ORACLE_SEED=$seed NETHACK_ORACLE_ALL_LEVELS=1 NETHACK_ORACLE_RNG_TRACE=$p/c-rng.txt NETHACK_ORACLE_LEVEL_DUMP=$p/c-levels.txt $shim $p $root/oracle/scripts/smoke.keys" \
    "$release/dump_levels --seed $seed $p/rust-levels.txt $p/rust-rng.txt"

prepare_fresh="$(declare -f new_playground); build_dir=$build_dir root=$root new_playground $p"
compare turns "$prepare_fresh" \
    "$c_run $work/turns.keys" \
    "${rust[*]} $work/turns.keys $p/rust"

prepare_saved="rm -rf $p; cp -R $work/saved $p; rm -rf $p/rust; mkdir $p/rust"
compare save "$prepare_saved" \
    "$c_run $work/save.keys" \
    "${rust[*]} $work/save.keys $p/rust"

printf '\nResults: %s\n' "$results"

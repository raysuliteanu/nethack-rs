#!/usr/bin/env bash
set -euo pipefail

# Lets the bot (crates/nethack-verification/src/bin/explore.rs) play a game of
# COMMANDS commands for every role on each SEED, then replays its keys in C and
# Rust with compare-replay.sh. The race, gender and alignment are role_init()'s choice.
# Unlike the other sweeps it plays on after a difference, and ends with a
# count of why games failed. A game that stops at code that is not ported yet
# fails, even if everything before it matches. Failed games keep their keys.
#
# With --wizard, the games are in wizard mode, whose commands the bot uses.
# With --supplies FILE, each game starts with the things and monsters of one
# line of FILE (see compare-replay.sh), chosen by the seed, and the bot uses
# them. Such games reach code of later phases soon, so there one that stops is
# counted but is not a failure; only a difference is.
# With --options FILE, each game has the options of one line of FILE, chosen
# the same way. With --options-file FILE, FILE is the player's .nethackrc.
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
readonly games="$root/reference/oracle/play"

# One game: prints "ok", or why it failed.
if [[ ${1:-} == --one ]]; then
    commands="$2" role="$3" seed="$4"
    supplies=()
    if [[ -n ${PLAY_SUPPLIES:-} ]]; then
        count="$(grep -c . "$PLAY_SUPPLIES")"
        supplies=(--supplies "$(sed -n "$((seed % count + 1))p" "$PLAY_SUPPLIES")")
    fi
    if [[ -n ${PLAY_OPTIONS:-} ]]; then
        count="$(grep -c . "$PLAY_OPTIONS")"
        supplies+=(--options "$(sed -n "$((seed % count + 1))p" "$PLAY_OPTIONS")")
    fi
    if [[ -n ${PLAY_OPTIONS_FILE:-} ]]; then
        supplies+=(--options-file "$PLAY_OPTIONS_FILE")
    fi
    if [[ -n ${PLAY_WIZARD:-} ]]; then
        supplies+=(--wizard)
    fi
    keys="$games/$role-$seed.keys"
    log="$games/$role-$seed.log"
    # A game that hangs must not hold up the rest; macOS has no timeout(1).
    limit=(perl -e 'alarm shift; exec @ARGV or die' 300)
    if ! "${limit[@]}" "$root/target/debug/explore" --seed "$seed" --role "$role" \
        --race "" --gender "" --align "" "${supplies[@]}" "$commands" "$keys" >"$log" 2>&1; then
        why="$(grep -A1 'panicked at' "$log" | tr '\n' ' ' || true)"
        why="${why:-no panic: it ran out of time}"
        printf 'stopped %s %s: %s\n' "$role" "$seed" "${why#*panicked at }"
    elif ! "${limit[@]}" "$root/scripts/compare-replay.sh" --role "$role" --prompts \
        "${supplies[@]}" "$keys" "$seed" </dev/null >"$log" 2>&1; then
        printf 'differs %s %s: %s\n' "$role" "$seed" "$log"
    else
        playground="$(sed -n 's/^Identical replay: //p' "$log")"
        rm -r "${playground:?}"
        rm "$keys" "$log"
        printf 'ok\n'
    fi
    exit 0
fi

if [[ ${1:-} == --wizard ]]; then
    export PLAY_WIZARD=1
    shift
fi
if [[ ${1:-} == --supplies ]]; then
    PLAY_SUPPLIES="$(realpath "${2:?--supplies needs a file}")"
    export PLAY_SUPPLIES
    shift 2
fi
if [[ ${1:-} == --options ]]; then
    PLAY_OPTIONS="$(realpath "${2:?--options needs a file}")"
    export PLAY_OPTIONS
    shift 2
fi
if [[ ${1:-} == --options-file ]]; then
    PLAY_OPTIONS_FILE="$(realpath "${2:?--options-file needs a file}")"
    export PLAY_OPTIONS_FILE
    shift 2
fi
if [[ $# -lt 2 ]]; then
    printf 'usage: %s [--wizard] [--supplies FILE] [--options FILE] [--options-file FILE] COMMANDS SEED...\n' "$0" >&2
    exit 2
fi
commands="$1"
shift

# Builds everything, and checks one empty game.
"$root/scripts/compare-replay.sh" "$root/oracle/scripts/empty.keys" 1 >/dev/null
cargo build --quiet -p nethack-verification --bin explore
mkdir -p "$games"
export REPLAY_BUILT=1

results="$(
    for seed in "$@"; do
        for role in Arc Bar Cav Hea Kni Mon Pri Rog Ran Sam Tou Val Wiz; do
            printf '%s %s %s\n' "$commands" "$role" "$seed"
        done
    done | xargs -P "$(getconf _NPROCESSORS_ONLN)" -L 1 "$0" --one
)"
total="$(grep -c . <<<"$results")"
identical="$(grep -c '^ok$' <<<"$results" || true)"
grep -v '^ok$' <<<"$results" | sort || true
printf -- '--- games stopped at unported code, by place\n'
sed -n 's/^stopped [^:]*: //p' <<<"$results" | sort | uniq -c | sort -rn
printf 'Identical replays for %d of %d games\n' "$identical" "$total"
if [[ -n ${PLAY_SUPPLIES:-}${PLAY_WIZARD:-} ]]; then
    failed="$(grep -c '^differs' <<<"$results" || true)"
else
    failed=$((total - identical))
fi
[[ $failed -eq 0 ]]

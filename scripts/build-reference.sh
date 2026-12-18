#!/usr/bin/env bash
set -euo pipefail

readonly nethack_commit="16ff59115315917b93185d026aeefea06db9b0f4"
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
# shellcheck source=scripts/lane.sh
source "$root/scripts/lane.sh"
readonly source_dir="$root/reference/NetHack-5.0.0"
# With NETHACK_VAR_PLAYGROUND=DIR, C is built as Homebrew builds it, with
# VAR_PLAYGROUND: the files that games change go in DIR, apart from the game
# in reference/tty-playground-var. It has a build of its own.
# With NETHACK_NOCWD_ASSUMPTIONS set, C is built with NOCWD_ASSUMPTIONS: the
# configuration says where each kind of file goes; its game goes in
# reference/tty-playground-nocwd, with a build of its own.
variable="${NETHACK_VAR_PLAYGROUND:-}"
variant=""
if [[ -n $variable ]]; then
    variant="-var"
    export NHCFLAGS="-DVAR_PLAYGROUND=\\\"$variable\\\""
elif [[ -n ${NETHACK_NOCWD_ASSUMPTIONS:-} ]]; then
    variant="-nocwd"
    export NHCFLAGS="-DNOCWD_ASSUMPTIONS"
fi
readonly build_dir="$root/reference/build/${lane}-NetHack-5.0.0$variant"

"$root/scripts/prepare-reference.sh"

if [[ -e "$build_dir" && ! -f "$build_dir/.git" ]]; then
    printf 'error: %s exists but is not a Git worktree\n' "$build_dir" >&2
    exit 1
fi

if [[ ! -f "$build_dir/.git" ]]; then
    mkdir -p "$(dirname -- "$build_dir")"
    git -C "$source_dir" worktree add --detach "$build_dir" "$nethack_commit"
fi

actual_commit="$(git -C "$build_dir" rev-parse HEAD)"
if [[ "$actual_commit" != "$nethack_commit" ]]; then
    printf 'error: build worktree is at %s, expected %s\n' \
        "$actual_commit" "$nethack_commit" >&2
    exit 1
fi

git -C "$build_dir" submodule update --init --quiet --depth 1 submodules/lua

(
    cd "$build_dir/sys/unix"
    GITSUBMODULES=1 USE_MANDOC=1 sh setup.sh "$hints"
)

# The game looks for sysconf only here, so tests must be able to write to it;
# the default is in the user's home directory.
readonly game_dir="$root/reference/tty-playground$variant"
mkdir -p "$game_dir"
if [[ "$(cat "$build_dir/.game-dir" 2>/dev/null || true)" != "$game_dir" ]]; then
    touch "$build_dir/include/config.h" # Make does not notice new flags.
fi

jobs="$(getconf _NPROCESSORS_ONLN)"
readonly jobs
# Build the game and runtime data without the optional Guidebook toolchain.
make -C "$build_dir" -j"$jobs" GITSUBMODULES=1 USE_MANDOC=1 WANT_WIN_TTY=1 \
    HACKDIR="$game_dir" nethack recover bogusmon data engrave epitaph oracles options quest.lua \
    rumors spec_levs check-dlb

test -x "$build_dir/src/nethack"
printf '%s' "$game_dir" >"$build_dir/.game-dir"
"$build_dir/src/nethack" --version
printf 'Reference binary: %s\n' "$build_dir/src/nethack"

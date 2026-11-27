#!/usr/bin/env bash
set -euo pipefail

readonly nethack_commit="16ff59115315917b93185d026aeefea06db9b0f4"
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
readonly source_dir="$root/target/reference/NetHack-5.0.0"
readonly build_dir="$root/target/build/macos-NetHack-5.0.0"

if [[ "$(uname -s)" != "Darwin" ]]; then
    printf 'error: this reference build task requires macOS\n' >&2
    exit 1
fi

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
    GITSUBMODULES=1 USE_MANDOC=1 sh setup.sh hints/macos.500
)

jobs="$(getconf _NPROCESSORS_ONLN)"
readonly jobs
# Build the game and runtime data without the optional Guidebook toolchain.
make -C "$build_dir" -j"$jobs" GITSUBMODULES=1 USE_MANDOC=1 WANT_WIN_TTY=1 \
    nethack recover bogusmon data engrave epitaph oracles options quest.lua \
    rumors spec_levs check-dlb

test -x "$build_dir/src/nethack"
"$build_dir/src/nethack" --version
printf 'Reference binary: %s\n' "$build_dir/src/nethack"

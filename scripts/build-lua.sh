#!/usr/bin/env bash
set -euo pipefail

readonly lua_commit="6e22fedb74cf0c9b6656e9fce8b7331db847c605"
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
readonly lua_source="$root/reference/NetHack-5.0.0/submodules/lua"
readonly build_dir="$root/reference/build/lua-5.4.8"

"$root/scripts/prepare-reference.sh"

if [[ -e "$build_dir" && ! -f "$build_dir/.git" ]]; then
    printf 'error: %s exists but is not a Git worktree\n' "$build_dir" >&2
    exit 1
fi

if [[ ! -f "$build_dir/.git" ]]; then
    mkdir -p "$(dirname -- "$build_dir")"
    git -C "$lua_source" worktree add --detach "$build_dir" "$lua_commit"
fi

actual_commit="$(git -C "$build_dir" rev-parse HEAD)"
if [[ "$actual_commit" != "$lua_commit" ]]; then
    printf 'error: Lua worktree is at %s, expected %s\n' \
        "$actual_commit" "$lua_commit" >&2
    exit 1
fi

if [[ "$(uname -s)" == "Darwin" ]]; then
    make -C "$build_dir" a MYCFLAGS='-DLUA_USE_MACOSX'
else
    # -fPIC: the game links as a position-independent executable, which not
    # every distribution's compiler makes code for by default (Fedora's does not).
    make -C "$build_dir" a MYCFLAGS='-DLUA_USE_LINUX -DLUA_USE_DLOPEN -fPIC'
fi

test -f "$build_dir/liblua.a"
printf 'Lua 5.4.8 library: %s\n' "$build_dir/liblua.a"

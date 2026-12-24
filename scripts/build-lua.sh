#!/usr/bin/env bash
set -euo pipefail

# Builds the Lua 5.5.1 library that the game links, from the port's submodule
# vendor/lua at Lua's tag v5.5.1, into target/lua-5.5.1. C 5.0.1 carries the
# same release in nhlua/lua; its only local change makes lua_error() noreturn.
# The sources are exported there, so that each lane (and the Linux lanes share
# the repository with the host) builds its own copy.
# Moving it means moving vendor/lua too, which jj cannot record: see the
# consequences in docs/adr/0015-game-data-files.md.
readonly lua_commit="7579fc9d7ed90240487251dfb69168f8e64e9294"
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
readonly lua_source="$root/vendor/lua"
readonly build_dir="$root/target/lua-5.5.1"

if [[ ! -e $lua_source/.git ]]; then
    git -C "$root" submodule update --init vendor/lua
fi
actual_commit="$(git -C "$lua_source" rev-parse HEAD)"
if [[ "$actual_commit" != "$lua_commit" ]]; then
    printf 'error: vendor/lua is at %s, expected %s; run git submodule update vendor/lua\n' \
        "$actual_commit" "$lua_commit" >&2
    exit 1
fi

# The export is redone only when the commit changes, so make rebuilds nothing
# that is up to date.
if [[ ! -f $build_dir/.commit || $(<"$build_dir/.commit") != "$lua_commit" ]]; then
    mkdir -p "$build_dir"
    git -C "$lua_source" archive "$lua_commit" | tar -x -C "$build_dir"
    printf '%s\n' "$lua_commit" >"$build_dir/.commit"
fi

if [[ "$(uname -s)" == "Darwin" ]]; then
    make -C "$build_dir" a MYCFLAGS='-DLUA_USE_MACOSX'
else
    # -fPIC: the game links as a position-independent executable, which not
    # every distribution's compiler makes code for by default (Fedora's does not).
    make -C "$build_dir" a MYCFLAGS='-DLUA_USE_LINUX -DLUA_USE_DLOPEN -fPIC'
fi

test -f "$build_dir/liblua.a"
printf 'Lua 5.5.1 library: %s\n' "$build_dir/liblua.a"

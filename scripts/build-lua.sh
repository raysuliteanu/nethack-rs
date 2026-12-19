#!/usr/bin/env bash
set -euo pipefail

# Builds the Lua 5.4.8 library that the game links, from the port's submodule
# vendor/lua at the commit that C 5.0.0's own Lua submodule pins, into
# target/lua-5.4.8. The sources are exported there, so that each lane (and the
# Linux lanes share the repository with the host) builds its own copy.
# Moving it means moving vendor/lua too, which jj cannot record: see the
# consequences in docs/adr/0015-game-data-files.md.
readonly lua_commit="6e22fedb74cf0c9b6656e9fce8b7331db847c605"
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
readonly lua_source="$root/vendor/lua"
readonly build_dir="$root/target/lua-5.4.8"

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
printf 'Lua 5.4.8 library: %s\n' "$build_dir/liblua.a"

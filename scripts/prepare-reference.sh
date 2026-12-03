#!/usr/bin/env bash
set -euo pipefail

readonly tag="NetHack-5.0.0_Release"
readonly nethack_commit="16ff59115315917b93185d026aeefea06db9b0f4"
readonly lua_commit="6e22fedb74cf0c9b6656e9fce8b7331db847c605"
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
readonly destination="$root/reference/NetHack-5.0.0"

if [[ -e "$destination" && ! -d "$destination/.git" ]]; then
    printf 'error: %s exists but is not a Git checkout\n' "$destination" >&2
    exit 1
fi

if [[ ! -d "$destination/.git" ]]; then
    mkdir -p "$(dirname -- "$destination")"
    git clone --quiet --depth 1 --branch "$tag" \
        https://github.com/NetHack/NetHack.git "$destination"
fi

actual_commit="$(git -C "$destination" rev-parse HEAD)"
if [[ "$actual_commit" != "$nethack_commit" ]]; then
    printf 'error: reference is at %s, expected %s\n' \
        "$actual_commit" "$nethack_commit" >&2
    exit 1
fi

# Untracked files (such as editor settings) do not change the build.
if [[ -n "$(git -C "$destination" status --porcelain --untracked-files=no)" ]]; then
    printf 'error: reference checkout has local changes: %s\n' "$destination" >&2
    exit 1
fi

git -C "$destination" submodule update --init --quiet --depth 1 submodules/lua
actual_lua_commit="$(git -C "$destination/submodules/lua" rev-parse HEAD)"
if [[ "$actual_lua_commit" != "$lua_commit" ]]; then
    printf 'error: Lua submodule is at %s, expected %s\n' \
        "$actual_lua_commit" "$lua_commit" >&2
    exit 1
fi

printf 'NetHack reference: %s (%s)\n' "$destination" "$actual_commit"
printf 'Lua submodule:   %s (%s)\n' \
    "$destination/submodules/lua" "$actual_lua_commit"

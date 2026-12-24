#!/usr/bin/env bash
set -euo pipefail

readonly tag="NetHack-5.0.1_Release"
readonly nethack_commit="08eef34d844507c0da7366bb3d06edfd60bedc28"
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
readonly destination="$root/reference/NetHack-5.0.1"

if [[ -e "$destination" && ! -d "$destination/.git" ]]; then
    printf 'error: %s exists but is not a Git checkout\n' "$destination" >&2
    exit 1
fi

if [[ ! -d "$destination/.git" ]]; then
    mkdir -p "$(dirname -- "$destination")"
    git -c advice.detachedHead=false clone --quiet --depth 1 --branch "$tag" \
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

# 5.0.1 carries its Lua (5.5.1) in the tree, under nhlua/lua, so the commit
# above pins it too.
printf 'NetHack reference: %s (%s)\n' "$destination" "$actual_commit"

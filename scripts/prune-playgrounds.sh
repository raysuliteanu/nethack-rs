#!/usr/bin/env bash
# Removes the game directories that comparisons left in reference/oracle more
# than a day ago. A comparison of one seed keeps its directory for reading,
# and one that fails or is interrupted keeps its own; nothing else removes
# them, and they add up to gigabytes.
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
readonly oracle="$root/reference/oracle"
[[ -d $oracle ]] || exit 0

# Only the directories that the comparison scripts make with mktemp, by the
# names they give them. Another run may be pruning at the same time, so a
# directory that is already gone is not an error.
find "$oracle" -mindepth 1 -maxdepth 1 -type d -mtime +0 \
    \( -name 'dungeon.*' -o -name 'level.*' -o -name 'levels.*' \
    -o -name 'replay.*' -o -name 'startup.*' -o -name 'sessions-*.*' \
    -o -name 'exchange-*.*' -o -name 'ending.*' -o -name 'restore-corpus.*' \) \
    -exec rm -rf -- {} + 2>/dev/null || true

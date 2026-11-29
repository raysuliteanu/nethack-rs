#!/usr/bin/env bash
# Runs a just recipe in the pinned Linux lane, e.g. `linux-lane.sh check`.
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
readonly image="nethack-rs-linux"

docker build --quiet --platform linux/arm64 \
    -f "$root/scripts/linux-lane.Dockerfile" -t "$image" "$root" >/dev/null

# Volumes shadow the host's reference/ and target/, so Linux worktrees and
# build outputs stay separate from the macOS lane's.
docker run --rm --init --platform linux/arm64 \
    -v "$root:/work" \
    -v nethack-rs-linux-reference:/work/reference \
    -v nethack-rs-linux-target:/work/target \
    -v nethack-rs-linux-cargo:/opt/cargo/registry \
    "$image" just "$@"

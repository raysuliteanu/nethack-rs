#!/usr/bin/env bash
# Runs a just recipe in a pinned Linux lane, e.g. `linux-lane.sh amd64 check`.
# ARCH is arm64 or amd64; a lane that differs from the host's CPU runs under
# Docker's emulation.
set -euo pipefail

if [[ $# -lt 2 ]]; then
    printf 'usage: %s arm64|amd64 RECIPE...\n' "$0" >&2
    exit 2
fi
readonly arch="$1"
shift
case "$arch" in
    arm64 | amd64) ;;
    *)
        printf 'error: unsupported Linux lane architecture: %s\n' "$arch" >&2
        exit 2
        ;;
esac

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
readonly platform="linux/$arch"
readonly image="nethack-rs-linux-$arch"

# CI builds the image beforehand, with its layers cached between runs.
if [[ -z ${LANE_IMAGE_BUILT:-} ]]; then
    docker build --quiet --platform "$platform" \
        -f "$root/scripts/linux-lane.Dockerfile" -t "$image" "$root" >/dev/null
fi

# Volumes shadow the host's reference/ and target/, so each lane's worktrees
# and build outputs stay separate from the macOS lane's and from each other.
docker run --rm --init --platform "$platform" \
    -v "$root:/work" \
    -v "nethack-rs-linux-$arch-reference:/work/reference" \
    -v "nethack-rs-linux-$arch-target:/work/target" \
    -v "nethack-rs-linux-$arch-cargo:/opt/cargo/registry" \
    "$image" just "$@"

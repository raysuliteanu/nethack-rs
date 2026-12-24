#!/usr/bin/env bash
# Runs a just recipe in the Linux lane of another machine's CPU, reached
# through Rex, e.g. `linux-remote.sh verify` for a native
# x86-64 run before a push. The working copy's commit goes there as a git
# bundle, so nothing has to be pushed. The host needs git, just and Podman
# or Docker.
#
# NETHACK_RS_REMOTE_HOST  the Rex host's label (required)
# NETHACK_RS_REMOTE_DIR   where the checkout is kept there, relative to the
#                         home directory (default src/nethack-rs-lane)
# NETHACK_RS_REMOTE_TOOL  podman (default) or docker
set -euo pipefail

if [[ $# -lt 1 ]]; then
    printf 'usage: %s RECIPE...\n' "$0" >&2
    exit 2
fi
if ! command -v rex >/dev/null; then
    printf 'error: %s needs the rex command (Rex), which is not installed\n' "$0" >&2
    exit 2
fi
: "${NETHACK_RS_REMOTE_HOST:?set it to the label of a host in \`rex hosts\`}"
readonly host="$NETHACK_RS_REMOTE_HOST"
readonly dir="${NETHACK_RS_REMOTE_DIR:-src/nethack-rs-lane}"
readonly tool="${NETHACK_RS_REMOTE_TOOL:-podman}"

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
cd "$root"

# The working copy's commit, uncommitted changes included when jj tracks them.
if [[ -d .jj ]]; then
    commit="$(jj log --no-graph -r @ -T commit_id)"
else
    commit="$(git rev-parse HEAD)"
fi
readonly commit

work="$(mktemp -d)"
readonly work
trap 'rm -r -- "$work"' EXIT
readonly ref="refs/heads/linux-remote"
git update-ref "$ref" "$commit"
git bundle create --quiet "$work/nethack-rs.bundle" "$ref"
git update-ref -d "$ref"

# Its terminals go in a session of their own there, made when missing.
readonly session="nethack-rs-lane"
rex -S "$host" session inspect "$session" >/dev/null 2>&1 ||
    rex -S "$host" new "$session" >/dev/null

remote() {
    rex -S "$host" run -s "$session" --wait --focus=false -- sh -c "$1" >/dev/null
}

# On the host: the lane's CPU, and the recipe with its words quoted.
printf -v recipe '%q ' "$@"
remote "mkdir -p ~/$dir"
rex cp "$work/nethack-rs.bundle" "$host:$dir/"
status=0
remote "set -e; cd ~/$dir
    [ -d repo ] || git init -q repo
    cd repo
    git fetch -q ../nethack-rs.bundle $ref
    git checkout -q --detach $commit
    git submodule update -q --init
    case \$(uname -m) in x86_64) arch=amd64 ;; aarch64 | arm64) arch=arm64 ;; *) exit 2 ;; esac
    CONTAINER_TOOL=$tool ./scripts/linux-lane.sh \$arch $recipe > ../lane.log 2>&1" || status=$?

rex cp "$host:$dir/lane.log" "$work/lane.log"
tail -n 40 "$work/lane.log"
printf '%s lane on %s, commit %s: exit %d\n' "$tool" "$host" "${commit:0:12}" "$status"
exit "$status"

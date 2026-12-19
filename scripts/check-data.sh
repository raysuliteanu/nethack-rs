#!/usr/bin/env bash
set -euo pipefail

# Checks that the port's copies of C 5.0.0's files are still what the pinned
# C build has (docs/adr/0015-game-data-files.md): the archive that data/ makes
# is the C build's nhdat byte for byte, license, symbols and sysconf are C's,
# a new installation's sysconf is the one C's `make install` writes, and
# vendor/lua is at the commit of C's Lua submodule. Without a C build of this
# lane (just reference-build) there is nothing to compare with, and it says so.
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
# shellcheck source=scripts/lane.sh
source "$root/scripts/lane.sh"
readonly c_source="$root/reference/NetHack-5.0.0"
readonly c_build="$root/reference/build/${lane}-NetHack-5.0.0"
readonly data="$root/data"

if [[ ! -f $c_build/dat/nhdat ]]; then
    printf 'check-data: no C build in %s to compare with; skipped\n' "$c_build"
    exit 0
fi

work="$(mktemp -d)"
readonly work
trap 'rm -r "${work:?}"' EXIT

failed=0
same() {
    if ! cmp -s "$1" "$2"; then
        printf 'check-data: %s differs from %s\n' "$1" "$2" >&2
        failed=1
    fi
}

"$root/scripts/build-lua.sh" >/dev/null
cargo build --quiet --release --bin data_archive
"$root/target/release/data_archive" "$data" "$work/nhdat"
same "$work/nhdat" "$c_build/dat/nhdat"
same "$data/license" "$c_build/dat/license"
same "$data/symbols" "$c_build/dat/symbols"
same "$data/sysconf" "$c_source/sys/unix/sysconf"

"$root/scripts/make-sysconf.sh" "$data/sysconf" "$work/sysconf"
if [[ $(uname -s) == Darwin ]]; then
    bash "$c_source/sys/unix/hints/macosx.sh" editsysconf "$c_source/sys/unix/sysconf" \
        "$work/c-sysconf"
    same "$work/sysconf" "$work/c-sysconf"
fi

c_lua="$(git -C "$c_source" rev-parse HEAD:submodules/lua)"
port_lua="$(git -C "$root/vendor/lua" rev-parse HEAD)"
if [[ $c_lua != "$port_lua" ]]; then
    printf 'check-data: vendor/lua is at %s, C pins %s\n' "$port_lua" "$c_lua" >&2
    failed=1
fi

if [[ $failed -eq 0 ]]; then
    printf 'check-data: data/ and vendor/lua match the C build\n'
fi
exit "$failed"

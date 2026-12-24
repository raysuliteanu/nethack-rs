#!/usr/bin/env bash
set -euo pipefail

# Builds C NetHack 5.0.1 as its instructions say, with the stock Linux hints
# and `make install` (into the source tree's playground, the default of the
# 5.0.1 hints, where 5.0.0's went to ~/nh/install/games/lib/nethackdir),
# installs the port beside it, and compares the two on a terminal, in screens
# and bytes: random keys, saves restored by the other program, and endings.
# For the Linux lane: `just linux compare-make-install`.
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
"$root/scripts/prepare-reference.sh"
# A fresh copy of the source each time; nothing is deleted.
source_dir="$(mktemp -d /tmp/nethack-make-install.XXXXXX)/NetHack-5.0.1"
readonly source_dir
readonly hackdir="$source_dir/playground"
cp -R "$root/reference/NetHack-5.0.1" "$source_dir"
(cd "$source_dir/sys/unix" && sh setup.sh hints/linux.501 >/dev/null)
built() {
    if ! make -C "$source_dir" GITSUBMODULES=1 WANT_WIN_TTY=1 "$@" >>"$source_dir/make.log" 2>&1; then
        tail -30 "$source_dir/make.log" >&2
        exit 1
    fi
}
# One job at a time, as the instructions build it: with several, the game's
# sources can compile before Lua's headers are in place.
built all
built install
"$root/scripts/install.sh" -q --name nethack-rs "$hackdir"

paths() {
    (cd "$hackdir" && "./$1" --showpaths 2>&1 | sed "s/^[^ ]*$1's\{0,1\} /X /")
}
diff <(paths nethack) <(paths nethack-rs)
failed=0
compare() {
    "$root/scripts/compare-tty.py" --bytes "$@" \
        --installed "$hackdir/nethack" "$hackdir/nethack-rs" "$hackdir" "$hackdir" || failed=1
}
compare --keys 150 1 2 3
compare --keys 120 --restore 21 22
compare --keys 60 --end 41 42
exit "$failed"

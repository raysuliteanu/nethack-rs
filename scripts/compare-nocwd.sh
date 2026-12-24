#!/usr/bin/env bash
set -euo pipefail

# Compares C built with NOCWD_ASSUMPTIONS and the port built alike, with every
# kind of file moved by sysconf: the game and the symbols in one directory
# (HACKDIR), the data archive in another (DATADIR), and the files that games
# change in a third (LEVELDIR, SAVEDIR, BONESDIR, SCOREDIR, LOCKDIR,
# TROUBLEDIR). It compares --showpaths, then the two on a terminal in screens
# and bytes: random keys, saves restored by the other program, and endings.
# Then SAVEDIR names a directory that does not exist, and saving must fail in
# the same way in both. Each run lays out new directories under
# reference/nocwd.*; nothing is deleted.
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
# shellcheck source=scripts/lane.sh
source "$root/scripts/lane.sh"

NETHACK_NOCWD_ASSUMPTIONS=1 "$root/scripts/build-reference.sh" >/dev/null
readonly c_game="$root/reference/build/${lane}-NetHack-5.0.1-nocwd/src/nethack"

base="$(mktemp -d "$root/reference/nocwd.XXXXXX")"
readonly base
readonly game="$base/game" data="$base/data" files="$base/files"
mkdir -p "$game" "$data" "$files/save"
# install.sh gives an empty playground the game's files; the archive moves on.
NETHACK_NOCWD_ASSUMPTIONS=1 "$root/scripts/install.sh" -q --name nethack-rs "$game"
mv "$game/nhdat" "$data/"
touch "$files"/{perm,record,logfile,xlogfile,livelog}

# The C game is built for reference/tty-playground-nocwd; the port for $game.
readonly c_hackdir="$root/reference/tty-playground-nocwd"
mkdir -p "$c_hackdir"
sysconf() {
    printf '# Oracle system configuration\nWIZARDS=*\n'
    printf 'HACKDIR=%s\nDATADIR=%s\n' "$game" "$data"
    for kind in LEVELDIR BONESDIR SCOREDIR LOCKDIR TROUBLEDIR; do
        printf '%s=%s\n' "$kind" "$files"
    done
    # Saved games go in $1, if given.
    printf 'SAVEDIR=%s\n' "${1:-$files}"
}
sysconf >"$game/sysconf"
sysconf >"$c_hackdir/sysconf"
cp "$game/license" "$game/symbols" "$c_hackdir/"

# Each from its own directory, as a player starts it; the programs' names and
# the directories they were built for are the same for the comparison.
paths() {
    (cd "$1" && "$2" --showpaths 2>&1) |
        sed -e "s;^[^ ]*'s\{0,1\} ;X ;" -e "s;$c_hackdir;HACKDIR;g" -e "s;$game;HACKDIR;g"
}
failed=0
diff <(paths "$c_hackdir" "$c_game") <(paths "$game" "$game/nethack-rs") || failed=1
compare() {
    "$root/scripts/compare-tty.py" --bytes "$@" \
        --installed "$c_game" "$game/nethack-rs" "$game" "$files" || failed=1
}
compare --keys 150 1 2 3
compare --keys 120 --restore 21 22
compare --keys 60 --end 41 42

# A SAVEDIR that is not there.
sysconf "$base/missing" >"$game/sysconf"
sysconf "$base/missing" >"$c_hackdir/sysconf"
compare --keys 40 --restore 61
exit "$failed"

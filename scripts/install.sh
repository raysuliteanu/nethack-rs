#!/usr/bin/env bash
set -euo pipefail

# Installs the game as `nethack` in PLAYGROUND, the directory where an installed
# C NetHack 5.0.0 keeps its files, so that the C game's players can switch to
# this one. The C game stays, as `nethack.c`. The program looks for its files
# in PLAYGROUND, as C's looks in the HACKDIR that it was built with; build both
# with the same directory.
#
# A directory without the C game's files gets them, from the C build of
# `just reference-build`: the data archive, `license`, `symbols`, a `sysconf`
# like C's, the files of scores and logs, and `save/`. Like `make install`, it
# leaves the owner, the group and the permissions to the user (see
# docs/install.md).
#
# With --name NAME, the game goes in as NAME, and no C game is moved.
# On a terminal it prints a dot every 5 seconds while it builds; -q (--quiet)
# leaves them out.
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
# shellcheck source=scripts/lane.sh
source "$root/scripts/lane.sh"
readonly build_dir="$root/reference/build/${lane}-NetHack-5.0.0"

name=nethack
quiet=""
while [[ ${1:-} == -* ]]; do
    case "$1" in
    --name)
        name="${2:?--name needs a name}"
        shift 2
        ;;
    -q | --quiet)
        quiet=1
        shift
        ;;
    *)
        printf 'unknown option %s\n' "$1" >&2
        exit 2
        ;;
    esac
done
if [[ $# -ne 1 ]]; then
    printf 'usage: %s [--name NAME] [-q] PLAYGROUND\n' "$0" >&2
    exit 2
fi
mkdir -p "$1"
playground="$(cd -- "$1" && pwd)"
readonly playground

if [[ ! -f $playground/nhdat ]]; then
    if [[ ! -f $build_dir/dat/nhdat ]]; then
        printf 'error: %s has no game files, and there is no C build to take them from; %s\n' \
            "$playground" 'run just reference-build' >&2
        exit 1
    fi
    cp "$build_dir/dat/nhdat" "$build_dir/dat/license" "$build_dir/dat/symbols" "$playground/"
    if [[ ! -f $playground/sysconf ]]; then
        if [[ $(uname -s) == Darwin ]]; then
            # As C's `make install` does on macOS.
            bash "$build_dir/sys/unix/hints/macosx.sh" editsysconf \
                "$build_dir/sys/unix/sysconf" "$playground/sysconf"
        else
            cp "$build_dir/sys/unix/sysconf" "$playground/sysconf"
            if [[ ! -f /usr/bin/gdb ]]; then
                sed -i -e 's;^GDBPATH=/usr/bin/gdb;#GDBPATH=/usr/bin/gdb;' \
                    -e 's;PANICTRACE_GDB=1;PANICTRACE_GDB=0;' "$playground/sysconf"
            fi
        fi
    fi
    for file in perm record logfile xlogfile livelog; do
        touch "$playground/$file"
    done
    mkdir -p "$playground/save"
fi

# The release build takes a minute or so, with cargo's own output hidden.
dots=""
if [[ -z $quiet && -t 1 ]]; then
    printf 'Building %s ' "$name"
    (while sleep 5; do printf '.'; done) &
    dots=$!
    trap 'kill "$dots" 2>/dev/null; printf "\n"' EXIT
fi
NETHACK_HACKDIR="$playground" cargo build --release --quiet --bin nethack
if [[ -n $dots ]]; then
    kill "$dots"
    trap - EXIT
    printf ' done\n'
fi
if [[ $name == nethack && -f $playground/nethack && ! -f $playground/nethack.c ]]; then
    mv "$playground/nethack" "$playground/nethack.c"
fi
# A new file, not the old one written over: macOS kills a program whose signed
# file changed in place.
cp "$root/target/release/nethack" "$playground/.$name.new"
# The C game's owner, group and mode, setgid and all, which its files expect.
c_game="$playground/nethack.c"
if [[ -f $c_game ]]; then
    if [[ $(uname -s) == Darwin ]]; then
        read -r mode owner group < <(stat -f '%Lp %u %g' "$c_game")
    else
        read -r mode owner group < <(stat -c '%a %u %g' "$c_game")
    fi
    if ! chown "$owner:$group" "$playground/.$name.new" 2>/dev/null; then
        printf 'warning: cannot give %s the owner and group of %s; run this with sudo\n' \
            "$name" "$c_game" >&2
    fi
    chmod "$mode" "$playground/.$name.new"
fi
mv -f "$playground/.$name.new" "$playground/$name"
printf 'Installed %s\n' "$playground/$name"

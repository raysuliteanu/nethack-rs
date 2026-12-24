#!/usr/bin/env bash
set -euo pipefail

# Installs the game as `nethack` in PLAYGROUND, the directory where an installed
# C NetHack 5.0.1 keeps its files, so that the C game's players can switch to
# this one. The program looks for its files in PLAYGROUND, as C's looks in the
# HACKDIR that it was built with; build both with the same directory. Without
# PLAYGROUND, it is where C's `make install` puts the game: ~/nethackdir on
# macOS, ~/nh/install/games/lib/nethackdir on Linux (where 5.0.1 puts it with
# WANT_SHARED_INSTALL=1, and 5.0.0 without).
#
# If PLAYGROUND is not empty, it asks whether to back up what is there, moving
# it all into PLAYGROUND/backup (backup.2, ... if that exists), or to overwrite
# it: replace the game and keep the data files, saves and scores. -f (--force)
# overwrites without asking. Either way the new game gets the old one's owner,
# group and mode, setgid and all, which its files expect.
#
# A directory without the C game's files gets them, from data/ (C 5.0.1's own,
# see docs/adr/0015-game-data-files.md): the data archive, `license`,
# `symbols`, a `sysconf` like C's, the files of scores and logs, and `save/`.
# Like `make install`, it leaves the owner, the group and the permissions to
# the user (see docs/install.md). It needs no C build: Lua comes from the
# vendor/lua submodule.
#
# With --name NAME, the game goes in as NAME next to the files already there,
# such as a C game to compare it with, without asking.
# With --var DIR, the game keeps the files that games change (scores, logs,
# saves, bones, level files, locks, the paniclog) in DIR, apart from PLAYGROUND,
# as a C game built with VAR_PLAYGROUND, such as Homebrew's, does; DIR gets those
# files if it lacks them.
# On a terminal it prints a dot every 5 seconds while it builds; -q (--quiet)
# leaves them out.
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
readonly data="$root/data"

name=nethack
variable=""
quiet=""
force=""
while [[ ${1:-} == -* ]]; do
    case "$1" in
    --name)
        name="${2:?--name needs a name}"
        shift 2
        ;;
    --var)
        variable="${2:?--var needs a directory}"
        shift 2
        ;;
    -f | --force)
        force=1
        shift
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
if [[ $# -gt 1 ]]; then
    printf 'usage: %s [--name NAME] [--var DIR] [-f] [-q] [PLAYGROUND]\n' "$0" >&2
    exit 2
fi
if [[ $# -eq 1 ]]; then
    directory="$1"
elif [[ $(uname -s) == Darwin ]]; then
    directory="$HOME/nethackdir"
else
    directory="$HOME/nh/install/games/lib/nethackdir"
fi
mkdir -p "$directory"
playground="$(cd -- "$directory" && pwd)"
readonly playground

# The game whose owner, group and mode the new one takes.
previous_game="$playground/nethack"
if [[ $name == nethack ]]; then
    # Earlier backups do not count, and are not backed up again.
    shopt -s dotglob nullglob
    existing=()
    for entry in "$playground"/*; do
        case "${entry##*/}" in
        backup | backup.*) ;;
        *) existing+=("$entry") ;;
        esac
    done
    shopt -u dotglob nullglob
    if [[ ${#existing[@]} -gt 0 ]]; then
        if [[ -n $force ]]; then
            action=overwrite
        elif [[ -t 0 ]]; then
            action=""
            while [[ -z $action ]]; do
                printf '%s is not empty. [b]ack up its files to %s, [o]verwrite the game (keeping data, saves and scores), or [q]uit? ' \
                    "$playground" "$playground/backup"
                read -r answer || answer=q
                case "$answer" in
                b | backup) action=backup ;;
                o | overwrite) action=overwrite ;;
                q | quit) exit 1 ;;
                esac
            done
        else
            printf 'error: %s is not empty; run this on a terminal to choose, or pass --force to overwrite the game\n' \
                "$playground" >&2
            exit 1
        fi
        if [[ $action == backup ]]; then
            backup="$playground/backup"
            number=2
            while [[ -e $backup ]]; do
                backup="$playground/backup.$number"
                number=$((number + 1))
            done
            mkdir "$backup"
            mv "${existing[@]}" "$backup/"
            previous_game="$backup/nethack"
            printf 'Backed up %s to %s\n' "$playground" "$backup"
        fi
    fi
fi

# The release build takes a minute or so, with cargo's own output hidden.
dots=""
if [[ -z $quiet && -t 1 ]]; then
    printf 'Building %s ' "$name"
    (while sleep 5; do printf '.'; done) &
    dots=$!
    trap 'kill "$dots" 2>/dev/null; printf "\n"' EXIT
fi
if [[ -z ${NETHACK_LUA_DIR:-} ]]; then
    "$root/scripts/build-lua.sh" >/dev/null
fi
if [[ -n $variable ]]; then
    mkdir -p "$variable/save"
    variable="$(cd -- "$variable" && pwd)"
    export NETHACK_VAR_PLAYGROUND="$variable"
else
    unset NETHACK_VAR_PLAYGROUND
fi
NETHACK_HACKDIR="$playground" cargo build --release --quiet --bin nethack --bin data_archive
if [[ -n $dots ]]; then
    kill "$dots"
    trap - EXIT
    printf ' done\n'
fi

if [[ ! -f $playground/nhdat ]]; then
    "$root/target/release/data_archive" "$data" "$playground/nhdat"
    cp "$data/license" "$data/symbols" "$playground/"
    if [[ ! -f $playground/sysconf ]]; then
        "$root/scripts/make-sysconf.sh" "$data/sysconf" "$playground/sysconf"
    fi
    if [[ -z $variable ]]; then
        for file in perm record logfile xlogfile livelog; do
            touch "$playground/$file"
        done
        mkdir -p "$playground/save"
    fi
fi
if [[ -n $variable ]]; then
    for file in perm record logfile xlogfile livelog; do
        [[ -e $variable/$file ]] || touch "$variable/$file"
    done
fi
# A new file, not the old one written over: macOS kills a program whose signed
# file changed in place.
cp "$root/target/release/nethack" "$playground/.$name.new"
if [[ -f $previous_game ]]; then
    if [[ $(uname -s) == Darwin ]]; then
        read -r mode owner group < <(stat -f '%Lp %u %g' "$previous_game")
    else
        read -r mode owner group < <(stat -c '%a %u %g' "$previous_game")
    fi
    if ! chown "$owner:$group" "$playground/.$name.new" 2>/dev/null; then
        printf 'warning: cannot give %s the owner and group of %s; run this with sudo\n' \
            "$name" "$previous_game" >&2
    fi
    chmod "$mode" "$playground/.$name.new"
fi
mv -f "$playground/.$name.new" "$playground/$name"
printf 'Installed %s\n' "$playground/$name"

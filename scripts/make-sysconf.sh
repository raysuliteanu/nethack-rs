#!/usr/bin/env bash
set -euo pipefail

# Writes the system configuration of a new installation to DEST from SOURCE,
# C's sys/unix/sysconf, as C's `make install` does: on macOS with the edits of
# sys/unix/hints/macosx.sh (editsysconf), which look for gdb and grep on this
# machine; on Linux as it is, but without gdb for stack traces if there is
# none.
if [[ $# -ne 2 ]]; then
    printf 'usage: %s SOURCE DEST\n' "$0" >&2
    exit 2
fi
readonly source="$1" destination="$2"

if [[ $(uname -s) == Darwin ]]; then
    panictrace=1
    if [[ -x /usr/bin/xcrun ]] && gdb="$(/usr/bin/xcrun -f gdb 2>/dev/null)" && [[ -n $gdb ]]; then
        gdb_path="GDBPATH=$gdb"
    elif [[ -f /usr/bin/gdb ]]; then
        gdb_path='GDBPATH=/usr/bin/gdb'
    elif [[ -f /opt/local/bin/ggdb ]]; then
        gdb_path='GDBPATH=/opt/local/bin/ggdb'
    elif [[ -f /Developer/usr/bin/gdb ]]; then
        gdb_path='GDBPATH=/Developer/usr/bin/gdb'
    else
        gdb_path='#GDBPATH'
        panictrace=0
    fi
    if [[ -f /bin/grep ]]; then
        grep_path='GREPPATH=/bin/grep'
    elif [[ -f /usr/bin/grep ]]; then
        grep_path='GREPPATH=/usr/bin/grep'
    else
        grep_path='#GREPPATH'
    fi
    sed -e "s:^GDBPATH=.*:$gdb_path:" \
        -e "s:^GREPPATH=.*:$grep_path:" \
        -e "s/^PANICTRACE_GDB=./PANICTRACE_GDB=$panictrace/" \
        -e 's/^#OPTIONS=.*/&\
OPTIONS=!use_darkgray/' \
        "$source" >"$destination"
else
    cp "$source" "$destination"
    if [[ ! -f /usr/bin/gdb ]]; then
        sed -i -e 's;^GDBPATH=/usr/bin/gdb;#GDBPATH=/usr/bin/gdb;' \
            -e 's;PANICTRACE_GDB=1;PANICTRACE_GDB=0;' "$destination"
    fi
fi

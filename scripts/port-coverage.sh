#!/usr/bin/env bash
# Reports how many C functions of the engine and the Unix tty build have a Rust counterpart, from the
# `/// C: file.c:function()` markers on ported functions. A marker means a
# counterpart exists, not that it covers every path of the C function.
# scripts/port-coverage-exceptions.txt lists the functions that need none, or
# that a later phase ports; the count of those still missing leaves them out.
# With --missing, lists the missing functions of the files that have begun.
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
readonly c_root="$root/reference/NetHack-5.0.1"
# The engine, and what the Unix tty build adds to it.
readonly c_files=(
    "$c_root"/src/*.c
    "$c_root"/sys/unix/{unixmain,unixres,unixunix}.c
    "$c_root"/sys/share/{ioctl,unixtty}.c
    "$c_root"/win/tty/{getline,termcap,topl,wintty}.c
)

if ! ctags --version 2>/dev/null | rg -q 'Universal Ctags'; then
    printf 'error: port-coverage needs Universal Ctags\n' >&2
    exit 1
fi
"$root/scripts/prepare-reference.sh" >/dev/null

tmp="$(mktemp -d "${TMPDIR:-/tmp}/port-coverage.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT

# One "file.c:function" line per C function definition. panic() is declared
# with a macro for its variable arguments.
ctags -x --languages=C --kinds-C=f --_xformat='%F:%N' -D 'VA_DECL(t,v)=(t v, ...)' \
    "${c_files[@]}" 2>/dev/null \
    | sed 's#.*/##' | sort -u >"$tmp/c"
rg --no-filename -o '/// C: ([A-Za-z0-9_]+\.c:[A-Za-z0-9_]+)\(\)' -r '$1' \
    "$root/src" "$root/crates/nethack-data/src" "$root/crates/nethack-tty/src" | sort -u >"$tmp/rust"

unknown="$(comm -13 "$tmp/c" "$tmp/rust")"
if [[ -n "$unknown" ]]; then
    printf 'error: markers name functions that are not in the C source:\n%s\n' \
        "$unknown" >&2
    exit 1
fi

# The exceptions, as "file.c:function", in the order of the file.
sed -e 's/#.*//' "$root/scripts/port-coverage-exceptions.txt" \
    | awk '{ for (i = 2; i <= NF; i++) print $1 $i }' | sort >"$tmp/excepted"
wrong="$(uniq -d "$tmp/excepted"
    sort -u "$tmp/excepted" | comm -13 "$tmp/c" -
    sort -u "$tmp/excepted" | comm -12 "$tmp/rust" -)"
if [[ -n "$wrong" ]]; then
    printf 'error: port-coverage-exceptions.txt has functions twice, not in the C source, or ported:\n%s\n' \
        "$wrong" >&2
    exit 1
fi

if [[ ${1:-} == --missing ]]; then
    # By the whole file name: version.c has begun, revision.c not.
    comm -23 "$tmp/c" <(sort -u "$tmp/rust" "$tmp/excepted") \
        | awk -F: 'NR == FNR { begun[$1] = 1; next } $1 in begun' "$tmp/rust" -
    exit 0
fi

awk -F: '
    FILENAME == ARGV[1] { ported[$0] = 1; next }
    FILENAME == ARGV[2] { excepted[$0] = 1; next }
    {
        total[$1]++; all++
        if ($0 in ported) { done[$1]++; done_all++ }
        else if ($0 in excepted) { except[$1]++; except_all++ }
    }
    END {
        for (file in done) {
            missing = total[file] - done[file] - except[file]
            printf "%-14s %4d of %4d", file, done[file], total[file] | "sort"
            if (except[file]) printf ", %3d excepted", except[file] | "sort"
            if (missing) printf ", %3d missing", missing | "sort"
            printf "\n" | "sort"
        }
        close("sort")
        printf "%-14s %4d of %4d C functions (%.1f%%), %d excepted\n", "total", done_all, all,
            100 * done_all / all, except_all
    }
' "$tmp/rust" "$tmp/excepted" "$tmp/c"

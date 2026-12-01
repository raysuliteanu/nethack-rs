#!/usr/bin/env bash
# Reports how many C engine functions have a Rust counterpart, from the
# `/// C: file.c:function()` markers on ported functions. A marker means a
# counterpart exists, not that it covers every path of the C function.
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
readonly c_src="$root/reference/NetHack-5.0.0/src"

if ! ctags --version 2>/dev/null | rg -q 'Universal Ctags'; then
    printf 'error: port-coverage needs Universal Ctags\n' >&2
    exit 1
fi
"$root/scripts/prepare-reference.sh" >/dev/null

tmp="$(mktemp -d "${TMPDIR:-/tmp}/port-coverage.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT

# One "file.c:function" line per C function definition.
ctags -x --languages=C --kinds-C=f --_xformat='%F:%N' "$c_src"/*.c 2>/dev/null \
    | sed "s#^$c_src/##" | sort -u >"$tmp/c"
rg --no-filename -o '/// C: ([A-Za-z0-9_]+\.c:[A-Za-z0-9_]+)\(\)' -r '$1' "$root/src" \
    | sort -u >"$tmp/rust"

unknown="$(comm -13 "$tmp/c" "$tmp/rust")"
if [[ -n "$unknown" ]]; then
    printf 'error: markers name functions that are not in the C source:\n%s\n' \
        "$unknown" >&2
    exit 1
fi

awk -F: '
    NR == FNR { ported[$0] = 1; next }
    { total[$1]++; all++; if ($0 in ported) { done[$1]++; done_all++ } }
    END {
        for (file in done)
            printf "%-14s %4d of %4d\n", file, done[file], total[file] | "sort"
        close("sort")
        printf "%-14s %4d of %4d C functions (%.1f%%)\n", "total", done_all, all,
            100 * done_all / all
    }
' "$tmp/rust" "$tmp/c"

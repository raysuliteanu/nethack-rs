#!/usr/bin/env bash
set -euo pipefail

readonly nethack_commit="08eef34d844507c0da7366bb3d06edfd60bedc28"
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root
# shellcheck source=scripts/lane.sh
source "$root/scripts/lane.sh"
readonly source_dir="$root/reference/NetHack-5.0.1"
readonly build_dir="$root/reference/build/${lane}-libnh-5.0.1"
readonly log="$build_dir.log"
# 5.0.1 carries its Lua (5.5.1) in the tree.
readonly lua_dir=nhlua/lua/src

# The build prints thousands of lines; keep them in a log and show its end
# only if the build fails, so the caller's own output stays readable.
mkdir -p "$(dirname -- "$build_dir")"
exec 3>&1 4>&2 >"$log" 2>&1
on_exit() {
    local status=$?
    exec 1>&3 2>&4
    if [[ $status -ne 0 ]]; then
        printf 'error: oracle build failed; end of %s:\n' "$log" >&2
        tail -40 "$log" >&2
    fi
}
trap on_exit EXIT

"$root/scripts/prepare-reference.sh"
"$root/scripts/prune-playgrounds.sh"

if [[ -e "$build_dir" && ! -f "$build_dir/.git" ]]; then
    printf 'error: %s exists but is not a Git worktree\n' "$build_dir" >&2
    exit 1
fi

if [[ ! -f "$build_dir/.git" ]]; then
    mkdir -p "$(dirname -- "$build_dir")"
    git -C "$source_dir" worktree add --detach "$build_dir" "$nethack_commit"
fi

actual_commit="$(git -C "$build_dir" rev-parse HEAD)"
if [[ "$actual_commit" != "$nethack_commit" ]]; then
    printf 'error: oracle worktree is at %s, expected %s\n' \
        "$actual_commit" "$nethack_commit" >&2
    exit 1
fi

# The build below is deliberately clean (see the patch loop), which takes
# seconds even when nothing changed, so skip it when every input matches the
# last successful build. The pinned commit covers the NetHack source and the
# Lua in its tree; the compiler is not an input.
readonly stamp="$build_dir.stamp"
inputs_hash="$(
    {
        printf '%s\n%s\n' "$nethack_commit" "$root"
        cat "${BASH_SOURCE[0]}" "$root/scripts/lane.sh" \
            "$root"/oracle/patches/*.patch \
            "$root/oracle/shim_oracle.c" "$root/oracle/libnh_services.c" \
            "$root/oracle/mondata_macros.c"
    } | git hash-object --stdin
)"
readonly inputs_hash
if [[ -f "$stamp" && "$(cat "$stamp")" == "$inputs_hash" \
    && -f "$build_dir/src/libnh.a" && -f "$build_dir/src/nhrs-cflags.txt" \
    && -x "$build_dir/oracle/shim-oracle" ]]; then
    printf 'Shim oracle: %s (up to date)\n' "$build_dir/oracle/shim-oracle" >&3
    exit 0
fi
# A failed build must not leave the previous stamp claiming it is current.
rm -f "$stamp"

# Restore every tracked file (only the patches change them), then apply every
# patch in order, so an edited patch replaces its previous version and a hunk
# or file dropped from a patch is undone.
# Checkout leaves untracked files, so a file that a patch adds goes first.
git -C "$build_dir" checkout --quiet -- .
for patch in "$root"/oracle/patches/*.patch; do
    git -C "$build_dir" apply --summary "$patch" \
        | awk '$1 == "create" { print $4 }' \
        | while read -r added; do rm -f "$build_dir/$added"; done
    git -C "$build_dir" apply "$patch"
done

(
    cd "$build_dir/sys/unix"
    GITSUBMODULES=1 USE_MANDOC=1 WANT_LIBNH=1 \
        HACKDIR="$root/reference/oracle" sh setup.sh "$hints"
)

# USE_MANDOC=1 here too, or the hints probe for groff via a missing nroff.
make -C "$build_dir/src" USE_MANDOC=1 clean
make -C "$build_dir/util" USE_MANDOC=1 clean
# Patch 0006 renames Lua's symbols in luaconf.h, so Lua is rebuilt too.
make -C "$build_dir/$lua_dir" LUA_A=libnhlua.a clean
# The top level is serial anyway (.NOTPARALLEL in Makefile.top). No
# recover: with WANT_LIBNH, macOS.501 makes it need a target that 5.0.1 no
# longer has (UB-106), and the oracle does not use it.
make -C "$build_dir" \
    GITSUBMODULES=1 USE_MANDOC=1 WANT_LIBNH=1 \
    HACKDIR="$root/reference/oracle" \
    "$lua_dir/libnhlua.a" bogusmon data engrave epitaph oracles options quest.lua \
    rumors spec_levs check-dlb
# linux.501 makes libnh.a from ../lib/lua/liblua.a, where 5.0.0 kept Lua;
# 5.0.1 builds it in nhlua/ (UB-107).
mkdir -p "$build_dir/lib/lua"
cp "$build_dir/$lua_dir/libnhlua.a" "$build_dir/lib/lua/liblua.a"
make -C "$build_dir/src" \
    GITSUBMODULES=1 USE_MANDOC=1 WANT_LIBNH=1 \
    HACKDIR="$root/reference/oracle" libnh.a date.o

test -f "$build_dir/src/libnh.a"
# Record the -D flags libnh was compiled with. The oracle crate's bindgen run
# needs the same ones, or the generated struct layouts can differ from libnh's.
# $(CFLAGS) is for make to expand, not the shell.
# shellcheck disable=SC2016
make -C "$build_dir/src" -s --no-print-directory -f Makefile \
    -f <(printf 'nhrs-cflags:\n\t@printf "%%s\\n" $(CFLAGS)\n') \
    GITSUBMODULES=1 USE_MANDOC=1 WANT_LIBNH=1 \
    HACKDIR="$root/reference/oracle" nhrs-cflags \
    | rg '^-D' >"$build_dir/src/nhrs-cflags.txt"
# The stable macOS target also includes the executable's unixmain.o by mistake.
if ar t "$build_dir/src/libnh.a" | rg -qx 'unixmain\.o'; then
    ar d "$build_dir/src/libnh.a" unixmain.o
fi
# The Linux hints put the Lua archive itself in it (UB-100), which ld
# cannot use; the shim and the oracle crate link Lua on their own.
nested_archives="$(ar t "$build_dir/src/libnh.a" | rg '\.a$' || true)"
if [[ -n $nested_archives ]]; then
    # shellcheck disable=SC2086 # one member name per word
    ar d "$build_dir/src/libnh.a" $nested_archives
fi
mkdir -p "$build_dir/oracle"
cc -std=c99 -Wall -Wextra -Werror \
    -I"$build_dir/include" -I"$build_dir/$lua_dir" \
    -c "$root/oracle/libnh_services.c" -o "$build_dir/oracle/libnh_services.o"
# The mondata.h macros read struct layouts, so this one gets libnh's defines.
# shellcheck disable=SC2046 # one -D flag per word
cc -std=c99 -Wall -Wextra -Werror $(cat "$build_dir/src/nhrs-cflags.txt") \
    -I"$build_dir/include" -I"$build_dir/$lua_dir" \
    -c "$root/oracle/mondata_macros.c" -o "$build_dir/oracle/mondata_macros.o"
# Complete the archive so the shim and the Rust oracle tests
# (crates/nethack-oracle-sys) link the same objects.
ar r "$build_dir/src/libnh.a" "$build_dir/oracle/libnh_services.o" \
    "$build_dir/oracle/mondata_macros.o"
ranlib "$build_dir/src/libnh.a"
cc -std=c99 -Wall -Wextra -Werror \
    -I"$build_dir/include" -I"$build_dir/$lua_dir" \
    "$root/oracle/shim_oracle.c" "$build_dir/src/libnh.a" \
    "$build_dir/src/hacklib.a" \
    "$build_dir/$lua_dir/libnhlua.a" \
    "${oracle_link[@]}" \
    -o "$build_dir/oracle/shim-oracle"
# The oracle crates link the port's Lua 5.5.1 too, under the same names, so
# no Lua name may be left without the prefix of patch 0006.
unprefixed="$(nm -g --defined-only "$build_dir/src/libnh.a" "$build_dir/$lua_dir/libnhlua.a" \
    | awk 'NF == 3 { print $3 }' | rg '^_?lua' || true)"
if [[ -n $unprefixed ]]; then
    printf 'error: Lua names without the nhrs_ prefix:\n%s\n' "$unprefixed" >&2
    exit 1
fi
printf '%s\n' "$inputs_hash" >"$stamp"

printf 'Shim oracle: %s (build log %s)\n' "$build_dir/oracle/shim-oracle" "$log" >&3

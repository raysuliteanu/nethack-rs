#!/usr/bin/env bash
set -euo pipefail

# Compares Fedora's packaged NetHack 5.0.0, built with VAR_PLAYGROUND, with
# the port built on Fedora for the same directories (/usr/games/nethack and
# /var/games/nethack), on a terminal, in screens and bytes: --showpaths,
# random keys, saves restored by the other program, and endings. Runs in
# Docker's fedora image; the port is built in it as a packager would.
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root

if [[ ${1:-} != --inside ]]; then
    "$root/scripts/prepare-reference.sh"
    exec docker run --rm -v "$root:/work" fedora:latest /work/scripts/compare-fedora.sh --inside
fi

readonly game=/usr/games/nethack variable=/var/games/nethack
dnf -q -y install nethack gcc make ncurses-devel diffutils python3-pip >/dev/null
pip -q install pyte >/dev/null
curl -sSf https://sh.rustup.rs | sh -s -- -y -q --default-toolchain none >/dev/null
# shellcheck source=/dev/null
. "$HOME/.cargo/env"
lua="$(mktemp -d)/lua"
cp -R /work/reference/NetHack-5.0.0/submodules/lua "$lua"
make -s -C "$lua" a MYCFLAGS='-DLUA_USE_LINUX -DLUA_USE_DLOPEN -fPIC' >/dev/null
(cd /work && NETHACK_LUA_DIR="$lua" CARGO_TARGET_DIR=/tmp/target \
    NETHACK_HACKDIR="$game" NETHACK_VAR_PLAYGROUND="$variable" \
    cargo build --release --quiet --bin nethack)
install -m 755 /tmp/target/release/nethack "$game/nethack-rs"
# LD_PRELOAD, which fixes the seed, is ignored for a setgid program.
chmod g-s "$game/nethack"

paths() {
    "$game/$1" --showpaths 2>&1 | sed "s/^[^ ]*$1's\{0,1\} /X /"
}
diff <(paths nethack) <(paths nethack-rs)
failed=0
compare() {
    /work/scripts/compare-tty.py --bytes "$@" \
        --installed "$game/nethack" "$game/nethack-rs" "$game" "$variable" || failed=1
}
compare --keys 150 1 2 3
compare --keys 120 --restore 21 22
compare --keys 60 --end 41 42
exit "$failed"

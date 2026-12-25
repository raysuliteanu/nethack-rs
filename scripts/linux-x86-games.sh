#!/usr/bin/env bash
# Runs a just recipe that replays games in C and Rust, such as
# `linux-x86-games.sh supplied-sweep 800 1 5`, for Linux x86-64 on an arm64
# host, so that a difference shows before a push. C is built and everything is
# run under Docker's x86-64 emulation, but rustc crashes there, so the Rust
# programs are cross-compiled in the arm64 lane's image. Only CI runs the
# whole x86-64 lane (ADR 0005).
set -euo pipefail

if [[ $# -lt 1 ]]; then
    printf 'usage: %s RECIPE...\n' "$0" >&2
    exit 2
fi

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
readonly root

# Runs a command in IMAGE for PLATFORM. Both platforms share the x86-64 lane's
# reference/, and a target/ that no other lane uses.
run_in() {
    local platform="$1" image="$2"
    shift 2
    docker run --rm --init --platform "$platform" \
        -v "$root:/work" \
        -v nethack-rs-linux-amd64-reference:/work/reference \
        -v nethack-rs-linux-amd64-cross-target:/work/target \
        -v nethack-rs-linux-arm64-cargo:/opt/cargo/registry \
        "$image" "$@"
}

for arch in arm64 amd64; do
    docker build --quiet --platform "linux/$arch" \
        -f "$root/scripts/linux-lane.Dockerfile" -t "nethack-rs-linux-$arch" "$root" >/dev/null
done
docker build --quiet --platform linux/arm64 \
    -f "$root/scripts/linux-cross.Dockerfile" -t nethack-rs-linux-cross "$root" >/dev/null

# The Rust programs link the lane's own Lua.
run_in linux/amd64 nethack-rs-linux-amd64 ./scripts/build-lua.sh >/dev/null
run_in linux/arm64 nethack-rs-linux-cross bash -euc '
    cargo build --quiet --bins -p nethack-rs -p nethack-tty -p nethack-verification --target x86_64-unknown-linux-gnu
    mkdir -p target/debug
    find target/x86_64-unknown-linux-gnu/debug -maxdepth 1 -type f -perm -u+x \
        -exec cp {} target/debug/ \;'

# The recipes build with cargo. This stand-in accepts only a build of
# programs made above, so a recipe that needs more of cargo fails.
# shellcheck disable=SC2016
run_in linux/amd64 nethack-rs-linux-amd64 bash -euc '
    mkdir /tmp/bin
    cat >/tmp/bin/cargo <<"EOF"
#!/bin/sh
if [ $# -eq 6 ] && [ "$1 $2 $3 $4 $5" = "build --quiet -p nethack-verification --bin" ] \
    && [ -x "/work/target/debug/$6" ]; then
    exit 0
fi
if [ "$*" = "build -p nethack-verification --bins" ]; then
    exit 0
fi
echo "error: cargo $* cannot run under x86-64 emulation; only CI can run this" >&2
exit 1
EOF
    # The Justfile asks rustc for the host, which would crash.
    printf "#!/bin/sh\necho host: x86_64-unknown-linux-gnu\n" >/tmp/bin/rustc
    chmod +x /tmp/bin/cargo /tmp/bin/rustc
    PATH="/tmp/bin:$PATH" just "$@"' just "$@"

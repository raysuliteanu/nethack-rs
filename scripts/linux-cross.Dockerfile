# Adds an x86-64 cross compiler to the arm64 lane image, for
# scripts/linux-x86-games.sh: rustc crashes under Docker's x86-64 emulation.
FROM nethack-rs-linux-arm64

# The game links ncurses, so the x86-64 build needs the x86-64 library.
RUN dpkg --add-architecture amd64 \
    && apt-get update \
    && apt-get install -y --no-install-recommends \
        gcc-x86-64-linux-gnu libc6-dev-amd64-cross libncurses-dev:amd64 \
    && rm -rf /var/lib/apt/lists/*

COPY rust-toolchain.toml /tmp/rust-toolchain.toml
RUN cd /tmp && rustup target add x86_64-unknown-linux-gnu \
    && rm /tmp/rust-toolchain.toml

ENV CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc

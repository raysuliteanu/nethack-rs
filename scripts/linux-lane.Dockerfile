# The pinned Linux lanes: build the C reference and oracle with linux.500 and
# run the Rust checks. Run them through `just linux <recipe>`. The digest is
# the multi-platform index, so arm64 and amd64 use the same Debian release.
FROM debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        build-essential ca-certificates curl git groff-base just libclang-dev \
        libncurses-dev mandoc pkg-config python3 ripgrep shellcheck uuid-dev \
    && rm -rf /var/lib/apt/lists/*

ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
COPY rust-toolchain.toml /tmp/rust-toolchain.toml
# rustup reads the pinned toolchain from the copied rust-toolchain.toml.
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
        | sh -s -- -y --no-modify-path --default-toolchain none \
    && cd /tmp && rustup toolchain install && rustup show active-toolchain \
    && rm /tmp/rust-toolchain.toml

# The repository is bind-mounted; the reference checkout and builds live in
# their own volume so Linux worktrees never touch the host's.
RUN git config --global --add safe.directory '*'
WORKDIR /work

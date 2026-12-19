# The pinned Linux lanes: build the C reference and oracle with linux.500 and
# run the Rust checks. Run them through `just linux <recipe>`. The digest is
# the multi-platform index, so arm64 and amd64 use the same Debian release.
FROM debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        build-essential ca-certificates curl git groff-base just libclang-dev \
        libncurses-dev mandoc pkg-config python3 python3-pyte ripgrep shellcheck \
        universal-ctags uuid-dev \
    && rm -rf /var/lib/apt/lists/*

ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
COPY rust-toolchain.toml /tmp/rust-toolchain.toml
# rustup reads the pinned toolchain from the copied rust-toolchain.toml.
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
        | sh -s -- -y --no-modify-path --default-toolchain none \
    && cd /tmp && rustup toolchain install && rustup show active-toolchain \
    && rm /tmp/rust-toolchain.toml

# The pinned nightly for `just check-miri` and `just check-asan`; keep it the
# same as `nightly` in the Justfile.
ARG RUST_NIGHTLY=nightly-2026-11-15
RUN rustup toolchain install "$RUST_NIGHTLY" --profile minimal \
        --component miri,rust-src

# cargo-nextest runs each oracle test in its own process. Pinned release
# binaries, checked against the digests GitHub publishes for them.
ARG NEXTEST_VERSION=0.9.133
RUN set -eu; \
    case "$(uname -m)" in \
        aarch64) sha=8e4d241c78f9cbf5ca8597b13004f0441c18af484ea105b8f83b44a716c82d3d ;; \
        x86_64) sha=a9f992321e8759818400d93abb9477b4b11422d18d216e8d208505bd73454103 ;; \
        *) echo "unsupported architecture: $(uname -m)" >&2; exit 1 ;; \
    esac; \
    archive="cargo-nextest-${NEXTEST_VERSION}-$(uname -m)-unknown-linux-gnu.tar.gz"; \
    curl --proto '=https' --tlsv1.2 -fsSL -o "/tmp/$archive" \
        "https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-${NEXTEST_VERSION}/$archive"; \
    echo "$sha  /tmp/$archive" | sha256sum -c -; \
    tar -xzf "/tmp/$archive" -C "$CARGO_HOME/bin"; \
    rm "/tmp/$archive"; \
    "$CARGO_HOME/bin/cargo-nextest" nextest --version

# cargo-fuzz runs the fuzz targets (just fuzz). Pinned, built with the
# versions its release locked.
ARG CARGO_FUZZ_VERSION=0.13.2
RUN cargo install --quiet --locked cargo-fuzz --version "$CARGO_FUZZ_VERSION" \
    && cargo fuzz --version

# The repository is bind-mounted; the reference checkout and builds live in
# their own volume so Linux worktrees never touch the host's.
RUN git config --global --add safe.directory '*'
WORKDIR /work

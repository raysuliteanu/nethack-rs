default: check

# Run the Rust and shell checks used for each increment.
check: reference-lua
    cargo fmt --all -- --check
    cargo clippy --all-targets -- -D warnings
    cargo test --all-targets
    shellcheck -x scripts/*.sh

# Fetch and verify the pinned C reference source and Lua submodule.
reference:
    ./scripts/prepare-reference.sh

# Build the exact Lua 5.4.8 library used by the Rust engine.
reference-lua:
    ./scripts/build-lua.sh

# Build the pinned C reference tty game in a separate worktree.
reference-build:
    ./scripts/build-reference.sh

# Build the shim oracle and verify repeatable startup window traces.
oracle-smoke:
    ./scripts/smoke-shim-oracle.sh

# Build the patched libnh archive that the oracle tests link.
oracle-lib: reference-lua
    ./scripts/build-shim-oracle.sh

# Lint and run the in-process oracle tests (crates/nethack-oracle*), one
# process per test (cargo-nextest; C globals cannot be reset between tests).
oracle-test: oracle-lib
    cargo clippy -p nethack-oracle-sys -p nethack-oracle --all-targets -- -D warnings
    cargo nextest run -p nethack-oracle-sys -p nethack-oracle --all-targets

# Compare C and Rust dungeon init (RNG trace, topology) for seeds, default 1.
dungeon-compare *seeds:
    ./scripts/compare-dungeon.sh {{seeds}}

# Compare dungeon initialization for seeds 1 through `count`.
dungeon-sweep count="200":
    ./scripts/compare-dungeon.sh $(seq 1 {{count}})

# Compare C and Rust level 1 (RNG trace, then level dump) for seeds, default 1.
level-compare *seeds:
    ./scripts/compare-level.sh {{seeds}}

# Compare level 1 generation for seeds 1 through `count`.
level-sweep count="200":
    ./scripts/compare-level.sh $(seq 1 {{count}})

# Replay a keystroke script in C and Rust and compare RNG, window and state.
replay-compare script="oracle/scripts/smoke.keys" *seeds:
    ./scripts/compare-replay.sh {{script}} {{seeds}}

# The x86-64 lane runs only in CI (.github/workflows/linux-x86-64.yml).
# Run a recipe in the pinned Linux arm64 lane (Docker), e.g. `just linux check`.
linux +recipe:
    ./scripts/linux-lane.sh arm64 {{recipe}}

# Count C engine functions with a Rust counterpart and validate the markers.
port-coverage:
    ./scripts/port-coverage.sh

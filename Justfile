default: check

# Run the Rust and shell checks used for each increment.
check: reference-lua
    cargo fmt --all -- --check
    cargo clippy --all-targets -- -D warnings
    cargo test --all-targets
    shellcheck scripts/*.sh

# Fetch and verify the pinned C reference source and Lua submodule.
reference:
    ./scripts/prepare-reference.sh

# Build the exact Lua 5.4.8 library used by the Rust engine.
reference-lua:
    ./scripts/build-lua.sh

# Build the pinned C reference natively on macOS in a separate worktree.
reference-build:
    ./scripts/build-reference-macos.sh

# Build the shim oracle and verify repeatable startup window traces.
oracle-smoke:
    ./scripts/smoke-shim-oracle.sh

# Compare C and Rust dungeon initialization after a new game.
dungeon-compare:
    ./scripts/compare-dungeon.sh

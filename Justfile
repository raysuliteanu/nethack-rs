default: check

# Run the Rust and shell checks used for each increment.
check: lua naming-check panic-check check-data
    cargo fmt --all -- --check
    cargo clippy --all-targets -- -D warnings
    cargo test --all-targets
    cargo clippy -p nethack-data --all-targets -- -D warnings
    cargo test -p nethack-data
    cargo clippy -p nethack-fuzzing --all-targets -- -D warnings
    cargo test -p nethack-fuzzing
    cargo clippy -p nethack-verification --all-targets -- -D warnings
    cargo test -p nethack-verification
    ./scripts/source-notices.py
    shellcheck -x scripts/*.sh scripts/release

# The nightly for Miri and ASAN, pinned by date (also in
# scripts/linux-lane.Dockerfile). rust-toolchain.toml keeps pinning the stable
# toolchain that `just check` uses. Install it with
# `rustup toolchain install <nightly> --profile minimal --component miri,rust-src`.
nightly := "nightly-2026-11-15"
host := `rustc -vV | sed -n 's/^host: //p'`

# Run the library tests under Miri; tests that call into Lua are compiled out.
# Without isolation: the paniclog's entries have the local time. Run by hand,
# not in verify: Miri cannot run C, so it leaves out the tests of nearly all
# the unsafe code (the Lua FFI), which check-asan runs.
check-miri: lua
    MIRIFLAGS="-Zmiri-disable-isolation" cargo +{{nightly}} miri test -p nethack-rs -p nethack-data -p nethack-tty --lib

# Run the library tests, including the Lua FFI ones, under AddressSanitizer.
# Without -Zbuild-std: with it, every binary (even hello world) segfaults at
# startup on aarch64 Linux with this nightly. std itself is not instrumented.
# --target keeps build scripts and proc macros uninstrumented.
check-asan: lua
    RUSTFLAGS="-Zsanitizer=address" RUSTDOCFLAGS="-Zsanitizer=address" \
        cargo +{{nightly}} test --target {{host}} -p nethack-rs -p nethack-data -p nethack-tty --lib

# Everything CI runs: the checks, ASAN, then the C comparisons that pass.
# CI runs each part below in a job of its own, at the same time.
verify: verify-checks verify-oracle verify-levels verify-replays verify-games verify-saves

verify-checks: check check-asan oracle-smoke port-coverage

verify-oracle: oracle-test

verify-levels: dungeon-sweep level-sweep

verify-replays: replay-sweep look-sweep move-sweep

verify-games: item-sweep monster-sweep feature-sweep play-sweep

verify-saves: save-sweep restore-corpus exchange-tty endings check-data

# Fuzz `target` (options, save, bones or lua; see crates/nethack-fuzzing) for
# `seconds`, under AddressSanitizer. The corpus in fuzz/corpus/ starts from a
# save and bones that the port makes, the oracle's options file and the
# game's level scripts, and grows from run to run; failures go in
# fuzz/artifacts/. Needs cargo-fuzz (`cargo install cargo-fuzz`). The Lua
# target leaves leak checks off, as a script error may leak
# (docs/unsafe-audit.md), and fails a script that runs over 10 seconds.
fuzz target seconds="300": lua reference
    #!/usr/bin/env bash
    set -euo pipefail
    corpus="fuzz/corpus/{{target}}"
    if [[ ! -d $corpus ]]; then
        mkdir -p "$corpus"
        case "{{target}}" in
            save|bones) cargo run --quiet -p nethack-fuzzing --bin fuzz_seeds fuzz/corpus ;;
            options) cp oracle/scripts/options.nethackrc "$corpus/" ;;
            lua) cp reference/NetHack-5.0.1/dat/*.lua "$corpus/" ;;
        esac
    fi
    flags=(-max_total_time={{seconds}})
    if [[ "{{target}}" == lua ]]; then
        # Lua leaks what a callback holds when it longjmps out of it
        # (docs/unsafe-audit.md); ASAN_OPTIONS also covers the check at exit.
        flags+=(-detect_leaks=0 -timeout=10)
        export ASAN_OPTIONS="${ASAN_OPTIONS:+$ASAN_OPTIONS:}detect_leaks=0"
    fi
    cd fuzz
    # As the game is built (-O): integers wrap as C's do, unchecked.
    cargo +{{nightly}} fuzz run -O "{{target}}" "corpus/{{target}}" -- "${flags[@]}"

# Fuzz every target for `seconds` each, as the nightly job does; fails if any
# target finds an input that fails.
fuzz-all seconds="600":
    #!/usr/bin/env bash
    set -uo pipefail
    failed=0
    for target in options save bones lua; do
        just fuzz "$target" {{seconds}} || failed=1
    done
    exit "$failed"

# Check names and `C:` markers in the Rust code against AGENTS.md and the
# pinned C source. Words it should accept go in scripts/naming-exceptions.txt.
naming-check: reference
    ./scripts/naming-check.py

# Check that every place the game can panic shows its kind (phase F of
# docs/refactoring-plan-stage-2.md): `--list` prints the sites.
panic-check *args:
    ./scripts/panic-check.py {{args}}

# Fetch and verify the pinned C reference source (with its Lua).
reference:
    ./scripts/prepare-reference.sh

# Build the Lua 5.5.1 library that the game links, from the vendor/lua submodule.
lua:
    ./scripts/build-lua.sh

# Build the pinned C reference tty game in a separate worktree.
reference-build:
    ./scripts/build-reference.sh

# Generate the C reference clangd database (requires Bear with parse-sh).
generate-compiledb:
    #!/usr/bin/env bash
    set -euo pipefail
    source ./scripts/lane.sh
    build="$PWD/reference/build/${lane}-NetHack-5.0.1"
    if [[ ! -f "$build/Makefile" || ! -f "$build/include/nhlua.h" ]]; then
        printf 'error: C reference build is not ready; run just reference-build first\n' >&2
        exit 1
    fi
    make -C "$build" -nBw GITSUBMODULES=1 USE_MANDOC=1 WANT_WIN_TTY=1 nethack \
        | bear parse-sh -C "$build" -o "$build/compile_commands.json"

# Build the shim oracle and verify repeatable startup window traces.
oracle-smoke:
    ./scripts/smoke-shim-oracle.sh

# Build the patched libnh archive that the oracle tests link.
oracle-lib: lua
    ./scripts/build-shim-oracle.sh

# Lint and run the in-process oracle tests (crates/nethack-oracle*), one
# process per test (cargo-nextest; C globals cannot be reset between tests).
oracle-test: oracle-lib
    cargo clippy -p nethack-oracle-sys -p nethack-oracle --all-targets -- -D warnings
    cargo nextest run -p nethack-oracle-sys -p nethack-oracle --all-targets

# Regenerate the static tables in crates/nethack-data/src/tables/ from the
# compiled C tables.
gen-tables: oracle-lib
    cargo run --quiet -p nethack-oracle --bin gen_tables
    ./scripts/source-notices.py --fix
    cargo fmt --all

# Regenerate the table of C's enumeration names
# (crates/nethack-data/src/tables/enum_names.rs) from the C game's
# `--dumpenums`.
gen-enum-names: reference-build
    #!/usr/bin/env bash
    set -euo pipefail
    source ./scripts/lane.sh
    "reference/build/${lane}-NetHack-5.0.1/src/nethack" --dumpenums \
        | ./scripts/gen-enum-names.py > crates/nethack-data/src/tables/enum_names.rs
    ./scripts/source-notices.py --fix
    cargo fmt --all

# RNG trace from the start of newgame(), then the dungeon topology. With
# `--role R` first, race, gender and alignment are left random.
# Compare C and Rust new games through init_dungeons() for seeds, default 1.
dungeon-compare *args:
    ./scripts/compare-dungeon.sh {{args}}

# Compare new games through init_dungeons() for all 13 roles, seeds 1..count.
dungeon-sweep count="200":
    for role in Arc Bar Cav Hea Kni Mon Pri Rog Ran Sam Tou Val Wiz; do \
        ./scripts/compare-dungeon.sh --role "$role" $(seq 1 {{count}}) || exit 1; \
    done

# Compare C and Rust level 1 (RNG trace, then level dump) for seeds, default 1.
level-compare *seeds:
    ./scripts/compare-level.sh {{seeds}}

# Build every level of the dungeon in one game, in C and Rust, and compare
# each level for seeds 1 through `count`.
level-sweep count="200":
    ./scripts/compare-all-levels.sh $(seq 1 {{count}})

# Replay a keystroke script in C and Rust and compare RNG, window and state.
replay-compare script="oracle/scripts/smoke.keys" *seeds="":
    ./scripts/compare-replay.sh {{script}} {{seeds}}

# Replay a keystroke script for every valid role, race, gender and alignment.
replay-sweep script="oracle/scripts/empty.keys" count="20":
    ./scripts/replay-sweep.sh {{script}} $(seq 1 {{count}})

# Replay the look (`:`, `;` with the getpos cursor) and inventory (`i`)
# scripts for every valid role, race, gender and alignment, seeds 1 through
# `count` (Phase 6's exit).
look-sweep count="20":
    ./scripts/replay-sweep.sh oracle/scripts/look-inventory.keys $(seq 1 {{count}})
    ./scripts/replay-sweep.sh oracle/scripts/farlook.keys $(seq 1 {{count}})

# Replay the monster-free scripts that move the hero (Phase 7.1), with no
# starting pet and no monster made from the start of newgame(). Every hero
# gets the same map for a seed, so oracle/scripts/move covers many seeds
# with one hero, and fails if no map reaches a required feature; the
# sweeps then cover every hero on a few seeds where none steps on a trap.
move-sweep:
    ./scripts/replay-scenarios.py --options pettype:none --no-monsters \
        --require door-opens,door-resists,boulder-pushed,boulder-stuck,stairs-down,stairs-up,hidden-found,engraving-read,ran,run-turned,travelled \
        oracle/scripts/move
    ./scripts/replay-scenarios.py --options pettype:none --no-monsters --prompts \
        --require fought-nothing,extended-command oracle/scripts/commands
    ./scripts/replay-sweep.sh --options pettype:none --no-monsters oracle/scripts/walk.keys 1 5
    ./scripts/replay-sweep.sh --options pettype:none --no-monsters oracle/scripts/run.keys 1 2
    ./scripts/replay-sweep.sh --options pettype:none --no-monsters oracle/scripts/travel-stairs.keys 6 7
    ./scripts/replay-sweep.sh --options pettype:none --no-monsters oracle/scripts/rest.keys 1 2 3

# Let the bot play games of `commands` commands for every role, seeds `first`
# through `last`, and compare them with C. Phase 8's exit is
# `just play-sweep 5000 1 200`, which CI runs in parts beside `verify`.
play-sweep commands="1500" first="1" last="5":
    ./scripts/play-sweep.sh {{commands}} $(seq {{first}} {{last}})

# The nightly soak: bot games for every role on `count` new seeds a night, from
# the usual start, from unusual states and in wizard mode, replayed in C and
# Rust; see scripts/soak.sh. `first` replays a night's seeds.
soak count="10" first="":
    ./scripts/soak.sh {{count}} {{first}}

# As `play-sweep`, but each game starts with the monsters, things and places
# of one line of oracle/scripts/supplies.txt. Phase 9's exit is
# `just supplied-sweep 800 6801 7000`, which CI runs in parts beside `verify`.
supplied-sweep commands="800" first="1" last="5":
    ./scripts/play-sweep.sh --supplies oracle/scripts/supplies.txt {{commands}} $(seq {{first}} {{last}})

# Let the bot play games in four sessions of `commands` commands with a save
# between them, for every role, then shorter ones with the supplies of
# `supplied-sweep`, whose heroes die soon, then games in wizard mode, where
# heroes always find the bones of earlier ones. Replay them in C, in Rust, and
# with C and Rust taking turns on one save file, and compare the traces, save
# files, bones files and score files after each session.
save-sweep commands="250" first="1" last="10":
    ./scripts/compare-replay.sh oracle/scripts/empty.keys 1
    cargo build -p nethack-verification --bins
    ./scripts/replay-sessions.py --commands {{commands}} {{first}} {{last}}
    ./scripts/replay-sessions.py --supplies oracle/scripts/supplies.txt --commands 40 --sessions 6 {{first}} {{last}}
    ./scripts/replay-sessions.py --wizard --commands 300 --sessions 8 {{first}} {{last}}

# Play sessions of saved and restored games in C and the port and compare
# them, with replay-sessions.py's own arguments: for one role or seed of
# `save-sweep`.
session-compare *args: oracle-lib
    cargo build -p nethack-verification --bins
    ./scripts/replay-sessions.py {{args}}

# Keep, under `directory`/<lane>, C's playgrounds as they are before each
# restore of a few of save-sweep's games, with the keys of the session that
# follows: save and bones files of the pinned version, for a later one to read.
save-corpus directory="oracle/saves":
    ./scripts/compare-replay.sh oracle/scripts/empty.keys 1
    cargo build -p nethack-verification --bins
    ./scripts/replay-sessions.py --keep {{directory}} --commands 250 1 2
    ./scripts/replay-sessions.py --keep {{directory}} --wizard --commands 300 --sessions 8 1 1

# Restore the save files of oracle/saves-5.0.0/<lane>, made by C 5.0.0, in C
# and in Rust, play the session that followed each, and the sessions of
# oracle/bones-5.0.0 that find its bones, and compare the games.
restore-corpus *points:
    ./scripts/compare-replay.sh oracle/scripts/empty.keys 1
    cargo build -p nethack-verification --bins
    ./scripts/restore-corpus.py {{points}}

# Phase 10's exit: each game is saved every 400 commands, and C and Rust take
# turns to play it; the result must be the same as when C plays it alone.
# Compare long games that move between C and Rust with games of C alone.
long-save-sweep first="1" last="12":
    ./scripts/compare-replay.sh oracle/scripts/empty.keys 1
    cargo build -p nethack-verification --bins
    ./scripts/replay-sessions.py --commands 400 --sessions 15 {{first}} {{last}}

# Move games back and forth between Rust and the C game that players have, in a
# terminal, with bones both ways. Both restore and save each file at once, and
# the two new files must have the same meaning.
exchange-tty first="1" last="12": reference-build
    ./scripts/compare-replay.sh oracle/scripts/empty.keys 1
    cargo build -p nethack-verification --bins
    ./scripts/exchange-tty.py {{first}} {{last}}

# Compare the ways to end a game, score files included: quitting, escaping,
# ascending and a few odd deaths.
endings:
    ./scripts/compare-replay.sh oracle/scripts/empty.keys 1
    cargo build -p nethack-verification --bins
    ./scripts/compare-endings.py

# Replay what monsters do to a hero and their things, and what eating one does
# (Phase 8): a fixed script for each effect of a corpse, a long one that waits,
# runs and fights for up to 3,000 turns, then games of the bot that start
# with the monsters and things in oracle/scripts/supplies.txt.
monster-sweep count="46":
    ./scripts/replay-scenarios.py --prompts \
        --require telepathy,poison-resistant,fire-resistant,cold-resistant,sleep-resistant,disintegration-resistant,shock-resistant,acid-resistant,stoning-resistant,teleporting,teleport-control,strength-eaten,wraith-eaten,newt-buzz,invisible-eaten,stunned-by-bat,hallucinating-eaten,speed-uncertain,shape-changed,mimicked,lycanthropy,displaced-eaten,brain-food,nurse-eaten,pet-eaten,cannibal,slimed,petrified,sickness-cured \
        oracle/scripts/corpses
    ./scripts/replay-sweep.sh oracle/scripts/long-life.keys 1 2 3
    ./scripts/play-sweep.sh --supplies oracle/scripts/supplies.txt 800 $(seq 1 {{count}})

# Replay what Phase 9 ported: scripts that use wished-for tools, scripts that
# teleport in wizard mode to Gehennom, the Quest, the Planes and a shop, then games
# of the bot that start with the lines of oracle/scripts/supplies.txt that
# `monster-sweep` leaves out.
feature-sweep count="151":
    ./scripts/replay-scenarios.py --prompts \
        --require grappled,horn-of-plenty,unicorn-horn-cured,royal-jelly-rubbed,candelabrum-filled,candelabrum-lit,trap-set,corpse-tinned,silent-chat \
        oracle/scripts/wishes
    ./scripts/replay-scenarios.py --prompts --wizard \
        --require gehennom,vlads-tower,quest,endgame,shop-robbed,shop-used-up,throw-ranges oracle/scripts/wishes-wizard
    ./scripts/play-sweep.sh --supplies oracle/scripts/supplies.txt 500 $(seq 47 {{count}})

# Play the C tty game and the port side by side on a terminal under the same
# seeds, and compare the screens; see scripts/compare-tty.py. Needs Python's
# pyte.
compare-tty *args: reference-build
    ./scripts/install.sh --name nethack-rs reference/tty-playground
    ./scripts/compare-tty.py {{args}}

# Compare C and the port on every command-line form that `nethack --usage`
# lists; see scripts/compare-arguments.sh.
compare-arguments: reference-build
    ./scripts/install.sh --name nethack-rs reference/tty-playground
    ./scripts/compare-arguments.sh

# Time the port against the C build: level generation, a bot game of
# `commands` commands, and restoring and saving it (needs hyperfine); see
# scripts/bench-compare.sh. `cargo bench` times the same work in the port alone.
bench-compare commands="1000" seed="1":
    ./scripts/bench-compare.sh {{commands}} {{seed}}

# As compare-tty, with C built as Homebrew builds it (VAR_PLAYGROUND) and the
# port installed alike, with the files that games change in reference/tty-var.
compare-tty-var *args:
    mkdir -p reference/tty-var
    NETHACK_VAR_PLAYGROUND="$PWD/reference/tty-var" ./scripts/build-reference.sh
    ./scripts/install.sh --name nethack-rs --var reference/tty-var reference/tty-playground-var
    ./scripts/compare-tty.py --var {{args}}

# Compare the port with C as upstream's `make install` installs it, with the
# stock Linux hints; for the Linux lane: `just linux compare-make-install`.
compare-make-install:
    ./scripts/compare-make-install.sh

# Compare the port, built on Fedora, with Fedora's packaged NetHack (Docker).
compare-fedora:
    ./scripts/compare-fedora.sh

# Compare C and the port built with NOCWD_ASSUMPTIONS, with sysconf moving
# each kind of file; see scripts/compare-nocwd.sh.
compare-nocwd:
    ./scripts/compare-nocwd.sh

# Install the game in PLAYGROUND, a C game's directory, or where C's
# `make install` puts it; see docs/install.md.
install playground="" *flags="":
    ./scripts/install.sh {{flags}} {{playground}}

# Check that data/ and vendor/lua are still what the pinned C build has, when
# there is a C build (just reference-build) to compare with.
check-data:
    ./scripts/check-data.sh

# Let the bot play games with the options of oracle/scripts/options.txt, a
# line of them for each seed, and with the options file next to it.
option-sweep last="22":
    ./scripts/play-sweep.sh --options oracle/scripts/options.txt 500 $(seq 1 {{last}})
    ./scripts/play-sweep.sh --options-file oracle/scripts/options.nethackrc 500 1 2 3 4 5

# Replay the monster-free scripts that use items (Phases 7.2 to 7.5), on
# seeds whose map or hero has what they use.
item-sweep:
    ./scripts/replay-scenarios.py --options pettype:none --no-monsters --prompts \
        --require lamp-lit,lamp-put-out,picked-up,pick-up-menu,heavy-load,cannot-lift,items-compared,label-read,dropped,drop-menu,drop-by-kind,cannot-drop,too-many,fell-downstairs,knocked-downstairs,put-in,took-out,looked-inside,locked-box,box-empty,tipped,named,called,item-actions,adjusted,in-use-list,kind-list,engraved,weapon-dulled,autopickup,altar-drop,encumbered \
        oracle/scripts/items
    ./scripts/replay-scenarios.py --options pettype:none --no-monsters --prompts \
        --require put-on,took-off,took-all-off,cursed-armor,welded,ring-worn,amulet-worn,levitated,floated-down,wielded,two-weapons,quivered \
        oracle/scripts/wear
    ./scripts/replay-scenarios.py --options pettype:none --no-monsters --prompts \
        --require ate,ate-fill,meal-resumed,meal-stopped,rotten-food,nauseated,vomited,confused,fainted,fortune-read,tin-opened,tin-eaten,tin-discarded,corpse-tasted,corpse-sickened,conduct-broken,spinach \
        oracle/scripts/eat
    ./scripts/replay-scenarios.py --options pettype:none --no-monsters --prompts \
        --require healed,quaffed-water,juice,drunk,potion-confused,confused-loot,potion-slept,paralysed,invisible,hastened,slowed-down,blinded,felt-around,hallucinated,strange-name,floating,out-of-reach,dropped-from-above,level-gained,stronger,sickened,blessed-by-water,potions-mixed,mixture-changed,mixture-exploded,energised \
        oracle/scripts/potions
    ./scripts/replay-scenarios.py --options pettype:none --no-monsters --prompts \
        --require scroll-read,read-something,confused-reading,blank-scroll,area-lit,area-darkened,remove-curse,armor-enchanted,weapon-enchanted,erodeproofed,armor-destroyed,hands-glow,identified,identify-menu,charged,spell-forgotten,earth-scroll,gas-cloud,scroll-blanked,book-blanked,book-written,scroll-miswritten,marker-dried,book-studied,book-failed,dull-book,spell-cast,spell-unaffordable,spells-listed,scared-laughter \
        oracle/scripts/reading
    ./scripts/replay-scenarios.py --options pettype:none --no-monsters --prompts \
        --require zapped-self,ray-bounced,ray-missed-hero,ray-hit-hero,item-burned,item-froze,item-shocked,armor-burned,blinded-by-flash,door-locked-by-magic,door-unlocked-by-magic,door-broken-by-magic,hidden-revealed,rock-fell,stone-broke,things-polymorphed,probed,dreaded,direction-help,engraving-vanished,engraved-with-wand \
        oracle/scripts/wands
    ./scripts/replay-scenarios.py --options pettype:none --no-monsters --prompts \
        --require jumped,jump-refused,photographed,listened,listened-to-dead,hidden-heard,mirrored,whistled,rang-bell,leashed-nobody,towelled,whipped-self,cracked-whip,candle-lit,oil-lit,burning-oil-drunk,rubbed-lamp,stone-rubbed,greased,no-corpse-to-tin,figurine-broke,pied,polearm,pole-missed,bag-bit,book-flipped,coin-flipped,wand-broken,skills-listed,skill-advanced,skill-flagged,boulder-felt,boulder-in-way,no-leverage,hero-fell \
        oracle/scripts/tools
    ./scripts/replay-scenarios.py --options pettype:none --no-monsters --prompts \
        --require exercised,abused,exercise-told,gas-breathed,hunger \
        oracle/scripts/state

# Name the scenarios of `directory` that reach `feature`, with the item
# sweep's options: for choosing seeds that reach it on a lane.
scenarios-reaching feature directory: oracle-lib
    ./scripts/replay-scenarios.py --options pettype:none --no-monsters --prompts \
        --which {{feature}} {{directory}}

# Run a recipe in the pinned Linux arm64 lane (Docker), e.g. `just linux check`.
linux +recipe:
    ./scripts/linux-lane.sh arm64 {{recipe}}

# Under emulation, on an arm64 host; the whole x86-64 lane runs only in CI
# (.github/workflows/linux.yml). Try it before a push.
# Run a recipe that replays games for Linux x86-64, e.g. `just linux-x86 play-sweep`.
linux-x86 +recipe:
    ./scripts/linux-x86-games.sh {{recipe}}

# Run a recipe in the Linux lane of another machine, reached through Rex,
# e.g. `NETHACK_RS_REMOTE_HOST=box just linux-remote verify` for a native
# x86-64 run before a push. See scripts/linux-remote.sh.
linux-remote +recipe:
    ./scripts/linux-remote.sh {{recipe}}

# Add a release to CHANGELOG.md from the commits since the last tag, before
# tagging it, e.g. `just changelog 0.1.2`. Then add by hand what the commits do
# not show; the section is also the text of the GitHub release.
changelog version:
    #!/usr/bin/env bash
    set -euo pipefail
    if grep -qF '## {{version}} (' CHANGELOG.md; then
        echo "error: CHANGELOG.md already has {{version}}" >&2
        exit 1
    fi
    git-cliff --unreleased --tag "v{{version}}" --prepend CHANGELOG.md

# List docs/upstream-bugs.md by the state of each entry's GitHub issue (needs gh).
upstream-status:
    ./scripts/upstream-status.py

# Count C engine functions with a Rust counterpart and validate the markers.
port-coverage:
    ./scripts/port-coverage.sh

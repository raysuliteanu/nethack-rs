// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from options.c, restore.c, bones.c and
// sp_lev.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2008.
// Copyright (c) Michael Allison, 2009.
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985,1993.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) 1989 by Jean-Christophe Collet
// NetHack may be freely redistributed.  See license for details.

//! Entry points for the fuzz targets in `fuzz/` (Phase 12, item 1). Each
//! gives untrusted input to one of the game's readers, as the program would,
//! and [`run`] tells the failures that C has too from the port's own.

use std::cell::RefCell;
use std::path::Path;

use nethack_rs::dungeon::LevelAddress;
use nethack_rs::end_of_game::take_game_panic;
use nethack_rs::game::Game;
use nethack_rs::interface::window::HeadlessWindowPort;
use nethack_rs::lua::LuaEngine;
use nethack_verification::oracle_startup::OracleOptions;

/// Panics that end the game where C ends it too, with C's message, by its
/// start: C's `error()` when a save file can't be read, C's `panic()` for a
/// script that runs too long or fails where C gives up on it, or a map position
/// far off the map, and the
/// headless window port running out of answers, which only a prompt that the
/// input asks for again and again can do.
const EXPECTED_FAILURES: [&str; 5] = [
    "Error restoring old game.",
    "Lua error",
    "Lua time exceeded",
    "newsym: attempting screen update for <",
    "a headless session's script gives every key the game reads",
];

/// Whether a panic that said `text` is one of [`EXPECTED_FAILURES`].
fn is_expected(text: &str) -> bool {
    EXPECTED_FAILURES
        .iter()
        .any(|start| text.starts_with(start))
}

thread_local! {
    /// The panics of the running input, with where they happened.
    static PANICS: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
}

/// Runs `body` on one input. A panic that C does not have aborts the process,
/// which the fuzzer reports, after printing what it said and where.
///
/// With `in_lua`, panics in native Lua functions are expected: `lua::guard()`
/// turns them into Lua errors, which a hostile script provokes on purpose. The
/// target then looks for memory errors, which AddressSanitizer reports.
pub fn run(in_lua: bool, body: impl FnOnce()) {
    if let Some((text, place)) = unexpected_failure(in_lua, body) {
        eprintln!("unexpected panic at {place}: {text}");
        std::process::abort();
    }
}

/// Runs `body` and gives the panic that C does not have, if there was one,
/// with where it happened.
fn unexpected_failure(in_lua: bool, body: impl FnOnce()) -> Option<(String, String)> {
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| {
        std::panic::set_hook(Box::new(|failure| {
            let text = text_of(failure.payload());
            let place = failure
                .location()
                .map(ToString::to_string)
                .unwrap_or_default();
            PANICS.with_borrow_mut(|panics| panics.push((text, place)));
        }));
    });
    PANICS.with_borrow_mut(Vec::clear);
    // A mark left by an earlier input's panic is not this one's.
    take_game_panic();
    let finished = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)).is_ok();
    // C's own panic(): a script can ask for what C gives up on, such as a
    // monster class that does not exist, and the game then ends in C too.
    let game_panicked = take_game_panic();
    let panics = PANICS.take();
    let unexpected = |(text, _): &&(String, String)| !is_expected(text);
    if in_lua {
        // `guard()` caught the others; only one that ended the run counts.
        panics
            .last()
            .filter(|_| !finished && !game_panicked)
            .filter(unexpected)
    } else {
        panics.iter().find(unexpected)
    }
    .cloned()
}

/// What a panic said.
fn text_of(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_default()
}

/// A game as `OracleOptions` makes one for the oracle, with input for its
/// prompts.
fn game(options: OracleOptions, keys: &[u8]) -> Game {
    let mut window = HeadlessWindowPort::new();
    window.scripted_prompts = true;
    window.push_input(keys);
    let mut game = options.game_with_window(Box::new(window), None);
    game.init_windows();
    game.init_sound_display_windows();
    game
}

/// `input` as the player's options file and `NETHACKOPTIONS`: the bytes
/// before the first NUL are the variable, the rest the file. Input with a
/// quantifier on a quantifier or a group is skipped: glibc's `regcomp()`
/// needs memory exponential in them, in C too (UB-104).
/// C: options.c:initoptions()
pub fn options(input: &[u8]) {
    let quantifier = |byte: &u8| matches!(byte, b'+' | b'*' | b'?' | b'{');
    if input
        .windows(2)
        .any(|pair| matches!(pair[0], b'+' | b'*' | b'?' | b'}' | b')') && quantifier(&pair[1]))
    {
        return;
    }
    let (variable, file) = match input.iter().position(|&byte| byte == 0) {
        Some(end) => (&input[..end], &input[end + 1..]),
        None => (&[][..], input),
    };
    let options = OracleOptions {
        options: String::from_utf8_lossy(variable).into_owned(),
        options_file: Some(file.to_vec()),
        ..OracleOptions::default()
    };
    let _ = game(options, &[]);
}

/// Restores `input` as the player's saved game; true if it could.
/// C: restore.c:dorecover()
pub fn saved_game(input: &[u8]) -> bool {
    let options = OracleOptions {
        seed: 1,
        player_name: "fuzzer".to_owned(),
        role: "Val".to_owned(),
        ..OracleOptions::default()
    };
    // Answers "n" to keeping the save file of an explore-mode game.
    let mut game = game(options, b"n");
    let name = game.program.save_file_name(&game.hero_extras);
    game.program
        .playground
        .write(&name, input)
        .expect("a playground in memory takes any file");
    game.restore_saved_game()
}

/// Goes down to [`bones_level`], where `input` is the bones file, in wizard
/// mode so that the bones are always looked for. True if the level is made
/// from them.
/// C: bones.c:getbones()
pub fn bones(input: &[u8]) -> bool {
    let options = OracleOptions {
        seed: 1,
        role: "Val".to_owned(),
        wizard: true,
        ..OracleOptions::default()
    };
    // "y" to "Get bones?", then escapes for anything the bones bring up.
    let mut game = game(options, &[b'y', 0x1b, 0x1b, 0x1b, 0x1b]);
    let data_dir = Path::new(nethack_verification::REFERENCE_DAT_DIR);
    game.new_game(data_dir, true, Some(1))
        .expect("seed 1 makes a game");
    let level = bones_level(&game);
    let (name, _) = game.bones_file_name(level);
    game.program
        .playground
        .write(&name, input)
        .expect("a playground in memory takes any file");
    // As `go_to_new_level()` does up to `make_level()`, which looks for bones
    // first.
    game.save_level_and_free();
    game.hero.level = level;
    game.find_bones()
}

/// The first level below the first of the Dungeons of Doom that can have
/// bones.
fn bones_level(game: &Game) -> LevelAddress {
    (2..)
        .map(|level| LevelAddress { dungeon: 0, level })
        .find(|&level| !game.topology.no_bones_on_level(level))
        .expect("the Dungeons of Doom have levels for bones")
}

/// Runs `source` as a level script, with `nhlib.lua` loaded, on a new game's
/// first level, as `load_special()` runs one. Binary chunks are refused: C
/// loads them too, but only from the game's own data, and Lua does not check
/// them. So are scripts that use `selection.randline()`, which C has no limit
/// for.
/// C: sp_lev.c:load_special()
pub fn level_script(source: &[u8]) {
    if source.starts_with(b"\x1bLua") {
        return;
    }
    // `selection.randline()` can loop forever in C too (UB-102).
    if source.windows(8).any(|word| word == b"randline") {
        return;
    }
    let options = OracleOptions {
        seed: 1,
        role: "Val".to_owned(),
        ..OracleOptions::default()
    };
    let mut game = game(options, &[]);
    let data_dir = Path::new(nethack_verification::REFERENCE_DAT_DIR);
    game.new_game(data_dir, false, Some(1))
        .expect("seed 1 makes a game");
    game.des_coder();
    let mut engine = LuaEngine::new(&mut game).expect("Lua starts");
    engine
        .load_nethack_library(data_dir)
        .expect("nhlib.lua loads");
    let _ = engine.execute("fuzz", &String::from_utf8_lossy(source));
}

/// A saved game to start the `save` target's corpus from: a new game, saved
/// at once.
pub fn sample_saved_game() -> Vec<u8> {
    let options = OracleOptions {
        seed: 1,
        player_name: "fuzzer".to_owned(),
        role: "Val".to_owned(),
        ..OracleOptions::default()
    };
    let mut game = game(options, &[]);
    let data_dir = Path::new(nethack_verification::REFERENCE_DAT_DIR);
    game.new_game(data_dir, false, Some(1))
        .expect("seed 1 makes a game");
    assert!(game.save_game(), "a new game saves");
    let name = game.program.save_file_name(&game.hero_extras);
    game.program
        .playground
        .read(&name)
        .expect("the game was saved")
}

/// Bones to start the `bones` target's corpus from: those of a hero who
/// died on [`bones_level`] as soon as they got there.
pub fn sample_bones() -> Vec<u8> {
    let options = OracleOptions {
        seed: 1,
        role: "Val".to_owned(),
        wizard: true,
        ..OracleOptions::default()
    };
    let mut game = game(options, b"y");
    let data_dir = Path::new(nethack_verification::REFERENCE_DAT_DIR);
    game.new_game(data_dir, true, Some(1))
        .expect("seed 1 makes a game");
    let level = bones_level(&game);
    game.go_to_new_level(data_dir, level, Some(1))
        .expect("seed 1 makes level 2");
    game.hero_on_up_stairs();
    game.leave_bones(
        nethack_rs::end_of_game::Death::Died,
        nethack_rs::end_of_game::Killer::An("fuzzer"),
        None,
    );
    let (name, _) = game.bones_file_name(level);
    game.program
        .playground
        .read(&name)
        .expect("the bones were left")
}

// These tests call into Lua (C), which Miri cannot run.
#[cfg(all(test, not(miri)))]
mod tests {
    use super::*;

    #[test]
    fn the_samples_are_read_back() {
        assert!(saved_game(&sample_saved_game()));
        assert!(bones(&sample_bones()));
    }

    /// The inputs that the fuzz targets have failed on, kept in
    /// `fuzz/regressions/TARGET/`, now fail as C does, or not at all.
    #[test]
    fn earlier_failures_are_fixed() {
        let regressions = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/regressions");
        type Target = (&'static str, fn(&[u8]));
        let targets: [Target; 4] = [
            ("save", |input| {
                saved_game(input);
            }),
            ("bones", |input| {
                bones(input);
            }),
            ("lua", level_script),
            ("options", options),
        ];
        for (target, check) in targets {
            for entry in std::fs::read_dir(regressions.join(target)).expect("a directory") {
                let path = entry.expect("a file").path();
                let input = std::fs::read(&path).expect("readable");
                let failure = unexpected_failure(target == "lua", || check(&input));
                assert_eq!(failure, None, "{}", path.display());
            }
        }
    }

    /// A game that asks for more keys than its input has stops with the
    /// panic that the targets expect.
    #[test]
    fn running_out_of_keys_is_expected() {
        use nethack_rs::interface::window::WindowPort;
        let failure = std::panic::catch_unwind(|| HeadlessWindowPort::new().poll_key())
            .expect_err("the port has no keys");
        assert!(is_expected(&text_of(&*failure)), "{}", text_of(&*failure));
    }

    /// A level script that asks for what C's `panic()` refuses ends the game
    /// as in C, whatever the panic says.
    #[test]
    fn a_level_script_may_provoke_the_games_own_panic() {
        for script in [
            &b"des.monster({ class = '`' })"[..],
            b"des.object({ class = 'b' })",
        ] {
            let failure = unexpected_failure(true, || level_script(script));
            assert_eq!(failure, None);
        }
    }

    /// Cut short, a saved game fails as in C; bones are discarded.
    #[test]
    fn short_files_fail_cleanly() {
        let save = sample_saved_game();
        let failure = std::panic::catch_unwind(|| saved_game(&save[..save.len() / 2]))
            .expect_err("C's error() ends the game");
        assert_eq!(text_of(&*failure), EXPECTED_FAILURES[0]);
        let bones_file = sample_bones();
        assert!(!bones(&bones_file[..bones_file.len() / 2]));
    }
}

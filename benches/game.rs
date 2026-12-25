//! Criterion benchmarks of the port alone: level generation, turns and save
//! files (Phase 12, item 3). `just bench-compare` times the same work against
//! the C build.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::hint::black_box;
use std::path::Path;
use std::rc::Rc;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use nethack_rs::dungeon::LevelAddress;
use nethack_rs::game::Game;
use nethack_rs::interface::window::HeadlessWindowPort;
use nethack_rs::program::startup::StartupOptions;

const SEED: u64 = 1;

/// The pinned upstream `dat/` directory that `just reference` prepares.
fn data_dir() -> &'static Path {
    Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/reference/NetHack-5.0.1/dat"
    ))
}

/// A lawful male human Valkyrie named "bench", with the tutorial off, at a
/// fixed clock (2024-03-01 12:00 UTC): the replays' game, so that the timings
/// stay comparable with earlier ones.
fn options() -> StartupOptions {
    StartupOptions {
        seed: SEED,
        player_name: "bench".to_owned(),
        role: "Val".to_owned(),
        race: "Human".to_owned(),
        gender: "male".to_owned(),
        alignment: "lawful".to_owned(),
        birthday: 1_709_294_400,
        options: "!tutorial".to_owned(),
        data_directory: Some(data_dir().into()),
        ..StartupOptions::default()
    }
}

/// A new game, waiting for its first command, with `keys` to play.
fn new_game(keys: &[u8]) -> Game {
    new_game_with_input(keys).0
}

/// As [`new_game`], with what is left of its keys.
fn new_game_with_input(keys: &[u8]) -> (Game, Rc<RefCell<VecDeque<u8>>>) {
    let mut window = HeadlessWindowPort::new();
    window.push_input(keys);
    let input = window.input_queue();
    let mut game = options().game_with_window(Box::new(window), None);
    game.init_windows();
    game.init_sound_display_windows();
    game.new_game(data_dir(), false, Some(SEED))
        .expect("seed 1 makes a game");
    (game, input)
}

/// Every level of the dungeon but the first, in dungeon order.
fn other_levels(game: &Game) -> Vec<LevelAddress> {
    let first = game.hero.level;
    let mut levels = Vec::new();
    for (dungeon, d) in game.topology.dungeons.iter().enumerate() {
        for level in 1..=d.level_count {
            let address = LevelAddress {
                dungeon: dungeon as i16,
                level,
            };
            // The Planes' placeholder has no level file.
            let dummy = game
                .topology
                .is_special(address)
                .is_some_and(|l| l.definition.name == "dummy");
            if address != first && !dummy {
                levels.push(address);
            }
        }
    }
    levels
}

fn levels(c: &mut Criterion) {
    c.bench_function("new game", |b| b.iter(|| black_box(new_game(&[]))));
    c.bench_function("every level", |b| {
        b.iter_batched(
            || new_game(&[]),
            |mut game| {
                for level in other_levels(&game) {
                    game.go_to_new_level(data_dir(), level, Some(SEED))
                        .expect("seed 1 makes every level");
                }
                game
            },
            BatchSize::PerIteration,
        );
    });
}

/// The panic that ends a game whose keys are used up.
struct KeysUsed;

/// 50 searches of 20 turns each: monsters move, fight and come and go while
/// the hero waits.
fn turns(c: &mut Criterion) {
    let keys = b"20s".repeat(50);
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !info.payload().is::<KeysUsed>() {
            default_hook(info);
        }
    }));
    c.bench_function("1,000 turns", |b| {
        b.iter_batched(
            || {
                let (mut game, input) = new_game_with_input(&keys);
                game.move_loop_preamble(false);
                game.interface.input_hook = Some(Box::new(move |_: &mut Game| {
                    if input.borrow().is_empty() {
                        std::panic::panic_any(KeysUsed);
                    }
                }));
                game
            },
            |mut game| {
                let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    loop {
                        game.move_loop_core();
                    }
                }));
                let Err(payload) = ended;
                assert!(payload.is::<KeysUsed>(), "the game ends when its keys do");
                game
            },
            BatchSize::PerIteration,
        );
    });
}

fn save_files(c: &mut Criterion) {
    c.bench_function("save", |b| {
        b.iter_batched(
            || new_game(&[]),
            |mut game| {
                assert!(game.save_game(), "the game saves");
                game
            },
            BatchSize::PerIteration,
        );
    });
    let mut saved = new_game(&[]);
    assert!(saved.save_game(), "the game saves");
    let name = saved.program.save_file_name(&saved.hero_extras);
    let file = saved
        .program
        .playground
        .read(&name)
        .expect("the game was saved");
    c.bench_function("restore", |b| {
        b.iter_batched(
            || {
                let mut game =
                    options().game_with_window(Box::new(HeadlessWindowPort::new()), None);
                game.init_windows();
                game.init_sound_display_windows();
                game.program
                    .playground
                    .write(&name, &file)
                    .expect("a playground in memory takes any file");
                game
            },
            |mut game| {
                assert!(game.restore_saved_game(), "the game restores");
                game
            },
            BatchSize::PerIteration,
        );
    });
}

criterion_group!(benches, levels, turns, save_files);
criterion_main!(benches);

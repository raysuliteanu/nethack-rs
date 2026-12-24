//! `Level::generate_stairs` matches C `generate_stairs()` from the same state:
//! the same RNG draws and the same level afterwards.

use std::path::Path;

use nethack_data::rng::GameRng;
use nethack_oracle::{Oracle, assert_same_draws, assert_same_level, staticfn};
use nethack_rs::dungeon::LevelAddress;
use nethack_rs::dungeon::level::{Level, Room, RoomKind};
use nethack_rs::game::Game;
use nethack_verification::rng_trace;

/// Room layouts that exercise the room choice: ordinary rooms only, a
/// themed room, two rooms, and a single room that must take both stairs.
fn layouts() -> Vec<Level> {
    let mut ordinary = Level::default();
    ordinary.add_room(Room::ordinary(2, 7, 2, 7));
    ordinary.add_room(Room::ordinary(10, 15, 3, 8));
    ordinary.add_room(Room::ordinary(40, 52, 10, 14));

    let mut themed = ordinary.clone();
    themed.rooms[1].kind = RoomKind::Themed;

    // The two rooms of the unit tests this comparison replaced.
    let mut pair = Level::default();
    pair.add_room(Room::ordinary(2, 7, 2, 7));
    pair.add_room(Room::ordinary(10, 15, 3, 8));

    let mut single = Level::default();
    single.add_room(Room::ordinary(30, 33, 5, 6));

    vec![ordinary, themed, pair, single]
}

#[test]
fn generate_stairs_matches_c() {
    let mut oracle = Oracle::new();
    let mut game = Game::new(1, 1);
    game.init_dungeons(
        Path::new(nethack_verification::REFERENCE_DAT_DIR),
        false,
        "Arc",
    )
    .expect("initialize dungeons");
    let bottom = game.topology.dungeons[0].level_count;

    for (layout_index, layout) in layouts().into_iter().enumerate() {
        for dlevel in [1, 2, bottom] {
            for seed in 1..=50 {
                let address = LevelAddress {
                    dungeon: 0,
                    level: dlevel,
                };
                let context = format!("layout {layout_index}, level {dlevel}, seed {seed}");
                game.level = layout.clone();
                game.hero.level = address;
                oracle.load_game(&game);
                oracle.seed(seed, seed);
                // SAFETY: the C state was just loaded from `game`.
                let ((), c_draws) = oracle.call(|| unsafe { staticfn::generate_stairs() });

                let mut rust = layout.clone();
                let mut rng = GameRng::new(seed, seed);
                rng_trace::start(&mut rng);
                rust.generate_stairs(address, bottom, &mut rng)
                    .unwrap_or_else(|error| panic!("{context}: {error}"));

                assert_same_draws(&c_draws, &rng_trace::take(&mut rng), &context);
                assert_same_level(&oracle.level(&rust), &rust, &context);
            }
        }
    }
}

/// Stairs, then the hero on the up stairs, as a new level is entered. On
/// level 1 there are no up stairs, so C places the hero at a random spot.
#[test]
fn stairs_then_hero_placement_match_c() {
    let mut oracle = Oracle::new();
    let mut game = Game::new(1, 1);
    game.init_dungeons(
        Path::new(nethack_verification::REFERENCE_DAT_DIR),
        false,
        "Arc",
    )
    .expect("initialize dungeons");
    let bottom = game.topology.dungeons[0].level_count;

    for (layout_index, layout) in layouts().into_iter().enumerate() {
        for dlevel in [1, 2, bottom] {
            for seed in 1..=50 {
                let address = LevelAddress {
                    dungeon: 0,
                    level: dlevel,
                };
                let context = format!("layout {layout_index}, level {dlevel}, seed {seed}");
                game.level = layout.clone();
                game.hero.level = address;
                oracle.load_game(&game);
                oracle.seed(seed, seed);
                // SAFETY: the C state was just loaded from `game`.
                let ((), c_draws) = oracle.call(|| unsafe {
                    staticfn::generate_stairs();
                    nethack_oracle_sys::u_on_upstairs();
                });

                let mut rust = layout.clone();
                let mut rng = GameRng::new(seed, seed);
                rng_trace::start(&mut rng);
                rust.generate_stairs(address, bottom, &mut rng)
                    .unwrap_or_else(|error| panic!("{context}: {error}"));
                let hero = rust
                    .place_hero_upstairs(address, &mut rng)
                    .unwrap_or_else(|error| panic!("{context}: {error}"));

                assert_same_draws(&c_draws, &rng_trace::take(&mut rng), &context);
                assert_same_level(&oracle.level(&rust), &rust, &context);
                assert_eq!(oracle.hero().position, hero, "{context}: hero");
            }
        }
    }
}

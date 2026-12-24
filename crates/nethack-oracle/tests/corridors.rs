//! Corridor and door generation match C from the same rooms.

use std::path::Path;

use nethack_data::rng::GameRng;
use nethack_oracle::{Oracle, assert_same_draws, assert_same_level, staticfn};
use nethack_oracle_sys as c;
use nethack_rs::dungeon::LevelAddress;
use nethack_rs::dungeon::level::Level;
use nethack_rs::game::Game;
use nethack_verification::rng_trace;

/// A game on level 1 of the Dungeons of Doom, whose depth C reads for door
/// types.
fn level_one_game() -> Game {
    let mut game = Game::new(1, 1);
    game.init_dungeons(
        Path::new(nethack_verification::REFERENCE_DAT_DIR),
        false,
        "Arc",
    )
    .expect("initialize dungeons");
    game.hero.level = LevelAddress {
        dungeon: 0,
        level: 1,
    };
    game
}

/// Rooms as `create_room()` leaves them: walls, topology and `connected_room`.
fn rooms(bounds: &[(i16, i16, i16, i16)]) -> Level {
    let mut level = Level::default();
    for (index, &(lx, ly, hx, hy)) in bounds.iter().enumerate() {
        level.connected_room[index] = index;
        level.add_generated_room(lx, ly, hx, hy, true);
    }
    level.topologize();
    level
}

#[test]
fn join_matches_c() {
    let mut oracle = Oracle::new();
    let mut game = level_one_game();
    let layout = rooms(&[(2, 2, 7, 7), (20, 3, 25, 8)]);
    for seed in 1..=100 {
        for nxcor in [false, true] {
            let context = format!("seed {seed}, nxcor {nxcor}");
            game.level = layout.clone();
            oracle.load_game(&game);
            oracle.seed(seed, seed);
            // SAFETY: the C state was just loaded from `game`.
            let ((), c_draws) = oracle.call(|| unsafe { staticfn::join(0, 1, nxcor.into()) });

            let mut rust = layout.clone();
            let mut rng = GameRng::new(seed, seed);
            rng_trace::start(&mut rng);
            rust.join(0, 1, nxcor, &mut rng);

            assert_same_draws(&c_draws, &rng_trace::take(&mut rng), &context);
            assert_same_level(&oracle.level(&rust), &rust, &context);
        }
    }
}

#[test]
fn makecorridors_matches_c() {
    let mut oracle = Oracle::new();
    let mut game = level_one_game();
    let layout = rooms(&[(2, 2, 7, 7), (15, 3, 20, 8), (30, 3, 35, 8)]);
    for seed in 1..=100 {
        let context = format!("seed {seed}");
        game.level = layout.clone();
        oracle.load_game(&game);
        oracle.seed(seed, seed);
        // SAFETY: the C state was just loaded from `game`.
        let ((), c_draws) = oracle.call(|| unsafe { c::makecorridors() });

        let mut rust = layout.clone();
        let mut rng = GameRng::new(seed, seed);
        rng_trace::start(&mut rng);
        rust.make_corridors(&mut rng);

        assert_same_draws(&c_draws, &rng_trace::take(&mut rng), &context);
        assert_same_level(&oracle.level(&rust), &rust, &context);
    }
}

#[test]
fn makecorridors_matches_c_on_generated_rooms() {
    let mut oracle = Oracle::new();
    let mut game = level_one_game();
    for seed in 1..=200 {
        let context = format!("seed {seed}");
        // A different room layout for each seed; makecorridors() does not
        // read the free-rectangle list, which the oracle does not map.
        let mut layout = Level::default();
        layout
            .make_rooms(&mut GameRng::new(seed + 1000, 0))
            .expect("make rooms");
        game.level = layout.clone();
        oracle.load_game(&game);
        oracle.seed(seed, seed);
        // SAFETY: the C state was just loaded from `game`.
        let ((), c_draws) = oracle.call(|| unsafe { c::makecorridors() });

        let mut rust = layout;
        let mut rng = GameRng::new(seed, seed);
        rng_trace::start(&mut rng);
        rust.make_corridors(&mut rng);

        assert_same_draws(&c_draws, &rng_trace::take(&mut rng), &context);
        assert_same_level(&oracle.level(&rust), &rust, &context);
    }
}

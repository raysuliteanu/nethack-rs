//! `Game::next_ident` matches C `next_ident()`: the ids, the counter and the
//! draws, including when the counter wraps.

use nethack_oracle::{Oracle, assert_same_draws};
use nethack_oracle_sys as c;
use nethack_oracle_sys::globals as g;
use nethack_rs::game::Game;

#[test]
fn next_ident_matches_c() {
    let mut oracle = Oracle::new();
    let starts = [0, 1, 2, 1000, u32::MAX - 3, u32::MAX - 1, u32::MAX];
    for seed in 0..30 {
        for start in starts {
            let context = format!("seed {seed}, start {start}");
            let mut game = Game::new(seed, seed);
            game.action_context.next_id = start;
            game.rng.start_trace();
            oracle.seed(seed, seed);
            // SAFETY: the oracle owns the C globals.
            unsafe { (*(&raw mut g::svc)).context.ident = start };
            let (c_ids, c_draws) = oracle.call(|| {
                // SAFETY: next_ident() only uses the counter and the RNG.
                (0..8)
                    .map(|_| unsafe { c::next_ident() })
                    .collect::<Vec<_>>()
            });
            let rust_ids: Vec<u32> = (0..8).map(|_| game.next_ident()).collect();

            assert_eq!(c_ids, rust_ids, "{context}: ids");
            // SAFETY: as above.
            let c_counter = unsafe { (*(&raw const g::svc)).context.ident };
            assert_eq!(c_counter, game.action_context.next_id, "{context}: counter");
            assert_same_draws(&c_draws, &game.rng.take_trace(), &context);
        }
    }
}

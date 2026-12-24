//! Smoke test that libnh links and runs in-process: the C core RNG and
//! `GameRng` agree from the same seed.

use nethack_data::rng::GameRng;
use nethack_oracle_sys::{claim_process, init_isaac64, rn2};

#[test]
fn c_rn2_matches_game_rng() {
    claim_process();
    let seed = 1;
    let mut rust = GameRng::new(seed, seed);
    // SAFETY: this test has claimed the C engine, and `rn2` is one of the
    // streams init_isaac64() accepts.
    unsafe { init_isaac64(seed as _, Some(rn2)) };
    for bound in 1..=200 {
        // SAFETY: as above; every bound is positive.
        let c = unsafe { rn2(bound) };
        assert_eq!(c, rust.below(bound), "rn2({bound})");
    }
}

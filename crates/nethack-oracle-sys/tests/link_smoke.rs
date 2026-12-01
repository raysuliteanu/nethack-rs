//! Smoke test that libnh links and runs in-process: the C core RNG and
//! `GameRng` agree from the same seed.

use nethack_oracle_sys::{init_isaac64, rn2};
use nethack_rs::rng::GameRng;

#[test]
fn c_rn2_matches_game_rng() {
    let seed = 1;
    let mut rust = GameRng::new(seed, seed);
    // SAFETY: this test binary has a single test, so nothing else touches the
    // C RNG state, and `rn2` is one of the streams init_isaac64() accepts.
    unsafe { init_isaac64(seed as _, Some(rn2)) };
    for bound in 1..=200 {
        // SAFETY: as above; every bound is positive.
        let c = unsafe { rn2(bound) };
        let c = u32::try_from(c).expect("rn2 is never negative");
        let bound = u32::try_from(bound).expect("bounds are positive");
        assert_eq!(c, rust.rn2(bound), "rn2({bound})");
    }
}

//! `GameRng` matches C `rnd.c` (ISAAC64 seeded by `init_isaac64()`) for the
//! core and display streams.

use nethack_oracle::Oracle;
use nethack_oracle_sys as c;
use nethack_rs::rng::GameRng;

#[test]
fn core_and_display_streams_match_c() {
    let mut oracle = Oracle::new();
    // 0 and a seed whose bytes all differ exercise init_isaac64()'s
    // little-endian seed layout.
    let seeds = (0..50).chain([0x0102_0304_0506_0708, u64::MAX]);
    for seed in seeds {
        let display_seed = seed ^ 0x5555;
        oracle.seed(seed, display_seed);
        let mut rust = GameRng::new(seed, display_seed);
        for bound in (1..=1000).chain([i32::MAX]) {
            let rust_bound = u32::try_from(bound).expect("positive");
            // SAFETY: the oracle owns the C RNG; every bound is positive.
            let (c_rn2, c_rnd, c_display) =
                unsafe { (c::rn2(bound), c::rnd(bound), c::rn2_on_display_rng(bound)) };
            let context = format!("seed {seed:#x}, bound {bound}");
            assert_eq!(c_rn2 as u32, rust.rn2(rust_bound), "{context}: rn2");
            assert_eq!(c_rnd as u32, rust.rnd(rust_bound), "{context}: rnd");
            assert_eq!(
                c_display as u32,
                rust.rn2_on_display_rng(rust_bound),
                "{context}: display rn2"
            );
        }
    }
}

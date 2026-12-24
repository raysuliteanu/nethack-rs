//! `GameRng` matches C `rnd.c` (ISAAC64 seeded by `init_isaac64()`) for the
//! core and display streams.

use nethack_data::rng::{GameRng, RngStream};
use nethack_oracle::{Oracle, assert_same_draws};
use nethack_oracle_sys as c;
use nethack_verification::rng_trace;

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
        // Non-positive bounds too: the released C build does not reject
        // them (UB-004), and zero divides by zero, which only aarch64
        // survives.
        let zero: &[i32] = if cfg!(target_arch = "aarch64") {
            &[0]
        } else {
            &[]
        };
        let bounds = (1..=1000)
            .chain([i32::MAX, -1, -2, -1000, i32::MIN])
            .chain(zero.iter().copied());
        for bound in bounds {
            // SAFETY: the oracle owns the C RNG.
            let (c_rn2, c_rnd, c_display) =
                unsafe { (c::rn2(bound), c::rnd(bound), c::rn2_on_display_rng(bound)) };
            let context = format!("seed {seed:#x}, bound {bound}");
            assert_eq!(c_rn2, rust.below(bound), "{context}: rn2");
            assert_eq!(c_rnd, rust.roll(bound), "{context}: rnd");
            assert_eq!(
                c_display,
                rust.below_on_display_rng(bound),
                "{context}: display rn2"
            );
        }
    }
}

// C `set_random()` is `staticfn`; the oracle build exports it.
unsafe extern "C" {
    fn set_random(seed: std::ffi::c_ulong, rng: Option<unsafe extern "C" fn(i32) -> i32>);
}

/// Sets C `Luck` (`u.uluck + u.moreluck`) and `u.ulevel`.
fn set_hero(luck: i32, ulevel: i32) {
    // SAFETY: the oracle owns the C globals.
    unsafe {
        let u = &mut *(&raw mut nethack_oracle_sys::globals::u);
        u.uluck = luck.clamp(-10, 10) as i8;
        u.moreluck = (luck - luck.clamp(-10, 10)) as i8;
        u.ulevel = ulevel;
    }
}

#[test]
fn luck_and_exponential_rolls_match_c() {
    let mut oracle = Oracle::new();
    for seed in 0..20 {
        oracle.seed(seed, seed);
        let mut rust = GameRng::new(seed, seed);
        rng_trace::start(&mut rust);
        let (outputs, c_draws) = oracle.call(|| {
            let mut c_out = Vec::new();
            let mut rust_out = Vec::new();
            for luck in -13..=13 {
                set_hero(luck, 1);
                for bound in (1..=40).chain([100, 1000]) {
                    // SAFETY: the oracle owns the C RNG and globals.
                    c_out.push(unsafe { c::rnl(bound) });
                    rust_out.push(rust.luck_adjusted(bound, luck));
                }
            }
            for ulevel in [1, 5, 14, 15, 16, 20, 29, 30] {
                set_hero(0, ulevel);
                for bound in 1..=6 {
                    // SAFETY: as above.
                    c_out.push(unsafe { c::rne(bound) });
                    rust_out.push(rust.exponential(bound, ulevel));
                }
                for i in [-100, 0, 1, 7, 350, 1000, 2_000_000] {
                    // SAFETY: as above.
                    c_out.push(unsafe { c::rnz(i) });
                    rust_out.push(rust.rnz_distribution(i, ulevel));
                }
            }
            (c_out, rust_out)
        });
        let (c_out, rust_out) = outputs;
        let context = format!("seed {seed}");
        assert_eq!(c_out, rust_out, "{context}: results");
        assert_same_draws(&c_draws, &rng_trace::take(&mut rust), &context);
    }
}

#[test]
fn shuffle_and_display_rolls_match_c() {
    let mut oracle = Oracle::new();
    for seed in 0..20 {
        oracle.seed(seed, seed);
        let mut rust = GameRng::new(seed, seed);
        for count in 0..=20 {
            let mut c_array: Vec<i32> = (0..count).collect();
            let mut rust_array = c_array.clone();
            // SAFETY: the array has `count` elements.
            unsafe { c::shuffle_int_array(c_array.as_mut_ptr(), count) };
            rust.shuffle_int_array(&mut rust_array);
            assert_eq!(c_array, rust_array, "seed {seed}, count {count}");
        }
        for bound in 1..=100 {
            // SAFETY: the oracle owns the C RNG.
            let c_roll = unsafe { c::rnd_on_display_rng(bound) };
            assert_eq!(c_roll, rust.roll_on_display_rng(bound), "seed {seed}");
        }
    }
}

#[test]
fn set_random_reseeds_one_stream_like_c() {
    let mut oracle = Oracle::new();
    oracle.seed(1, 2);
    let mut rust = GameRng::new(1, 2);
    // SAFETY: the oracle owns the C RNG; both are valid streams.
    unsafe { set_random(77, Some(c::rn2_on_display_rng)) };
    rust.set_random(77, RngStream::Display);
    for bound in 1..=100 {
        // SAFETY: as above.
        let (core, display) = unsafe { (c::rn2(bound), c::rn2_on_display_rng(bound)) };
        assert_eq!(core, rust.below(bound), "core stream left alone");
        assert_eq!(
            display,
            rust.below_on_display_rng(bound),
            "display reseeded"
        );
    }
}

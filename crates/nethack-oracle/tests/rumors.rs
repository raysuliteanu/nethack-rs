//! Random-access data files (epitaphs, engravings) and random lines from
//! them.

use std::path::Path;

use nethack_oracle::{Oracle, assert_same_draws};
use nethack_oracle_sys as c;
use nethack_rs::game::Game;
use nethack_rs::rumors::{MD_PAD_RUMORS, rnd_access_file};

/// The Rust build of a file matches what the C build's `makedefs` wrote.
fn assert_same_file(name: &str) {
    let source =
        std::fs::read(Path::new(nethack_rs::REFERENCE_DAT_DIR).join(format!("{name}.txt")))
            .expect("source text");
    let built = std::fs::read(Path::new(c::DAT_DIR).join(name)).expect("C-built file");
    assert!(
        rnd_access_file(name, &source, MD_PAD_RUMORS) == built,
        "{name}: Rust and makedefs builds differ"
    );
}

#[test]
fn rnd_access_files_match_makedefs() {
    c::claim_process();
    assert_same_file("epitaph");
    assert_same_file("engrave");
}

#[test]
fn get_rnd_text_matches_c() {
    let mut oracle = Oracle::new();
    std::env::set_current_dir(c::DAT_DIR).expect("libnh dat directory");
    // SAFETY: the dlb library reads the nhdat archive in the dat directory.
    unsafe extern "C" {
        fn dlb_init() -> c::boolean;
    }
    assert!(unsafe { dlb_init() } != 0, "dlb_init");
    let mut rust = Game::new(0, 0);
    for seed in 1..=200 {
        for name in [c"epitaph", c"engrave"] {
            let context = format!("{} seed {seed}", name.to_string_lossy());
            oracle.seed(seed, seed);
            let mut buf = [0 as std::ffi::c_char; 256];
            let ((), c_draws) = oracle.call(|| unsafe {
                c::get_rnd_text(
                    name.as_ptr(),
                    buf.as_mut_ptr(),
                    Some(c::rn2),
                    MD_PAD_RUMORS as _,
                );
            });
            // SAFETY: get_rnd_text() NUL-terminates its buffer.
            let c_text = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }
                .to_string_lossy()
                .into_owned();
            rust.rng = nethack_rs::rng::GameRng::new(seed, seed);
            rust.rng.start_trace();
            let text = rust.get_rnd_text(name.to_str().expect("ascii"), MD_PAD_RUMORS);
            assert_same_draws(&c_draws, &rust.rng.take_trace(), &context);
            assert_eq!(c_text, text, "{context}");
        }
    }
}

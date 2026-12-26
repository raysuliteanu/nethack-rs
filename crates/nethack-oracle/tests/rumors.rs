//! Random-access data files (epitaphs, engravings) and random lines from
//! them.

use std::path::Path;

use nethack_oracle::{Oracle, assert_same_draws};
use nethack_oracle_sys as c;
use nethack_rs::game::Game;
use nethack_rs::rumors::{MD_PAD_RUMORS, random_access_file, rumors_file};
use nethack_verification::rng_trace;

/// The Rust build of a file matches what the C build's `makedefs` wrote.
fn assert_same_file(name: &str) {
    let source = std::fs::read(
        Path::new(nethack_verification::REFERENCE_DAT_DIR).join(format!("{name}.txt")),
    )
    .expect("source text");
    let built = std::fs::read(Path::new(c::DAT_DIR).join(name)).expect("C-built file");
    assert!(
        random_access_file(name, &source, MD_PAD_RUMORS) == built,
        "{name}: Rust and makedefs builds differ"
    );
}

#[test]
fn rnd_access_files_match_makedefs() {
    c::claim_process();
    assert_same_file("epitaph");
    assert_same_file("engrave");
    let dat = Path::new(nethack_verification::REFERENCE_DAT_DIR);
    let tru = std::fs::read(dat.join("rumors.tru")).expect("true rumors");
    let fal = std::fs::read(dat.join("rumors.fal")).expect("false rumors");
    let built = std::fs::read(Path::new(c::DAT_DIR).join("rumors")).expect("C-built rumors");
    assert!(
        rumors_file(&tru, &fal) == built,
        "rumors: Rust and makedefs builds differ"
    );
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
    rust.program.data_dir = nethack_verification::REFERENCE_DAT_DIR.into();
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
            rust.rng = nethack_data::rng::GameRng::new(seed, seed);
            rng_trace::start(&mut rust.rng);
            let text = rust
                .program
                .random_text_line(
                    &mut rust.rng,
                    name.to_str().expect("ascii"),
                    MD_PAD_RUMORS,
                    false,
                )
                .expect("the reference data has the file");
            assert_same_draws(&c_draws, &rng_trace::take(&mut rust.rng), &context);
            assert_eq!(c_text, text, "{context}");
        }
    }
}

#[test]
fn random_engraving_matches_c() {
    let mut oracle = Oracle::new();
    std::env::set_current_dir(c::DAT_DIR).expect("libnh dat directory");
    unsafe extern "C" {
        fn dlb_init() -> c::boolean;
    }
    // SAFETY: the dlb library reads the nhdat archive in the dat directory.
    assert!(unsafe { dlb_init() } != 0, "dlb_init");
    // SAFETY: as in level creation, which is when graffiti is made.
    unsafe { (*(&raw mut nethack_oracle_sys::globals::gi)).in_mklev = 1 };
    let mut rust = Game::new(0, 0);
    rust.program.data_dir = nethack_verification::REFERENCE_DAT_DIR.into();
    rust.level_generation.making_level = true;
    for seed in 1..=300 {
        let context = format!("seed {seed}");
        oracle.seed(seed, seed);
        let mut buf = [0 as std::ffi::c_char; 256];
        let mut pristine = [0 as std::ffi::c_char; 256];
        let ((), c_draws) = oracle.call(|| unsafe {
            c::random_engraving(buf.as_mut_ptr(), pristine.as_mut_ptr());
        });
        // SAFETY: both buffers are NUL-terminated.
        let text = |b: &[std::ffi::c_char]| {
            unsafe { std::ffi::CStr::from_ptr(b.as_ptr()) }
                .to_string_lossy()
                .into_owned()
        };
        rust.rng = nethack_data::rng::GameRng::new(seed, seed);
        rng_trace::start(&mut rust.rng);
        let (worn, pure) = rust.random_engraving();
        assert_same_draws(&c_draws, &rng_trace::take(&mut rust.rng), &context);
        assert_eq!((text(&buf), text(&pristine)), (worn, pure), "{context}");
    }
}

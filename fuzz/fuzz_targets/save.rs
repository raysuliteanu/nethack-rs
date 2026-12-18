//! A saved game, restored.
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    nethack_rs::fuzzing::run(false, || {
        nethack_rs::fuzzing::saved_game(data);
    });
});

//! A saved game, restored.
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    nethack_fuzzing::run(false, || {
        nethack_fuzzing::saved_game(data);
    });
});

//! A bones file, found on a new level.
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    nethack_rs::fuzzing::run(false, || {
        nethack_rs::fuzzing::bones(data);
    });
});

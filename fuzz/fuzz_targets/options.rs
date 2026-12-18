//! The options file and `NETHACKOPTIONS`.
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    nethack_rs::fuzzing::run(false, || nethack_rs::fuzzing::options(data));
});

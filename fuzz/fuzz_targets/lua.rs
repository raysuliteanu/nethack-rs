//! A hostile level script, run through the game's Lua API.
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    nethack_rs::fuzzing::run(true, || nethack_rs::fuzzing::level_script(data));
});

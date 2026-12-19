//! A hostile level script, run through the game's Lua API.
#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    nethack_fuzzing::run(true, || nethack_fuzzing::level_script(data));
});

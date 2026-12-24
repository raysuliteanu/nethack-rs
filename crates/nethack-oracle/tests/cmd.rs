//! The default key bindings: the key C shows for each command.

use std::ffi::CStr;

use nethack_data::tables::EXTCMDLIST;
use nethack_oracle::Oracle;
use nethack_oracle_sys as c;
use nethack_verification::oracle_startup::OracleOptions;

#[test]
fn every_command_has_c_key() {
    let _oracle = Oracle::new();
    let game = OracleOptions::default().game();
    for extcmd in &EXTCMDLIST {
        let name = std::ffi::CString::new(extcmd.name).expect("no NUL in names");
        // SAFETY: the oracle owns the C globals; C returns a static buffer.
        let c_key = unsafe { CStr::from_ptr(c::cmd_from_ecname(name.as_ptr())) }
            .to_str()
            .expect("ASCII keys")
            .to_owned();
        assert_eq!(
            game.options.command_by_name(extcmd.name),
            c_key,
            "{}",
            extcmd.name
        );
    }
    // The bindings are really there: movement keys, a control key, a meta
    // key, and a command with no key.
    for (name, key) in [
        ("movewest", "h"),
        ("runnorth", "K"),
        ("rushsouth", "^J"),
        ("up", "<"),
        ("kick", "^D"),
        ("pray", "M-p"),
        ("quaff", "q"),
    ] {
        assert_eq!(game.options.command_by_name(name), key, "{name}");
    }
    // A name that is no command has no key.
    assert_eq!(game.options.command_by_name("no such command"), "");
}

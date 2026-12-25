// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from unixmain.c, unixunix.c, ioctl.c,
// unixtty.c, end.c, hackperm.c and cmd.c. The Git history records each change
// and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Kenneth Lorber, Kensington, Maryland, 2015.
// Copyright (c) Michael Allison, 2006.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Alex Smith, 2026.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! What the game asks of Unix: who the user is, and what they may do; shells
//! and suspending.
//! C: unixmain.c
//! C: unixunix.c
//! C: ioctl.c
//! C: unixtty.c

use std::ffi::{CStr, CString};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::command::CommandResult;
use crate::game::{Game, HeroExtras, Options};
use crate::options::environment_variable;

/// The terminal is a Linux virtual console, which draws the game's lines with
/// another character set.
/// C: linux_flag_console
static LINUX_CONSOLE: AtomicBool = AtomicBool::new(false);

/// Notes whether the terminal is a Linux virtual console.
/// C: unixtty.c:check_linux_console()
pub(super) fn check_linux_console() {
    #[cfg(target_os = "linux")]
    {
        /// C: VT_GETMODE
        const VIRTUAL_TERMINAL_MODE: libc::c_ulong = 0x5601;
        // C's struct vt_mode: two chars and three shorts.
        let mut mode = [0u8; 8];
        // SAFETY: the call fills at most `mode`, which is as big as C's struct.
        let is_console = unsafe {
            libc::isatty(0) != 0 && libc::ioctl(0, VIRTUAL_TERMINAL_MODE, mode.as_mut_ptr()) >= 0
        };
        LINUX_CONSOLE.store(is_console, Ordering::Relaxed);
    }
}

/// Gives a Linux console its usual character set back.
/// C: unixtty.c:linux_mapon()
fn linux_console_map_on() {
    if LINUX_CONSOLE.load(Ordering::Relaxed) {
        // SAFETY: writes three bytes that live as long as the program.
        unsafe { libc::write(1, b"\x1b(B".as_ptr().cast(), 3) };
    }
}

/// Gives a Linux console the character set that the game draws with.
/// C: unixtty.c:linux_mapoff()
fn linux_console_map_off() {
    if LINUX_CONSOLE.load(Ordering::Relaxed) {
        // SAFETY: as in `linux_console_map_on()`.
        unsafe { libc::write(1, b"\x1b(U".as_ptr().cast(), 3) };
    }
}

extern "C" fn linux_console_map_on_at_exit() {
    linux_console_map_on();
}

impl Options {
    /// Sets a Linux console up for the game: its character set, and colors
    /// if it has them.
    /// C: unixtty.c:init_linux_cons()
    pub(super) fn start_linux_console(&mut self, has_colors: bool) {
        if LINUX_CONSOLE.load(Ordering::Relaxed) {
            // SAFETY: registers a function that only writes to the terminal.
            unsafe { libc::atexit(linux_console_map_on_at_exit) };
            linux_console_map_off();
            if has_colors {
                self.instance_flags.wc_color = true;
            }
        }
    }
}

/// What C's `perror()` and `strerror()` say of `error`: its text, without the
/// number that Rust's own text of it adds.
pub fn error_text(error: &std::io::Error) -> String {
    let text = error.to_string();
    match error.raw_os_error() {
        Some(code) => text
            .strip_suffix(&format!(" (os error {code})"))
            .unwrap_or(&text)
            .to_owned(),
        None => text,
    }
}

/// The text at `text`, or `None` for a null pointer.
///
/// # Safety
///
/// `text` is null or a C string that lives while this function runs.
unsafe fn text_at(text: *const libc::c_char) -> Option<String> {
    // SAFETY: the caller promises that.
    (!text.is_null()).then(|| {
        unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned()
    })
}

/// The name that the user logged in with, if there is a terminal.
fn login_name() -> Option<String> {
    // SAFETY: getlogin() gives a string that stays until the next call.
    unsafe { text_at(libc::getlogin()) }
}

/// The account's name for `user`, if it is the one the program runs as.
fn own_account(user: &str) -> Option<String> {
    let user = CString::new(user).ok()?;
    // SAFETY: getpwnam() gives null or an entry that stays until the next
    // call, and nothing else here runs in between.
    unsafe {
        let entry = libc::getpwnam(user.as_ptr()).as_ref()?;
        (entry.pw_uid == libc::getuid()).then(|| text_at(entry.pw_name))?
    }
}

/// The name of the user's account.
/// C: unixmain.c:get_unix_pw()
/// C: unixmain.c:get_login_name()
fn account_name() -> Option<String> {
    login_name()
        .and_then(|name| own_account(&name))
        .or_else(|| own_account(&environment_variable("USER")?))
        .or_else(|| {
            // SAFETY: as in `own_account()`.
            unsafe { text_at(libc::getpwuid(libc::getuid()).as_ref()?.pw_name) }
        })
}

/// The name of the account that the program runs as.
pub(super) fn real_account_name() -> Option<String> {
    // SAFETY: as in `own_account()`.
    unsafe { text_at(libc::getpwuid(libc::getuid()).as_ref()?.pw_name) }
}

/// `text` as a list with commas and "or".
/// C: end.c:build_english_list()
/// C: end.c:bel_copy1()
/// C: end.c:wordcount()
pub(super) fn alternatives(text: &str) -> String {
    let words: Vec<&str> = text.split_ascii_whitespace().collect();
    match words[..] {
        [] => String::new(),
        [one] => one.to_owned(),
        [first, second] => format!("{first} or {second}"),
        [ref others @ .., last] => format!("{}, or {last}", others.join(", ")),
    }
}

/// Has `command` run as the user, without what the game may do that the user may
/// not.
/// C: hackperm.c:nh_surrender_privs()
pub(crate) fn give_up_privileges(command: &mut std::process::Command) {
    use std::os::unix::process::CommandExt as _;
    // SAFETY: only async-signal-safe calls run between fork and exec.
    unsafe {
        command.pre_exec(|| {
            // As C's child exits without running it, the port runs nothing
            // if the rights cannot be given up.
            if libc::setgid(libc::getgid()) != 0 || libc::setuid(libc::getuid()) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

/// Gives the program's rights up for good.
/// C: unixmain.c:chdirx()
/// C: hackperm.c:nh_surrender_privs()
pub(super) fn give_up_own_privileges() {
    // SAFETY: plain system calls. The group goes first, while the user may.
    let given_up =
        unsafe { libc::setgid(libc::getgid()) == 0 && libc::setuid(libc::getuid()) == 0 };
    if !given_up {
        crate::end_of_game::game_panic("chdirx: unable to give up permissions");
    }
}

/// Whether the player, not just the program, may read `path`.
pub(crate) fn is_readable_by_player(path: &str) -> bool {
    let Ok(path) = std::ffi::CString::new(path) else {
        return false;
    };
    // SAFETY: the path ends with a NUL.
    unsafe { libc::access(path.as_ptr(), libc::R_OK) == 0 }
}

/// Runs `action` with the rights of the player, not those that the program has
/// from being installed setuid or setgid.
pub(super) fn with_player_rights<T>(action: impl FnOnce() -> T) -> T {
    /// Gives the program its rights back, even after a panic.
    struct Rights(libc::uid_t, libc::gid_t);
    impl Drop for Rights {
        fn drop(&mut self) {
            // SAFETY: plain system calls. The user comes first, who may be needed
            // to set the group.
            let restored = unsafe { libc::seteuid(self.0) == 0 && libc::setegid(self.1) == 0 };
            assert!(
                restored,
                "a process may always set its effective ids back to its saved ones"
            );
        }
    }
    // SAFETY: plain system calls.
    let (rights, dropped) = unsafe {
        let rights = Rights(libc::geteuid(), libc::getegid());
        let dropped = libc::setegid(libc::getgid()) == 0 && libc::seteuid(libc::getuid()) == 0;
        (rights, dropped)
    };
    assert!(
        dropped,
        "a process may always set its effective ids to its real ones"
    );
    let result = action();
    drop(rights);
    result
}

impl Game {
    /// Tells the player that the mode of play is not the one they asked for.
    /// C: unixmain.c:wd_message()
    pub(super) fn announce_play_mode(&mut self) {
        if self.options.instance_flags.wiz_error_flag {
            let wizards = self.options.system.wizards.clone().unwrap_or_default();
            if wizards.is_empty() {
                self.you("cannot access debug (wizard) mode.");
            } else {
                let s = if wizards.contains(' ') { "s" } else { "" };
                let names = alternatives(&wizards);
                self.print_message(&format!(
                    "Only user{s} {names} may access debug (wizard) mode."
                ));
            }
            self.flags.debug = false;
            self.options.wizard_mode = false;
            if !self.options.instance_flags.explore_error_flag {
                self.print_message("Entering explore/discovery mode instead.");
            }
        } else if self.options.instance_flags.explore_error_flag {
            self.you("cannot access explore mode.");
            self.flags.explore = false;
            self.options.instance_flags.deferred_x = false;
        } else if self.flags.explore {
            self.you("are in non-scoring explore/discovery mode.");
        }
    }

    /// The `#shell` command.
    /// C: cmd.c:dosh_core()
    /// C: unixunix.c:dosh()
    pub(crate) fn shell_command(&mut self) -> CommandResult {
        if !self.options.is_user_in(
            &self.hero_extras,
            self.options.system.shell_users.as_deref(),
        ) {
            self.message_no_repeat("Unavailable command '!'.");
            return CommandResult::OK;
        }
        let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
        let failure = "sh: cannot execute.";
        self.run_child(std::process::Command::new(shell), false, failure);
        CommandResult::OK
    }

    /// Runs `command` with the player's rights in their home directory, with
    /// the screen put away, and waits for it, saying `failure` if it could not
    /// start. With `wait`, the player sees what it printed before the game
    /// comes back.
    /// C: unixunix.c:child()
    pub(super) fn run_child(
        &mut self,
        mut command: std::process::Command,
        wait: bool,
        failure: &str,
    ) {
        self.window.suspend();
        linux_console_map_on();
        if let Some(home) = std::env::var_os("HOME") {
            command.current_dir(home);
        }
        // While the child runs, its signals are not for the game.
        let signals = [libc::SIGINT, libc::SIGQUIT].map(|signal| {
            // SAFETY: ignoring a signal runs no code of ours.
            let old = unsafe { libc::signal(signal, libc::SIG_IGN) };
            (signal, old)
        });
        give_up_privileges(&mut command);
        // SAFETY: only async-signal-safe calls run between fork and exec. They
        // have the child get its signals again.
        unsafe {
            use std::os::unix::process::CommandExt as _;
            command.pre_exec(|| {
                libc::signal(libc::SIGINT, libc::SIG_DFL);
                libc::signal(libc::SIGQUIT, libc::SIG_DFL);
                Ok(())
            });
        }
        let result = command.status();
        for (signal, old) in signals {
            // SAFETY: this puts back what was there.
            unsafe { libc::signal(signal, old) };
        }
        linux_console_map_off();
        if result.is_err() && !failure.is_empty() {
            self.window.raw_print(failure);
        }
        if wait {
            self.window.raw_print("");
            self.window.wait_synch();
        }
        self.window.resume();
        self.redraw_for_port();
    }

    /// The `#suspend` command.
    /// C: cmd.c:dosuspend_core()
    /// C: ioctl.c:dosuspend()
    pub(crate) fn suspend_command(&mut self) -> CommandResult {
        if !self.window.can_suspend() {
            self.message_no_repeat("'#suspend' command not available.");
            return CommandResult::OK;
        }
        if !self.options.is_user_in(
            &self.hero_extras,
            self.options.system.shell_users.as_deref(),
        ) {
            self.message_no_repeat("Suspend command not available.");
            return CommandResult::OK;
        }
        // SAFETY: neither handler runs code of ours.
        if unsafe { libc::signal(libc::SIGTSTP, libc::SIG_IGN) } == libc::SIG_DFL {
            self.window.suspend();
            linux_console_map_on();
            // SAFETY: stops this process group, as C does, until the shell
            // continues it.
            unsafe {
                libc::signal(libc::SIGTSTP, libc::SIG_DFL);
                libc::kill(0, libc::SIGTSTP);
            }
            linux_console_map_off();
            self.window.resume();
        } else {
            self.print_message("I don't think your shell has job control.");
        }
        CommandResult::OK
    }
}

impl Options {
    /// Whether `users`, names with spaces between or "*", has the user.
    /// C: unixmain.c:check_user_string()
    fn is_user_in(&self, hero_extras: &HeroExtras, users: Option<&str>) -> bool {
        let Some(users) = users.filter(|users| !users.is_empty()) else {
            return false;
        };
        if users.starts_with('*') {
            return true;
        }
        let name = if self.system.checks_player_name {
            Some(hero_extras.player_name.clone())
        } else {
            account_name()
        };
        name.is_some_and(|name| {
            let mut names = users.split_ascii_whitespace();
            !name.is_empty() && names.any(|user| user == name)
        })
    }

    /// C: unixmain.c:authorize_wizard_mode()
    pub(crate) fn may_use_wizard_mode(&mut self, hero_extras: &HeroExtras) -> bool {
        let allowed = self.is_user_in(hero_extras, self.system.wizards.as_deref());
        self.instance_flags.wiz_error_flag |= !allowed;
        allowed
    }

    /// C: unixmain.c:authorize_explore_mode()
    pub(crate) fn may_use_explore_mode(&mut self, hero_extras: &HeroExtras) -> bool {
        let allowed = self.is_user_in(hero_extras, self.system.explorers.as_deref());
        self.instance_flags.explore_error_flag |= !allowed;
        allowed
    }
}

impl HeroExtras {
    /// Names the hero after the user, unless they have a name. True if that
    /// name has a hyphen, which then does not start a role.
    /// C: unixmain.c:whoami()
    pub(super) fn name_after_user(&mut self) -> bool {
        if !self.player_name.is_empty() {
            return false;
        }
        let name = ["USER", "LOGNAME"]
            .into_iter()
            .filter_map(environment_variable)
            .find(|name| !name.is_empty())
            .or_else(login_name);
        let Some(name) = name.filter(|name| !name.is_empty()) else {
            return false;
        };
        let end = name.floor_char_boundary(crate::options::PLAYER_NAME_SIZE - 1);
        self.player_name = name[..end].to_owned();
        self.player_name.contains('-')
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As C's `perror()`: the system's text alone.
    #[test]
    fn error_texts_have_no_number() {
        let error = std::io::Error::from_raw_os_error(libc::ENOENT);
        assert_eq!(error_text(&error), "No such file or directory");
    }

    #[test]
    fn users_are_listed_with_or() {
        assert_eq!(alternatives("ann"), "ann");
        assert_eq!(alternatives(" ann  bob "), "ann or bob");
        assert_eq!(alternatives("ann bob cal"), "ann, bob, or cal");
    }

    #[test]
    fn only_listed_users_may_use_wizard_mode() {
        let mut game = Game::new(1, 1);
        game.options.system.checks_player_name = true;
        game.hero_extras.player_name = "bob".to_owned();
        assert!(!game.options.may_use_wizard_mode(&game.hero_extras));
        game.options.system.wizards = Some("ann bobby".to_owned());
        assert!(!game.options.may_use_wizard_mode(&game.hero_extras));
        game.options.system.wizards = Some("ann bob".to_owned());
        assert!(game.options.may_use_wizard_mode(&game.hero_extras));
        game.options.system.wizards = Some("*".to_owned());
        assert!(game.options.may_use_wizard_mode(&game.hero_extras));
    }
}

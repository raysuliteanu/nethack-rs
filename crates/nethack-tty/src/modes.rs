// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from unixtty.c, ioctl.c, wintty.c, cmd.c and
// unixmain.c. The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Michael Allison, 2006.
// Copyright (c) Kenneth Lorber, Kensington, Maryland, 2015.
// Copyright (c) David Cohrs, 1991
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2011.
// NetHack may be freely redistributed.  See license for details.

//! The modes of the terminal, its size, and the signals that come from it.
//! C: unixtty.c
//! C: ioctl.c

use std::sync::atomic::{AtomicBool, Ordering};

/// Set by signal handlers: the window changed its size; the player pressed
/// `^C`; the terminal is gone.
static RESIZED: AtomicBool = AtomicBool::new(false);
static INTERRUPTED: AtomicBool = AtomicBool::new(false);
static HUNG_UP: AtomicBool = AtomicBool::new(false);

/// C: wintty.c:winch_handler()
extern "C" fn note_resize(_signal: libc::c_int) {
    RESIZED.store(true, Ordering::Relaxed);
}

extern "C" fn note_interrupt(_signal: libc::c_int) {
    INTERRUPTED.store(true, Ordering::Relaxed);
}

/// C: cmd.c:hangup()
extern "C" fn note_hangup(_signal: libc::c_int) {
    HUNG_UP.store(true, Ordering::Relaxed);
}

/// Whether the window has changed its size since this was last asked.
pub(super) fn take_resize() -> bool {
    RESIZED.swap(false, Ordering::Relaxed)
}

/// Whether the player has pressed `^C` and nobody has dealt with it.
pub(super) fn is_interrupted() -> bool {
    INTERRUPTED.load(Ordering::Relaxed)
}

/// As [`is_interrupted`], and it is dealt with now.
pub(super) fn take_interrupt() -> bool {
    INTERRUPTED.swap(false, Ordering::Relaxed)
}

/// The interrupt is still to be dealt with.
pub(super) fn note_interrupt_again() {
    INTERRUPTED.store(true, Ordering::Relaxed);
}

/// Whether the terminal is gone, so that there will be no more input.
pub(super) fn is_hung_up() -> bool {
    HUNG_UP.load(Ordering::Relaxed)
}

/// The input has ended.
pub(super) fn set_hung_up() {
    HUNG_UP.store(true, Ordering::Relaxed);
}

/// Has the signals noted, so that a read that waits for a key ends when one
/// comes. Whether to act on them is up to the port.
/// C: unixmain.c:sethanguphandler()
pub(super) fn catch_signals() {
    let handlers = [
        (libc::SIGWINCH, note_resize as extern "C" fn(libc::c_int)),
        (libc::SIGINT, note_interrupt),
        (libc::SIGHUP, note_hangup),
        (libc::SIGXCPU, note_hangup),
        (libc::SIGTERM, note_hangup),
    ];
    for (signal, handler) in handlers {
        // SAFETY: the handlers only store to atomics, and the zeroed struct is
        // a valid one without flags.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = handler as *const () as libc::sighandler_t;
            libc::sigaction(signal, &action, std::ptr::null_mut());
        }
    }
}

/// The modes that the terminal had, and those for the game.
#[derive(Clone, Copy)]
pub(super) struct Modes {
    original: libc::termios,
    /// The keys that erase a character and a line.
    /// C: erase_char, kill_char
    pub(crate) erase: u8,
    pub(crate) kill: u8,
}

impl Modes {
    /// Notes the terminal's modes.
    /// C: unixtty.c:gettty()
    /// C: ioctl.c:getioctls()
    pub(super) fn current() -> Self {
        // SAFETY: the call fills the struct in, or leaves it zeroed, which is
        // valid too.
        let original = unsafe {
            let mut modes: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(libc::STDIN_FILENO, &mut modes) < 0 {
                let error = std::io::Error::last_os_error();
                eprintln!(
                    "NetHack (gettty): {}",
                    nethack_rs::program::unix::error_text(&error)
                );
            }
            modes
        };
        // SAFETY: reads the struct that the call above filled in.
        super::capabilities::set_output_speed(unsafe { libc::cfgetospeed(&original) });
        Self {
            erase: original.c_cc[libc::VERASE],
            kill: original.c_cc[libc::VKILL],
            original,
        }
    }

    /// Has each key come at once and unseen, with `^C` for interrupts and no key
    /// to suspend the program.
    /// C: unixtty.c:setftty()
    /// C: unixtty.c:setctty()
    /// C: unixtty.c:introff()
    /// C: unixtty.c:intron()
    pub(super) fn start(&self) {
        let mut modes = self.original;
        modes.c_lflag &= !(libc::ECHO | libc::ICANON);
        modes.c_cc[libc::VMIN] = 1;
        modes.c_cc[libc::VTIME] = 0;
        let disabled = libc::_POSIX_VDISABLE;
        modes.c_cc[libc::VSUSP] = disabled;
        #[cfg(any(target_os = "macos", target_os = "freebsd"))]
        {
            modes.c_cc[libc::VDSUSP] = disabled;
        }
        if modes.c_cflag & libc::CSIZE != libc::CS7 {
            modes.c_iflag &= !libc::ISTRIP;
        }
        if modes.c_cc[libc::VINTR] != disabled {
            modes.c_cc[libc::VINTR] = 0x03;
        }
        set(&modes, "setctty");
    }

    /// Gives the terminal back as it was.
    /// C: unixtty.c:settty()
    /// C: ioctl.c:setioctls()
    pub(super) fn restore(&self) {
        set(&self.original, "settty");
    }
}

fn set(modes: &libc::termios, what: &str) {
    // SAFETY: the struct is a whole one.
    if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSADRAIN, modes) } < 0 {
        let error = std::io::Error::last_os_error();
        eprintln!(
            "NetHack ({what}): {}",
            nethack_rs::program::unix::error_text(&error)
        );
    }
}

/// The columns and rows of the window, as far as the system knows them.
/// C: ioctl.c:getwindowsz()
pub(super) fn window_size() -> (Option<i32>, Option<i32>) {
    // SAFETY: the call fills the struct in, or leaves it zeroed.
    let size = unsafe {
        let mut size: libc::winsize = std::mem::zeroed();
        libc::ioctl(libc::STDIN_FILENO, libc::TIOCGWINSZ, &mut size);
        size
    };
    let known = |length: u16| (length != 0).then_some(i32::from(length));
    (known(size.ws_col), known(size.ws_row))
}

/// The input has ended.
#[derive(Debug)]
pub(super) struct EndOfInput;

/// The next byte of the input: `None` if a signal came instead.
pub(super) fn read_byte() -> Result<Option<u8>, EndOfInput> {
    let mut byte = 0u8;
    // SAFETY: the buffer is one byte.
    let count = unsafe { libc::read(libc::STDIN_FILENO, (&raw mut byte).cast(), 1) };
    match count {
        1 => Ok(Some(byte)),
        -1 if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted => Ok(None),
        _ => Err(EndOfInput),
    }
}

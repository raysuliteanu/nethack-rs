//! Messages (`pline.c`): a message is shown in the message window after
//! the map and status lines are brought up to date. Callers format the
//! text with `format!`, where C passes a `printf` format and arguments; the
//! variants that add a prefix (`You()`, `There()`, ...) add it to the
//! formatted text, which gives the same message.
//!
//! The `MSGTYPE` option's patterns are not ported (no option sets them),
//! so `msgtype_type()` only tells `Norep()` from other messages.

use crate::game::Game;
use crate::window::TextAttribute;

/// C `BUFSZ`.
pub const BUFSZ: usize = 256;

/// C `DUMPLOG_MSG_COUNT`: how many messages the dumplog keeps.
pub const DUMPLOG_MSG_COUNT: usize = 50;

/// C `pline_flags` bits (`hack.h`).
pub const PLINE_NOREPEAT: u32 = 1;
pub const OVERRIDE_MSGTYPE: u32 = 2;
pub const SUPPRESS_HISTORY: u32 = 4;
pub const URGENT_MESSAGE: u32 = 8;
pub const PLINE_VERBALIZE: u32 = 16;
pub const NO_CURS_ON_U: u32 = 64;

/// C `MSGTYP_*`.
const MSGTYP_NORMAL: i32 = 0;
const MSGTYP_NOREP: i32 = 1;
const MSGTYP_NOSHOW: i32 = 2;
const MSGTYP_STOP: i32 = 3;

/// C `PLNMSG_UNKNOWN`: no particular message was the last one.
pub const PLNMSG_UNKNOWN: i32 = 0;

/// The message state (`gp.pline_flags`, `gp.prevmsg`, `vpline()`'s
/// `in_pline` and the dumplog's `gs.saved_plines`).
#[derive(Clone, Debug, Default)]
pub struct PlineState {
    /// C `gp.pline_flags`: how the next message is shown.
    pub flags: u32,
    /// C `in_pline`: a message is being shown.
    pub in_pline: bool,
    /// C `gp.prevmsg`: the last message shown.
    pub prevmsg: String,
    /// C `gs.saved_plines[]` and `gs.saved_pline_index`: the last
    /// messages, for the dumplog, in a ring.
    pub saved_plines: Vec<String>,
    pub saved_pline_index: usize,
}

/// C `BUFSZ - 1` truncation: the start and the last three characters,
/// with "..." between.
fn truncate_message(line: &str) -> String {
    let text = line.as_bytes();
    if text.len() < BUFSZ {
        return line.to_owned();
    }
    let ln = text.len();
    let mut buf = text[..BUFSZ - 1].to_vec();
    buf[BUFSZ - 7] = b'.';
    buf[BUFSZ - 6] = b'.';
    buf[BUFSZ - 5] = b'.';
    buf[BUFSZ - 4] = text[ln - 3];
    buf[BUFSZ - 3] = text[ln - 2];
    buf[BUFSZ - 2] = text[ln - 1];
    String::from_utf8_lossy(&buf).into_owned()
}

impl Game {
    /// Keeps `line` among the dumplog's last messages.
    /// C: pline.c:dumplogmsg()
    pub(crate) fn dumplogmsg(&mut self, line: &str) {
        if line.starts_with("Unknown command") {
            return;
        }
        let p = &mut self.pline_state;
        let indx = p.saved_pline_index;
        if p.saved_plines.len() <= indx {
            p.saved_plines.resize(DUMPLOG_MSG_COUNT, String::new());
        }
        p.saved_plines[indx] = line.to_owned();
        p.saved_pline_index = (indx + 1) % DUMPLOG_MSG_COUNT;
    }

    /// Sends a message to the message window.
    /// C: pline.c:putmesg()
    fn putmesg(&mut self, line: &str) {
        if self.iflags.debug_prevent_pline {
            return;
        }
        let mut attr = TextAttribute::NONE.0;
        // The ports ported (the shim's and the headless one) say they can
        // keep messages out of their history, but not that they show
        // urgent ones (C `WC2_SUPPRESS_HIST`, not `WC2_URGENT_MESG`).
        if self.pline_state.flags & SUPPRESS_HISTORY != 0 {
            attr |= TextAttribute::NOHISTORY.0;
        }
        let win = self.windows.message;
        self.window.put_string(win, TextAttribute(attr), line);
    }

    /// The `MSGTYPE` handling for `msg`: with no patterns set, a
    /// `Norep()` message is not repeated and others are normal.
    /// C: options.c:msgtype_type()
    fn msgtype_type(&self, _msg: &str, norepeat: bool) -> i32 {
        if norepeat {
            MSGTYP_NOREP
        } else {
            MSGTYP_NORMAL
        }
    }

    /// Shows message `line`.
    /// C: pline.c:pline()
    /// C: pline.c:vpline()
    pub fn pline(&mut self, line: &str) {
        // C's a11y location prefix (the `accessiblemsg` option) is not
        // ported; it is off by default.
        if line.is_empty() {
            return;
        }
        let line = truncate_message(line);
        let mut msgtyp = MSGTYP_NORMAL;

        if self.pline_state.flags & SUPPRESS_HISTORY == 0 {
            self.dumplogmsg(&line);
        }
        if self.pline_state.in_pline || !self.iflags.window_inited {
            self.window.raw_print(&line);
            self.iflags.last_msg = PLNMSG_UNKNOWN;
            return;
        }
        self.pline_state.in_pline = true;

        let no_repeat = self.pline_state.flags & PLINE_NOREPEAT != 0;
        if self.pline_state.flags & OVERRIDE_MSGTYPE == 0 {
            msgtyp = self.msgtype_type(&line, no_repeat);
            if self.pline_state.flags & URGENT_MESSAGE == 0
                && (msgtyp == MSGTYP_NOSHOW
                    || (msgtyp == MSGTYP_NOREP && line == self.pline_state.prevmsg))
            {
                self.pline_state.in_pline = false;
                return;
            }
        }

        if self.vision.full_recalc {
            self.pline_state.in_pline = false;
            self.vision_recalc(0);
            self.pline_state.in_pline = true;
        }
        if self.hero.position.x != 0 {
            self.flush_screen(self.pline_state.flags & NO_CURS_ON_U == 0);
        }
        self.putmesg(&line);

        // C's execplinehandler() runs the sysconf MSGHANDLER, which the
        // oracle's empty sysconf does not set.
        self.iflags.last_msg = PLNMSG_UNKNOWN;
        self.pline_state.prevmsg = line;
        if msgtyp == MSGTYP_STOP {
            let win = self.windows.message;
            self.window.display_window(win, true);
        }
        self.pline_state.in_pline = false;
    }

    /// Shows `line` with `pflags` (C `PLINE_NOREPEAT`, `SUPPRESS_HISTORY`,
    /// ...) in effect.
    /// C: pline.c:custompline()
    pub fn custompline(&mut self, pflags: u32, line: &str) {
        self.pline_state.flags = pflags;
        self.pline(line);
        self.pline_state.flags = 0;
    }

    /// Shows `line` even if the player dismissed messages with ESC.
    /// C: pline.c:urgent_pline()
    pub fn urgent_pline(&mut self, line: &str) {
        self.custompline(URGENT_MESSAGE, line);
    }

    /// Shows `line` unless it is the message shown last.
    /// C: pline.c:Norep()
    pub fn norep(&mut self, line: &str) {
        self.custompline(PLINE_NOREPEAT, line);
    }

    /// C: pline.c:You()
    pub fn you(&mut self, line: &str) {
        self.pline(&format!("You {line}"));
    }

    /// C: pline.c:Your()
    pub fn your(&mut self, line: &str) {
        self.pline(&format!("Your {line}"));
    }

    /// C: pline.c:You_feel()
    pub fn you_feel(&mut self, line: &str) {
        let prefix = if self.unaware() {
            "You dream that you feel "
        } else {
            "You feel "
        };
        self.pline(&format!("{prefix}{line}"));
    }

    /// C: pline.c:You_cant()
    pub fn you_cant(&mut self, line: &str) {
        self.pline(&format!("You can't {line}"));
    }

    /// C: pline.c:pline_The()
    pub fn pline_the(&mut self, line: &str) {
        self.pline(&format!("The {line}"));
    }

    /// C: pline.c:There()
    pub fn there(&mut self, line: &str) {
        self.pline(&format!("There {line}"));
    }

    /// Shows what the hero hears, if the hero can hear.
    /// C: pline.c:You_hear()
    pub fn you_hear(&mut self, line: &str) {
        if (self.deaf() && !self.unaware()) || !self.flags.acoustics {
            return;
        }
        let prefix = if self.underwater() {
            "You barely hear "
        } else if self.unaware() {
            "You dream that you hear "
        } else {
            "You hear "
        };
        self.pline(&format!("{prefix}{line}"));
    }

    /// C: pline.c:You_see()
    pub fn you_see(&mut self, line: &str) {
        let prefix = if self.unaware() {
            "You dream that you see "
        } else if self.blind() {
            "You sense "
        } else {
            "You see "
        };
        self.pline(&format!("{prefix}{line}"));
    }

    /// Shows `line` in double quotes, as speech.
    /// C: pline.c:verbalize()
    pub fn verbalize(&mut self, line: &str) {
        self.pline_state.flags |= PLINE_VERBALIZE;
        self.pline(&format!("\"{line}\""));
        self.pline_state.flags &= !PLINE_VERBALIZE;
    }

    /// Starts the window port. C's `init_nhwindows` is a call through
    /// `windowprocs`, and each port (tty, the oracle's shim) sets
    /// `iflags.window_inited` itself; here the core does it for every port.
    pub fn init_nhwindows(&mut self) {
        self.window.init_nhwindows();
        self.iflags.window_inited = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::{HeadlessWindowPort, WindowEvent};

    fn game_with_port() -> (Game, std::rc::Rc<std::cell::RefCell<Vec<WindowEvent>>>) {
        let mut game = Game::new(1, 1);
        let port = HeadlessWindowPort::new();
        let log = port.event_log();
        game.window = Box::new(port);
        game.init_nhwindows();
        log.borrow_mut().clear();
        (game, log)
    }

    fn texts(log: &std::cell::RefCell<Vec<WindowEvent>>) -> Vec<(i32, String)> {
        log.borrow()
            .iter()
            .filter_map(|e| match e {
                WindowEvent::PutString {
                    attribute, text, ..
                } => Some((attribute.0, text.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn norep_skips_a_repeat_of_the_last_message_only() {
        let (mut game, log) = game_with_port();
        game.norep("You hear a sound.");
        game.norep("You hear a sound.");
        game.pline("You hear a sound.");
        assert_eq!(
            texts(&log),
            [
                (0, "You hear a sound.".to_owned()),
                (0, "You hear a sound.".to_owned())
            ]
        );
    }

    #[test]
    fn prefixes_and_flags() {
        let (mut game, log) = game_with_port();
        game.you("see no objects here.");
        game.there("is a staircase up here.");
        game.verbalize("Hello!");
        game.custompline(SUPPRESS_HISTORY, "Unknown command 'x'.");
        assert_eq!(
            texts(&log),
            [
                (0, "You see no objects here.".to_owned()),
                (0, "There is a staircase up here.".to_owned()),
                (0, "\"Hello!\"".to_owned()),
                (32, "Unknown command 'x'.".to_owned()),
            ]
        );
        assert_eq!(game.pline_state.flags, 0);
        // The dumplog skips suppressed messages.
        assert_eq!(game.pline_state.saved_pline_index, 3);
        assert_eq!(game.pline_state.saved_plines[2], "\"Hello!\"");
    }

    #[test]
    fn long_messages_keep_their_last_three_characters() {
        let line = "x".repeat(300) + "end";
        let short = truncate_message(&line);
        assert_eq!(short.len(), BUFSZ - 1);
        assert!(short.ends_with("...end"));
    }
}

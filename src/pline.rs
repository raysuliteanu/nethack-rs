//! Messages (`pline.c`): a message is shown in the message window after
//! the map and status lines are brought up to date. Message types (the
//! `MSGTYPE` option), `Norep()`, the message history and the dumplog are
//! Phase 6.3.

use crate::game::Game;
use crate::window::TextAttribute;

/// C `BUFSZ`.
pub const BUFSZ: usize = 256;

impl Game {
    /// Shows message `line`.
    /// C: pline.c:pline()
    /// C: pline.c:vpline()
    /// C: pline.c:putmesg()
    pub fn pline(&mut self, line: &str) {
        if line.is_empty() {
            return;
        }
        let mut text = line.as_bytes().to_vec();
        if text.len() > BUFSZ - 1 {
            // C keeps the start and the last three characters.
            let ln = text.len();
            let mut buf = text[..BUFSZ - 1].to_vec();
            buf[BUFSZ - 7] = b'.';
            buf[BUFSZ - 6] = b'.';
            buf[BUFSZ - 5] = b'.';
            buf[BUFSZ - 4] = text[ln - 3];
            buf[BUFSZ - 3] = text[ln - 2];
            buf[BUFSZ - 2] = text[ln - 1];
            text = buf;
        }
        let line = String::from_utf8_lossy(&text).into_owned();
        if self.in_pline || !self.iflags.window_inited {
            self.window.raw_print(&line);
            return;
        }
        self.in_pline = true;
        if self.vision.full_recalc {
            self.in_pline = false;
            self.vision_recalc(0);
            self.in_pline = true;
        }
        if self.hero.position.x != 0 {
            self.flush_screen(true);
        }
        let win = self.windows.message;
        self.window.put_string(win, TextAttribute::None, &line);
        self.prevmsg = line;
        self.in_pline = false;
    }

    /// Starts the window port. C's `init_nhwindows` is a call through
    /// `windowprocs`, and each port (tty, the oracle's shim) sets
    /// `iflags.window_inited` itself; here the core does it for every port.
    pub fn init_nhwindows(&mut self) {
        self.window.init_nhwindows();
        self.iflags.window_inited = true;
    }
}

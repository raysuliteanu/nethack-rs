// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from pline.c and cmd.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Messages (`pline.c`): a message is shown in the message window after
//! the map and status lines are brought up to date. Callers format the
//! text with `format!`, where C passes a `printf` format and arguments; the
//! variants that add a prefix (`You()`, `There()`, ...) add it to the
//! formatted text, which gives the same message.
//!
//! C: pline.c

use crate::command::chronicle::ChronicleEvents;
use crate::end_of_game::game_panic;
use crate::game::Hero;
use crate::game::{Game, Options};
use crate::interface::Interface;
use crate::interface::window::TextAttribute;

/// C `BUFSZ`.
pub(crate) const BUFSZ: usize = 256;

/// C `DUMPLOG_MSG_COUNT`: how many messages the dumplog keeps.
const DUMPLOG_MSG_COUNT: usize = 50;

/// C `pline_flags` bits (`hack.h`).
const PLINE_NOREPEAT: u32 = 1;
pub(super) const OVERRIDE_MSGTYPE: u32 = 2;
pub(crate) const SUPPRESS_HISTORY: u32 = 4;
const URGENT_MESSAGE: u32 = 8;
const PLINE_VERBALIZE: u32 = 16;
pub(super) const NO_CURS_ON_U: u32 = 64;

/// C `MSGTYP_*`.
pub(crate) const MSGTYP_NORMAL: i32 = 0;
pub(crate) const MSGTYP_NOREP: i32 = 1;
pub(crate) const MSGTYP_NOSHOW: i32 = 2;
pub(crate) const MSGTYP_STOP: i32 = 3;

/// C `PLNMSG_UNKNOWN`: no particular message was the last one.
pub(crate) const PLNMSG_UNKNOWN: i32 = 0;
/// C: PLNMSG_ONE_ITEM_HERE
pub(crate) const PLNMSG_ONE_ITEM_HERE: i32 = 1;
/// C: PLNMSG_TOWER_OF_FLAME
pub(crate) const PLNMSG_TOWER_OF_FLAME: i32 = 2;
/// C: PLNMSG_CAUGHT_IN_EXPLOSION
pub(crate) const PLNMSG_CAUGHT_IN_EXPLOSION: i32 = 3;
/// C: PLNMSG_ENVELOPED_IN_GAS
pub(crate) const PLNMSG_ENVELOPED_IN_GAS: i32 = 4;
/// C: PLNMSG_OBJ_GLOWS
pub(crate) const PLNMSG_OBJ_GLOWS: i32 = 5;
/// C `PLNMSG_OBJNAM_ONLY`: only an object's name, from `#tip`.
pub(crate) const PLNMSG_OBJNAM_ONLY: i32 = 6;
/// The player declined to die in explore or wizard mode.
/// C: PLNMSG_OK_DONT_DIE
pub(crate) const PLNMSG_OK_DONT_DIE: i32 = 7;
/// The hero has left water.
/// C: PLNMSG_BACK_ON_GROUND
pub(crate) const PLNMSG_BACK_ON_GROUND: i32 = 8;
/// C `PLNMSG_GROWL`, in `InstanceFlags::last_msg`: a growl was the last
/// message.
pub(crate) const PLNMSG_GROWL: i32 = 9;
/// The last message told of a monster hiding.
/// C: PLNMSG_HIDE_UNDER
pub(crate) const PLNMSG_HIDE_UNDER: i32 = 10;
/// C: PLNMSG_MON_TAKES_OFF_ITEM
pub(crate) const PLNMSG_MON_TAKES_OFF_ITEM: i32 = 11;
/// No specific message: the count of the kinds.
/// C: PLNMSG_enum
pub(crate) const PLNMSG_NONE: i32 = 12;

/// The message state (`gp.pline_flags`, `gp.prevmsg`, `vpline()`'s
/// `showing_message` and the dumplog's `gs.saved_plines`).
#[derive(Clone, Debug, Default)]
pub(crate) struct MessageState {
    /// C `gp.pline_flags`: how the next message is shown.
    pub(crate) flags: u32,
    /// A message is being shown.
    /// C: in_pline
    pub(crate) showing_message: bool,
    /// The last message shown.
    /// C: gp.prevmsg
    pub(crate) previous_message: String,
    /// C `gs.saved_plines[]` and `gs.saved_pline_index`: the last
    /// messages, for the dumplog, in a ring.
    /// C: saved_plines
    pub(crate) saved_messages: Vec<Option<String>>,
    /// C: gs.saved_pline_index
    pub(crate) saved_message_index: usize,
    /// Where the next message happens, for the
    /// `accessiblemsg` option (off by default, so only kept).
    /// C: a11y.msg_loc
    pub(crate) location: nethack_data::support::coord::Coord,
    /// Messages start with where they happen (the `accessiblemsg` option).
    /// C: a11y.accessiblemsg
    pub(crate) tells_locations: bool,
    /// C `program_state.in_impossible`.
    pub(crate) in_impossible: bool,
    /// C `ge.early_raw_messages`: messages shown before the game began.
    pub(crate) early_raw_messages: i32,
    /// The major events of the game (`#chronicle`), each
    /// with its `LL_*` flags and turn.
    /// C: gg.gamelog
    pub(crate) game_log: Vec<(ChronicleEvents, i64, String)>,
}

/// C `BUFSZ - 1` truncation: the start and the last three characters,
/// with "..." between.
fn truncate_message(line: &str) -> String {
    let text = line.as_bytes();
    if text.len() < BUFSZ {
        return line.to_owned();
    }
    let line_length = text.len();
    let mut buf = text[..BUFSZ - 1].to_vec();
    buf[BUFSZ - 7] = b'.';
    buf[BUFSZ - 6] = b'.';
    buf[BUFSZ - 5] = b'.';
    buf[BUFSZ - 4] = text[line_length - 3];
    buf[BUFSZ - 3] = text[line_length - 2];
    buf[BUFSZ - 2] = text[line_length - 1];
    String::from_utf8_lossy(&buf).into_owned()
}

impl Game {
    /// Sends a message to the message window.
    /// C: pline.c:putmesg()
    fn put_message(&mut self, line: &str) {
        if self.options.instance_flags.debug_prevent_messages {
            return;
        }
        let mut attribute = TextAttribute::NONE.0;
        // The ports ported (the shim's and the headless one) say they can
        // keep messages out of their history, but not that they show
        // urgent ones (C `WC2_SUPPRESS_HIST`, not `WC2_URGENT_MESG`).
        if self.interface.message_state.flags & SUPPRESS_HISTORY != 0 {
            attribute |= TextAttribute::NOHISTORY.0;
        }
        let win = self.interface.windows.message;
        self.window.put_string(win, TextAttribute(attribute), line);
    }

    /// Shows message `line`.
    /// C: pline.c:pline()
    /// C: pline.c:vpline()
    pub(crate) fn print_message(&mut self, line: &str) {
        let at = std::mem::take(&mut self.interface.message_state.location);
        if self.interface.message_state.tells_locations
            && !line.is_empty()
            && crate::dungeon::level::is_on_map(at.x, at.y)
        {
            let mode = match self.options.instance_flags.position_coordinates as u8 {
                crate::interface::pick_position::GPCOORDS_NONE => {
                    crate::interface::pick_position::GPCOORDS_COMFULL
                }
                mode => mode,
            };
            let at = self.hero.coordinate_description(at, mode);
            self.print_message_even_if_blank(&format!("{at}: {line}"));
        } else if !line.is_empty() {
            self.print_message_even_if_blank(line);
        }
    }

    /// Shows `line`, which C formats with "%s" and so shows even when empty.
    /// C: pline.c:vpline()
    pub(crate) fn print_message_even_if_blank(&mut self, line: &str) {
        let line = truncate_message(line);
        let mut message_type = MSGTYP_NORMAL;

        if self.interface.message_state.flags & SUPPRESS_HISTORY == 0 {
            self.interface.dumplog_message(&line);
        }
        if self.interface.message_state.showing_message
            || !self.options.instance_flags.window_initialized
        {
            self.window.raw_print(&line);
            self.options.instance_flags.last_msg = PLNMSG_UNKNOWN;
            return;
        }
        self.interface.message_state.showing_message = true;

        let no_repeat = self.interface.message_state.flags & PLINE_NOREPEAT != 0;
        if self.interface.message_state.flags & OVERRIDE_MSGTYPE == 0 {
            message_type = self.options.message_type(&line, no_repeat);
            if self.interface.message_state.flags & URGENT_MESSAGE == 0
                && (message_type == MSGTYP_NOSHOW
                    || (message_type == MSGTYP_NOREP
                        && line == self.interface.message_state.previous_message))
            {
                self.interface.message_state.showing_message = false;
                return;
            }
        }

        if self.display.vision.full_recalc {
            self.interface.message_state.showing_message = false;
            self.recalculate_vision(0);
            self.interface.message_state.showing_message = true;
        }
        if self.hero.position.x != 0 {
            self.flush_screen(self.interface.message_state.flags & NO_CURS_ON_U == 0);
        }
        self.put_message(&line);

        self.options.exec_message_handler(&line);
        self.options.instance_flags.last_msg = PLNMSG_UNKNOWN;
        self.interface.message_state.previous_message = line;
        if message_type == MSGTYP_STOP {
            let win = self.interface.windows.message;
            self.window.display_window(win, true);
        }
        self.interface.message_state.showing_message = false;
    }

    /// [`Game::print_message`] for something in direction `direction`.
    /// C: pline.c:pline_dir()
    pub(crate) fn print_message_direction(&mut self, direction: usize, line: &str) {
        self.interface.set_message_direction(&self.hero, direction);
        self.print_message(line);
    }

    /// [`Game::print_message`] for something at (`x`, `y`).
    /// C: pline.c:pline_xy()
    pub(crate) fn print_message_at(&mut self, x: i16, y: i16, line: &str) {
        self.interface.set_message_location(x, y);
        self.print_message(line);
    }

    /// [`Game::print_message`] for something monster `monster` (the hero when `None`)
    /// does.
    /// C: pline.c:pline_mon()
    pub(crate) fn print_monster_message(
        &mut self,
        monster: Option<crate::game::MonsterId>,
        line: &str,
    ) {
        match monster {
            None => self.interface.set_message_location(0, 0),
            Some(m) => {
                let monster_record = self.monsters.get(m);
                let (x, y) = (monster_record.position.x, monster_record.position.y);
                self.interface.set_message_location(x, y);
            }
        }
        self.print_message(line);
    }

    /// Shows `line` outside the windows, cut to `BUFSZ - 1`.
    /// C: pline.c:raw_printf()
    /// C: pline.c:vraw_printf()
    pub(crate) fn raw_print_message(&mut self, line: &str) {
        let mut b = line.as_bytes().to_vec();
        b.truncate(BUFSZ - 1);
        let line = String::from_utf8_lossy(&b).into_owned();
        self.window.raw_print(&line);
        self.options.exec_message_handler(&line);
        if !self.program.state.beyond_savefile_load {
            self.interface.message_state.early_raw_messages += 1;
        }
    }

    /// Reports a should-not-happen condition to the player and goes on.
    /// C may also offer a crash report, which the oracle's sysconf does not
    /// set up.
    /// C: pline.c:impossible()
    pub(crate) fn impossible(&mut self, s: &str) {
        if self.interface.message_state.in_impossible {
            game_panic("impossible called impossible");
        }
        self.interface.message_state.in_impossible = true;
        let mut b = s.as_bytes().to_vec();
        b.truncate(BUFSZ - 1);
        let text = String::from_utf8_lossy(&b).into_owned();
        self.log_trouble("impossible", &text);
        self.urgent_message(&text);
        let mut explanation = "Program in disorder!".to_owned();
        if self.program.state.something_worth_saving {
            explanation.push_str("  (Saving and reloading may fix this problem.)");
        }
        self.print_message(&explanation);
        self.print_message("Please report these messages to devteam@nethack.org.");
        if let Some(support) = self.options.system.support.clone() {
            let text = format!("Alternatively, contact local support: {support}");
            self.print_message(&text);
        }
        self.interface.message_state.in_impossible = false;
    }

    /// Reports a failed `nhassert()`.
    /// C: pline.c:nhassert_failed()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn assert_failed(&mut self, expression: &str, filepath: &str, line: i32) {
        let filename = filepath.rsplit(['/', '\\']).next().unwrap_or(filepath);
        self.impossible(&format!(
            "nhassert({expression}) failed in file '{filename}' at line {line}"
        ));
    }

    /// Records a major event in the chronicle and the live log.
    /// C: pline.c:livelog_printf()
    pub(crate) fn live_log(&mut self, ll_type: ChronicleEvents, line: &str) {
        let mut b = line.as_bytes().to_vec();
        b.truncate(BUFSZ * 2 - 1);
        let text = String::from_utf8_lossy(&b).into_owned();
        self.interface
            .game_log_add(ll_type, self.clock.moves, &text);
        self.write_live_log(ll_type, &text);
    }

    /// Shows `line` with `message_flags` (C `PLINE_NOREPEAT`, `SUPPRESS_HISTORY`,
    /// ...) in effect.
    /// C: pline.c:custompline()
    pub(crate) fn custom_message(&mut self, message_flags: u32, line: &str) {
        self.interface.message_state.flags = message_flags;
        self.print_message(line);
        self.interface.message_state.flags = 0;
    }

    /// Shows `line` even if the player dismissed messages with ESC.
    /// C: pline.c:urgent_pline()
    pub(crate) fn urgent_message(&mut self, line: &str) {
        self.custom_message(URGENT_MESSAGE, line);
    }

    /// Shows `line` unless it is the message shown last.
    /// C: pline.c:Norep()
    pub(crate) fn message_no_repeat(&mut self, line: &str) {
        self.custom_message(PLINE_NOREPEAT, line);
    }

    /// C: pline.c:You()
    pub(crate) fn you(&mut self, line: &str) {
        self.print_message(&format!("You {line}"));
    }

    /// C: pline.c:Your()
    pub(crate) fn your(&mut self, line: &str) {
        self.print_message(&format!("Your {line}"));
    }

    /// C: pline.c:You_feel()
    pub(crate) fn you_feel(&mut self, line: &str) {
        let prefix = if self.hero.unaware(&self.context) {
            "You dream that you feel "
        } else {
            "You feel "
        };
        self.print_message(&format!("{prefix}{line}"));
    }

    /// C: pline.c:You_cant()
    pub(crate) fn you_cant(&mut self, line: &str) {
        self.print_message(&format!("You can't {line}"));
    }

    /// C: pline.c:pline_The()
    pub(crate) fn print_message_the(&mut self, line: &str) {
        self.print_message(&format!("The {line}"));
    }

    /// C: pline.c:There()
    pub(crate) fn there(&mut self, line: &str) {
        self.print_message(&format!("There {line}"));
    }

    /// Shows what the hero hears, if the hero can hear.
    /// C: pline.c:You_hear()
    pub(crate) fn you_hear(&mut self, line: &str) {
        if (self.hero.deaf() && !self.hero.unaware(&self.context)) || !self.flags.acoustics {
            return;
        }
        let prefix = if self.underwater() {
            "You barely hear "
        } else if self.hero.unaware(&self.context) {
            "You dream that you hear "
        } else {
            "You hear "
        };
        self.print_message(&format!("{prefix}{line}"));
    }

    /// C: pline.c:You_see()
    pub(crate) fn you_see(&mut self, line: &str) {
        let prefix = if self.hero.unaware(&self.context) {
            "You dream that you see "
        } else if self.hero.blind() {
            "You sense "
        } else {
            "You see "
        };
        self.print_message(&format!("{prefix}{line}"));
    }

    /// Shows `line` in double quotes, as speech.
    /// C: pline.c:verbalize()
    pub(crate) fn verbalize(&mut self, line: &str) {
        self.interface.message_state.flags |= PLINE_VERBALIZE;
        self.print_message(&format!("\"{line}\""));
        self.interface.message_state.flags &= !PLINE_VERBALIZE;
    }

    /// Starts the window port. C's `init_nhwindows` is a call through
    /// `windowprocs`, and each port (tty, the oracle's shim) sets
    /// `iflags.window_inited` itself; here the core does it for every port.
    pub fn init_windows(&mut self) {
        self.tell_port_settings();
        self.window.init_window_port();
        self.options.instance_flags.color_count = self.window.color_count() as u32;
        // The tty game lets the status lines change in the game.
        let (_, more) = self.window.capabilities();
        if self.window.asks_itself() && more & crate::options::capabilities::STATUS_LINES != 0 {
            let changed_by = crate::options::ChangedBy::InGame;
            self.options
                .set_option_changed_by("statuslines", changed_by);
        }
        self.options.instance_flags.window_initialized = true;
    }
}

impl Interface {
    /// Sets where the next message happens: direction `direction` from the
    /// hero.
    /// C: pline.c:set_msg_dir()
    /// C: cmd.c:dirtocoord()
    fn set_message_direction(&mut self, hero: &Hero, direction: usize) {
        const XDIR: [i16; 10] = [-1, -1, 0, 1, 1, 1, 0, -1, 0, 0];
        const YDIR: [i16; 10] = [0, -1, -1, -1, 0, 1, 1, 1, 0, 0];
        let mut spot = nethack_data::support::coord::Coord { x: 0, y: 0 };
        // As C's `dirtocoord()`, for a valid direction.
        if direction < XDIR.len() {
            spot = nethack_data::support::coord::Coord {
                x: XDIR[direction],
                y: YDIR[direction],
            };
        }
        spot.x += hero.position.x;
        spot.y += hero.position.y;
        self.message_state.location = spot;
    }
}

impl Options {
    /// Runs the program that the system configuration names with the message.
    /// C: pline.c:execplinehandler()
    fn exec_message_handler(&self, line: &str) {
        let Some(handler) = &self.system.message_handler else {
            return;
        };
        let mut command = std::process::Command::new(handler);
        crate::program::unix::give_up_privileges(&mut command);
        if let Err(error) = command.arg(line).status() {
            let text = crate::program::unix::error_text(&error);
            eprintln!("{text}\nExec to message handler {handler} failed.");
        }
    }
}

impl Interface {
    /// Keeps `line` among the dumplog's last messages.
    /// C: pline.c:dumplogmsg()
    pub(crate) fn dumplog_message(&mut self, line: &str) {
        if line.starts_with("Unknown command") {
            return;
        }
        let p = &mut self.message_state;
        let message_index = p.saved_message_index;
        if p.saved_messages.len() <= message_index {
            p.saved_messages.resize(DUMPLOG_MSG_COUNT, None);
        }
        p.saved_messages[message_index] = Some(line.to_owned());
        p.saved_message_index = (message_index + 1) % DUMPLOG_MSG_COUNT;
    }

    /// Sets where the next message happens.
    /// C: pline.c:set_msg_xy()
    pub(crate) fn set_message_location(&mut self, x: i16, y: i16) {
        self.message_state.location = nethack_data::support::coord::Coord { x, y };
    }

    /// Adds `s` to the game's chronicle with flags `log_flags` at turn
    /// `log_time`.
    /// C: pline.c:gamelog_add()
    pub(crate) fn game_log_add(&mut self, log_flags: ChronicleEvents, log_time: i64, s: &str) {
        self.message_state
            .game_log
            .push((log_flags, log_time, s.to_owned()));
    }

    /// Forgets the dumplog's messages.
    /// C: pline.c:dumplogfreemessages()
    #[expect(dead_code, reason = "ported from C, not called yet")]
    fn free_dumplog_messages(&mut self) {
        self.message_state.saved_messages.clear();
        self.message_state.saved_message_index = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interface::window::{HeadlessWindowPort, WindowEvent};

    fn game_with_port() -> (Game, std::rc::Rc<std::cell::RefCell<Vec<WindowEvent>>>) {
        let mut game = Game::new(1, 1);
        let port = HeadlessWindowPort::new();
        let log = port.event_log();
        game.window = Box::new(port);
        game.init_windows();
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
        game.message_no_repeat("You hear a sound.");
        game.message_no_repeat("You hear a sound.");
        game.print_message("You hear a sound.");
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
        game.custom_message(SUPPRESS_HISTORY, "Unknown command 'x'.");
        assert_eq!(
            texts(&log),
            [
                (0, "You see no objects here.".to_owned()),
                (0, "There is a staircase up here.".to_owned()),
                (0, "\"Hello!\"".to_owned()),
                (32, "Unknown command 'x'.".to_owned()),
            ]
        );
        assert_eq!(game.interface.message_state.flags, 0);
        // The dumplog skips suppressed messages.
        assert_eq!(game.interface.message_state.saved_message_index, 3);
        assert_eq!(
            game.interface.message_state.saved_messages[2].as_deref(),
            Some("\"Hello!\"")
        );
    }

    #[test]
    fn impossible_reports_and_recovers() {
        let (mut game, log) = game_with_port();
        game.impossible("show_glyph:  bad glyph 99999 at <1,1>.");
        game.program.state.something_worth_saving = true;
        game.impossible("again");
        let t = texts(&log);
        assert_eq!(t[0].1, "show_glyph:  bad glyph 99999 at <1,1>.");
        assert_eq!(t[1].1, "Program in disorder!");
        assert_eq!(
            t[2].1,
            "Please report these messages to devteam@nethack.org."
        );
        assert_eq!(
            t[4].1,
            "Program in disorder!  (Saving and reloading may fix this problem.)"
        );
    }

    #[test]
    fn message_locations_reset_after_each_message() {
        let (mut game, _log) = game_with_port();
        game.hero.position = nethack_data::support::coord::Coord { x: 10, y: 5 };
        game.interface.set_message_direction(&game.hero, 2);
        assert_eq!(
            game.interface.message_state.location,
            nethack_data::support::coord::Coord { x: 10, y: 4 }
        );
        game.print_message("x");
        assert_eq!(
            game.interface.message_state.location,
            nethack_data::support::coord::Coord { x: 0, y: 0 }
        );
    }

    #[test]
    fn long_messages_keep_their_last_three_characters() {
        let line = "x".repeat(300) + "end";
        let short = truncate_message(&line);
        assert_eq!(short.len(), BUFSZ - 1);
        assert!(short.ends_with("...end"));
    }
}

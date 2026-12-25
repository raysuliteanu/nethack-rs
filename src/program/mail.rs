// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from mail.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Pasi Kallinen, 2018.
// NetHack may be freely redistributed.  See license for details.

//! Mail from the world outside: the mail daemon brings the hero a scroll of
//! mail when the player's mailbox gets new mail, and reading it starts the
//! player's mail reader.
//!
//! C builds this only with `MAIL`, which its Linux hints file leaves on and its
//! macOS one turns off (`NOMAIL`); the port does the same. The parts that run
//! only on other systems (the fake mail of MS-DOS and the Amiga,
//! `SIMPLE_MAIL`, `SERVER_ADMIN_MSG`) are not ported.
//! C: mail.c

use crate::dungeon::level::Level;
use crate::monster::MonsterStore;
use nethack_data::support::coord::Coord;
use std::path::PathBuf;
use std::time::SystemTime;

use crate::game::{Game, MonsterId};
use crate::program::Program;
use nethack_data::support::util::distance_squared;
use nethack_data::tables::ids::{NO_MM_FLAGS, PM_MAIL_DAEMON, SCR_MAIL};

/// How often, in moves, the mailbox is looked at.
/// C: MAILCKFREQ
const CHECK_INTERVAL: i64 = 50;

/// Where mailboxes are when `MAIL` does not say.
/// C: MAILPATH
const MAIL_DIRECTORY: &str = "/var/spool/mail/";

/// The mail reader when `MAILREADER` does not name one.
/// C: DEF_MAILREADER
const DEFAULT_MAIL_READER: &str = "/bin/mail";

/// What the mail daemon shouts as it runs through monsters.
/// C: mail_text
const EXCLAMATIONS: [&str; 3] = ["Gangway!", "Look out!", "Pardon me!"];

/// The player's mailbox, and when it last changed.
/// C: mailbox, omstat, laststattime
#[derive(Clone, Debug, Default)]
pub(crate) struct MailState {
    mailbox: Option<PathBuf>,
    last_change: u64,
    last_check: i64,
}

/// When `path` last changed, in whole seconds as C's `stat()` gives it, or 0
/// if it cannot be looked at.
fn modified(path: &PathBuf) -> u64 {
    std::fs::metadata(path)
        .and_then(|data| data.modified())
        .ok()
        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_secs())
}

impl Game {
    /// Every so many moves, sends the mail daemon if new mail has come.
    /// C: mail.c:ckmailstatus()
    /// C: mail.c:ck_server_admin_msg()
    pub(crate) fn check_mail_status(&mut self) {
        if self.program.mail.mailbox.is_none()
            || self.hero.swallowed
            || !self.flags.biff
            || self.clock.moves < self.program.mail.last_check + CHECK_INTERVAL
        {
            return;
        }
        self.program.mail.last_check = self.clock.moves;
        let mailbox = self
            .program
            .mail
            .mailbox
            .clone()
            .expect("a missing mailbox returned above");
        let Ok(data) = std::fs::metadata(&mailbox) else {
            return;
        };
        if modified(&mailbox) > self.program.mail.last_change {
            if data.len() != 0 {
                self.new_mail("I have some mail for you");
            }
            self.program.get_mail_status();
        }
    }

    /// Where the mail daemon starts: a staircase in sight, or near the far end
    /// of what the hero could see.
    /// C: mail.c:md_start()
    fn mail_daemon_start(&mut self) -> Option<(i16, i16)> {
        if self.hero.blind() && !self.hero.blind_telepathy() {
            let (x, y) = (self.hero.position.x, self.hero.position.y);
            return self
                .nearby_position(Coord { x, y }, nethack_data::tables::ids::NON_PM)
                .map(|c| (c.x, c.y));
        }
        let dungeon = self.hero.level.dungeon;
        let stairs = self.level.stairs.iter().find(|stairs| {
            stairs.destination.dungeon == dungeon
                && self
                    .display
                    .vision
                    .could_see(stairs.position.x, stairs.position.y)
        });
        if let Some(stairs) = stairs {
            return Some((stairs.position.x, stairs.position.y));
        }
        // Out of sight next to the farthest place, or failing that the
        // farthest place.
        for anywhere in [false, true] {
            let mut start = None;
            let mut farthest = -1;
            for row in 0..crate::dungeon::level::ROWNO {
                let (left, right) = self.display.vision.row_bounds(row);
                if left >= right {
                    continue;
                }
                for x in [left, right] {
                    let distance = self.hero.distance_to(x, row as i16);
                    if distance <= farthest {
                        continue;
                    }
                    if anywhere {
                        farthest = distance;
                        start = Some((x, row as i16));
                    } else if let Some(near) = self.nearby_position(
                        Coord { x, y: row as i16 },
                        nethack_data::tables::ids::NON_PM,
                    ) && !self.display.vision.can_see_location(near.x, near.y)
                        && self.display.vision.could_see(near.x, near.y)
                    {
                        farthest = distance;
                        start = Some((near.x, near.y));
                    }
                }
            }
            if farthest >= 0 {
                return start;
            }
        }
        None
    }

    /// Where the mail daemon stops: next to the hero, as near `start` as can
    /// be.
    /// C: mail.c:md_stop()
    fn mail_daemon_stop(&mut self, start: (i16, i16)) -> Option<(i16, i16)> {
        let (hero_x, hero_y) = (self.hero.position.x, self.hero.position.y);
        let mut stop = None;
        let mut nearest = -1;
        for x in hero_x - 1..=hero_x + 1 {
            for y in hero_y - 1..=hero_y + 1 {
                if !crate::dungeon::level::is_on_map(x, y) || self.hero.is_at(x, y) {
                    continue;
                }
                if self.level.accessible(x, y) && self.level.monster_at_position(x, y).is_none() {
                    let distance = distance_squared(
                        Coord { x, y },
                        Coord {
                            x: start.0,
                            y: start.1,
                        },
                    );
                    if nearest < 0
                        || distance < nearest
                        || (distance == nearest && self.rng.below(2) != 0)
                    {
                        stop = Some((x, y));
                        nearest = distance;
                    }
                }
            }
        }
        if nearest < 0 {
            return self
                .nearby_position(
                    Coord {
                        x: hero_x,
                        y: hero_y,
                    },
                    PM_MAIL_DAEMON,
                )
                .map(|c| (c.x, c.y));
        }
        stop
    }

    /// Shows the mail daemon at (`x`, `y`) for a moment.
    fn flash_mail_daemon(&mut self, daemon: MonsterId, x: i16, y: i16) {
        self.monsters.place_monster(&mut self.level, daemon, x, y);
        self.update_location(x, y);
        self.flush_screen(false);
        self.window.delay_output();
    }

    /// Runs the mail daemon to (`x`, `y`), over any monsters on the way;
    /// false if a monster is where it stops.
    /// C: mail.c:md_rush()
    fn rush_mail_daemon(&mut self, daemon: MonsterId, to: (i16, i16)) -> bool {
        let m = self.monsters.get(daemon);
        let (mut x, mut y) = (m.position.x, m.position.y);
        if self.level.monster_at_position(x, y) == Some(daemon) {
            self.level.take_monster_off_map(x, y);
            self.update_location(x, y);
        }
        loop {
            let mut best = distance_squared(Coord { x, y }, Coord { x: to.0, y: to.1 });
            let (mut next_x, mut next_y) = (x, y);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let (step_x, step_y) = (x + dx, y + dy);
                    if (dx != 0 || dy != 0)
                        && crate::dungeon::level::is_on_map(step_x, step_y)
                        && !self.level.is_stone_or_wall(step_x, step_y)
                    {
                        let distance = distance_squared(
                            Coord {
                                x: step_x,
                                y: step_y,
                            },
                            Coord { x: to.0, y: to.1 },
                        );
                        if distance < best {
                            best = distance;
                            (next_x, next_y) = (step_x, step_y);
                        }
                    }
                }
            }
            if (next_x, next_y) == (x, y) {
                break;
            }
            (x, y) = (next_x, next_y);
            if (x, y) == to {
                break;
            }
            let monster = self.level.monster_at_position(x, y);
            if !self.hero.deaf() {
                if monster.is_some() {
                    let exclamation = EXCLAMATIONS[self.rng.below(3) as usize];
                    self.verbalize(exclamation);
                } else if self.hero.is_at(x, y) {
                    self.verbalize("Excuse me.");
                }
            }
            if monster.is_some() {
                self.level.take_monster_off_map(x, y);
            }
            self.flash_mail_daemon(daemon, x, y);
            self.level.take_monster_off_map(x, y);
            if let Some(monster) = monster {
                self.monsters.put_back(&mut self.level, monster, x, y);
            }
            self.update_location(x, y);
        }
        if let Some(monster) = self.level.monster_at_position(x, y) {
            self.level.take_monster_off_map(x, y);
            self.monsters.place_monster(&mut self.level, daemon, x, y);
            self.update_location(x, y);
            if !self.hero.deaf() {
                self.verbalize("This place's too crowded.  I'm outta here.");
            } else {
                self.print_message("Never mind.");
            }
            self.level.take_monster_off_map(x, y);
            self.monsters.put_back(&mut self.level, monster, x, y);
            self.update_location(x, y);
            return false;
        }
        self.flash_mail_daemon(daemon, x, y);
        true
    }

    /// Sends the mail daemon with a scroll of mail and `text`.
    /// C: mail.c:newmail()
    fn new_mail(&mut self, text: &str) {
        let Some(start) = self.mail_daemon_start() else {
            return;
        };
        let Some(stop) = self.mail_daemon_stop(start) else {
            return;
        };
        let Some(daemon) = self.make_monster(
            Some(PM_MAIL_DAEMON),
            Coord {
                x: start.0,
                y: start.1,
            },
            NO_MM_FLAGS,
        ) else {
            return;
        };
        if self.rush_mail_daemon(daemon, stop) {
            if !self.hero.deaf() {
                let hello = self.hero_extras.hello(&self.monsters, Some(daemon));
                let name = self.hero_extras.player_name.clone();
                self.verbalize(&format!("{hello}, {name}!  {text}."));
            } else {
                self.print_message(&format!("Message:  {text}."));
            }
            let scroll = self.make_object(SCR_MAIL, false, false);
            if !self.monsters.monster_next_to_hero(&self.hero, daemon) && !self.hero.deaf() {
                self.verbalize("Catch!");
            }
            self.window
                .display_window(self.interface.windows.message, false);
            self.hold_another_object(scroll, Some("Oops!"), None);
        }
        if !self.rush_mail_daemon(daemon, start) {
            let m = self.monsters.get_mut(daemon);
            m.position = Coord { x: 0, y: 0 };
        }
        self.remove_monster(daemon);
    }

    /// Reads a scroll of mail that the daemon brought: runs the player's mail
    /// reader.
    /// C: mail.c:readmail()
    pub(crate) fn read_mail(&mut self) {
        if self.options.instance_flags.debug_fuzzer != 0 {
            return;
        }
        self.window
            .display_window(self.interface.windows.message, false);
        let reader = std::env::var_os("MAILREADER").unwrap_or_else(|| DEFAULT_MAIL_READER.into());
        self.run_child(std::process::Command::new(reader), true, "");
        self.program.get_mail_status();
    }
}

impl MonsterStore {
    /// Puts `monster` back at (`x`, `y`) after the daemon ran over it: a worm's
    /// tail goes back as a segment.
    fn put_back(&mut self, level: &mut Level, monster: MonsterId, x: i16, y: i16) {
        let m = self.get(monster);
        if m.position.x != x || m.position.y != y {
            level.monster_at[x as usize * crate::dungeon::level::ROWNO + y as usize] =
                Some(monster);
        } else {
            self.place_monster(level, monster, x, y);
        }
    }
}

impl Program {
    /// Finds the player's mailbox and notes when it last changed.
    /// C: mail.c:getmailstatus()
    pub(super) fn get_mail_status(&mut self) {
        if self.mail.mailbox.is_none() {
            self.mail.mailbox = match std::env::var_os("MAIL") {
                Some(mailbox) => Some(mailbox.into()),
                None => crate::program::unix::real_account_name()
                    .map(|name| PathBuf::from(format!("{MAIL_DIRECTORY}{name}"))),
            };
        }
        self.mail.last_change = self.mail.mailbox.as_ref().map_or(0, modified);
    }
}

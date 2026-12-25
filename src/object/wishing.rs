// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from zap.c and potion.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Making wishes.
//!
//! C: zap.c, potion.c

use crate::dungeon::level::Terrain;
use crate::game::Context;
use crate::game::Options;
use crate::game::{Game, MonsterId, ObjectId};
use crate::interface::window::{TextAttribute, WindowKind};
use crate::object::names::wish_parsing::Wish;
use nethack_data::tables::ids::*;

/// How often the player may name something that does not exist.
/// C: MAXWISHTRY
const MOST_TRIES: usize = 5;

/// The wishes a wizard-mode player can repeat from a menu.
/// C: MAX_WISH_HISTORY
const HISTORY_LENGTH: usize = 20;

impl Game {
    /// Explains wishing, with `tries_left`.
    /// C: zap.c:wishcmdassist()
    fn explain_wishing(&mut self, tries_left: usize) {
        const TEXT: [&str; 14] = [
            "Wish details:",
            "",
            "Enter the name of an object, such as \"potion of monster detection\",",
            "\"scroll labeled README\", \"elven mithril-coat\", or \"Grimtooth\"",
            "(without the quotes).",
            "",
            "For object types which come in stacks, you may specify a plural name",
            "such as \"potions of healing\", or specify a count, such as \"1000 gold",
            "pieces\", although that aspect of your wish might not be granted.",
            "",
            "You may also specify various prefix values which might be used to",
            "modify the item, such as \"uncursed\" or \"rustproof\" or \"+1\".",
            "Most modifiers shown when viewing your inventory can be specified.",
            "",
        ];
        const CARDINALS: [&str; 6] = ["zero", "one", "two", "three", "four", "five"];
        let window = self.window.create_window(WindowKind::Text);
        let mut put = |line: &str| self.window.put_string(window, TextAttribute::NONE, line);
        for line in TEXT {
            put(line);
        }
        put("You may specify 'nothing' to explicitly decline this wish.");
        if self.hero.conduct.wishes == 0 {
            put("Doing so will preserve 'wishless' conduct.");
        }
        put("");
        let count = CARDINALS.get(tries_left).unwrap_or(&"too many");
        let more = if tries_left < MOST_TRIES { " more" } else { "" };
        let plural = if tries_left == 1 { "" } else { "s" };
        put(&format!(
            "If you specify an unrecognized object name {count}{more} time{plural},"
        ));
        put("a randomly chosen item will be granted.");
        put("");
        if self.options.instance_flags.cmdassist {
            put("(Suppress this assistance with !cmdassist in your config file.)");
        }
        self.window.display_window(window, true);
        self.destroy_window(window);
    }

    /// Asks which earlier wish to repeat.
    /// C: zap.c:wish_history_menu()
    fn choose_earlier_wish(&mut self) -> Option<String> {
        use crate::interface::window_helpers::{
            MENU_BEHAVE_STANDARD, MENU_ITEMFLAGS_NONE, NO_COLOR, PICK_ONE,
        };
        let window = self.window.create_window(WindowKind::Menu);
        self.window.start_menu(window, MENU_BEHAVE_STANDARD);
        let history = self.context.loop_state.wish_history.clone();
        for wish in history.iter().rev() {
            self.add_menu(
                window,
                crate::display::NO_GLYPH,
                0,
                0,
                TextAttribute::NONE.0,
                NO_COLOR,
                wish,
                MENU_ITEMFLAGS_NONE,
                true,
            );
        }
        self.window.end_menu(window, Some("Wish what?"));
        let picks = self.select_menu(window, PICK_ONE);
        self.destroy_window(window);
        let pick = picks?.first()?.line;
        history.iter().rev().nth(pick).cloned()
    }

    /// The hero makes a wish.
    /// C: zap.c:makewish()
    pub(crate) fn make_wish(&mut self) {
        use crate::command::chronicle::LOG_WISH;
        let conduct = &self.hero.conduct;
        let before = (
            conduct.wishes,
            conduct.artifact_wishes,
            conduct.failed_wishes,
        );
        self.context.action.resume_wish = false;
        if self.flags.verbose {
            self.you("may wish for an object.");
        }
        let mut tries = 0;
        let (wish, text) = loop {
            let hint = if self.options.instance_flags.cmdassist && tries > 0 {
                " (enter 'help' for assistance)"
            } else {
                ""
            };
            let from_menu = self.options.instance_flags.menu_requested
                && tries == 0
                && !self.context.loop_state.wish_history.is_empty();
            let answer = if from_menu {
                self.choose_earlier_wish().unwrap_or_default()
            } else {
                self.ask_line(&format!("For what do you wish{hint}?"))
            };
            let answer = nethack_data::support::util::collapse_spaces(answer.as_bytes());
            let mut answer = String::from_utf8_lossy(&answer).into_owned();
            if answer.starts_with('\x1b') {
                answer.clear();
            } else if answer.eq_ignore_ascii_case("help") {
                self.explain_wishing(MOST_TRIES - tries);
                continue;
            }
            let wish = self
                .read_object_name(Some(answer.as_bytes()))
                .expect("read_object_name() returns no error: every kind of wish is ported");
            match wish {
                Wish::Object(_) | Wish::Denied | Wish::Terrain => break (wish, answer),
                // Declined to make a wish.
                Wish::NoWish => {
                    self.live_log(LOG_WISH, "declined to make a wish");
                    return;
                }
                Wish::Nothing => {
                    self.print_message("Nothing fitting that description exists in the game.");
                    tries += 1;
                    if tries < MOST_TRIES {
                        continue;
                    }
                    self.print_message("That's enough tries!");
                    match self.read_object_name(None) {
                        Ok(wish @ Wish::Object(_)) => break (wish, answer),
                        _ => return, // For safety; should never happen.
                    }
                }
            }
        };
        self.context.remember_wish(&self.options, &text);
        let object = match wish {
            Wish::Object(object) => Some(object),
            _ => None,
        };
        if let Some(object) = object
            && self.objects.get(object).artifact != 0
        {
            // Update artifact bookkeeping.
            self.catalog
                .artifact_origin(&self.objects, object, ONAME_WISH | ONAME_KNOW_ARTI);
        }
        // Upstream bug UB-113 (docs/upstream-bugs.md): a wizard's terrain wish
        // is tallied too, though 5.0.1's fixes say it is not; bug-compatible
        // with C.
        self.tally_wish(&text, object, before);
        let Some(object) = object else {
            return;
        };
        // Only real objects beyond this point.
        let fatal = self.hand_is_petrified_by(object);
        if fatal {
            self.objects.get_mut(object).use_count = 1; // C `wishedfor`.
        }
        let level = self.hero.level;
        let hero = self.hero.position;
        let air = self.topology.is_air_plane(level);
        let verb = if air || self.hero.underwater {
            "slip"
        } else if fatal {
            "materialize"
        } else {
            "drop"
        };
        let what = self.object_name_with_verb(object, Some(verb));
        let what = self.catalog.the_upper(&mut self.program, &what);
        let terrain = self.level.terrain_at(hero.x, hero.y);
        let dropped = if self.hero.swallowed {
            format!("Oops!  {what} out of your reach!")
        } else if air
            || self.topology.is_water_plane(level)
            || (terrain as i8) < Terrain::IronBars as i8
            || terrain as i8 >= Terrain::Ice as i8
        {
            format!("Oops!  {what} away from you!")
        } else if fatal {
            format!("Careful! {what} on the floor!")
        } else {
            format!("Oops!  {what} to the floor!")
        };
        self.hold_another_object(object, Some(&dropped), None);
        self.hero.prayer_timeout += self.rng.range(100, 50); // The gods take notice.
    }

    /// Logs the wish for `text`, which gave `object` if any, and counts it
    /// against the wishless conduct; `before` holds the counts of wishes,
    /// artifact wishes and failed wishes before it.
    /// C: zap.c:tally_wish()
    fn tally_wish(&mut self, text: &str, object: Option<ObjectId>, before: (i64, i64, i64)) {
        use crate::command::chronicle::{ChronicleEvents, LOG_ARTIFACT, LOG_CONDUCT, LOG_WISH};
        // C keeps a flag so that a wish is tallied once; makewish() is its
        // only caller and tallies each wish once, so the flag is left out.
        let (wishes, artifact_wishes, failed_wishes) = before;
        // Artifact wishes are counted by read_object_name().
        let wished_for_artifact = artifact_wishes < self.hero.conduct.artifact_wishes;
        let artifact = if wished_for_artifact {
            LOG_ARTIFACT
        } else {
            ChronicleEvents::empty()
        };
        let wish = match object {
            Some(object) => {
                let name = self.full_object_name(object);
                format!("\"{text}\", got \"{name}\"")
            }
            None => format!("\"{text}\""),
        };
        let his = self.flags.hero_his();
        if self.hero.first_breach(|c| &mut c.wishes) {
            let event = format!("made {his} first wish - {wish}");
            self.live_log(LOG_CONDUCT | LOG_WISH | artifact, &event);
        } else if wished_for_artifact {
            let (whose, first) = if artifact_wishes == 0 {
                (his, " first")
            } else {
                ("an", "")
            };
            let event = format!("made {whose}{first} artifact wish - {wish}");
            self.live_log(LOG_CONDUCT | LOG_WISH | LOG_ARTIFACT, &event);
        } else if wishes < self.hero.conduct.wishes {
            let event = format!("made a wish - {wish}");
            self.live_log(LOG_CONDUCT | LOG_WISH | artifact, &event);
        }
        if failed_wishes < self.hero.conduct.failed_wishes {
            self.live_log(LOG_WISH | artifact, &format!("wish failed for {wish}"));
        }
    }

    /// `monster` grants a wish and is gone.
    /// C: potion.c:mongrantswish()
    pub(crate) fn monster_grants_wish(&mut self, monster: MonsterId) {
        let m = self.monsters.get(monster);
        let (x, y) = (m.position.x, m.position.y);
        let glyph = self.glyph_at(x, y);
        // Remove the monster first in case wish proves to be fatal (blasted by
        // artifact), to keep it out of resulting bones file.
        self.remove_monster(monster);
        // Hide that removal from player--map is visible during wish prompt.
        self.temporary_glyph_at(crate::display::DISP_ALWAYS, glyph as i16);
        self.temporary_glyph_at(x, y);
        self.make_wish();
        self.temporary_glyph_at(crate::display::DISP_END, 0);
    }
}

impl Context {
    /// A wizard-mode player can repeat wish `text` later.
    /// C: zap.c:wish_history_add()
    pub(crate) fn remember_wish(&mut self, options: &Options, text: &str) {
        if !options.wizard_mode {
            return;
        }
        let history = &mut self.loop_state.wish_history;
        let repeated = history.iter().any(|old| {
            text.get(..old.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(old))
        });
        if !repeated {
            history.push(text.to_owned());
            if history.len() > HISTORY_LENGTH {
                history.remove(0);
            }
        }
    }
}

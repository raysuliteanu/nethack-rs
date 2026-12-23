// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from potion.c, do_name.c and end.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Pasi Kallinen, 2018.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Potions (`potion.c`): what troubles the hero's senses, for how long,
//! drinking and dipping.
//! C: potion.c

use crate::end_of_game::{DelayedKiller, Killer};
use crate::game::{Game, ObjectId};
use crate::hero::attributes::TIMEOUT;
use crate::monster::traits::Creature;
use crate::object::inventory::ObjectSuitability;
use crate::tables::ids::*;

mod dipping;
mod drinking;
mod self_changes;

impl Game {
    /// The timeout of property `p`, as C's `HFoo & TIMEOUT`.
    pub(crate) fn intrinsic_timeout_of(&self, p: u8) -> i64 {
        self.hero.properties[p].intrinsic & TIMEOUT
    }

    /// Confuses the hero for `turns` turns, or 0 to stop it.
    /// C: potion.c:make_confused()
    pub(crate) fn make_confused(&mut self, turns: i64, talk: bool) {
        let old = self.hero.properties[CONFUSION].intrinsic;
        let talk = talk && !self.unaware();
        if turns == 0 && old != 0 && talk {
            let how = if self.hallucination() {
                "trippy"
            } else {
                "confused"
            };
            self.you_feel(&format!("less {how} now."));
        }
        if (turns != 0) != (old != 0) {
            self.display_state.update_status = true;
        }
        self.set_intrinsic_timeout(CONFUSION, turns);
    }

    /// Stuns the hero for `turns` turns, or 0 to stop it.
    /// C: potion.c:make_stunned()
    pub(crate) fn make_stunned(&mut self, turns: i64, talk: bool) {
        let old = self.hero.properties[STUNNED].intrinsic;
        let talk = talk && !self.unaware();
        if turns == 0 && old != 0 && talk {
            let how = if self.hallucination() {
                "less wobbly"
            } else {
                "a bit steadier"
            };
            self.you_feel(&format!("{how} now."));
        }
        if turns != 0 && old == 0 && talk {
            if self.hero.steed.is_some() {
                self.you("wobble in the saddle.");
            } else {
                let form = &self.monster_types[self.hero.current_species as usize];
                let verb = form.stagger("stagger");
                self.you(&format!("{verb}..."));
            }
        }
        if (turns != 0) != (old != 0) {
            self.display_state.update_status = true;
        }
        self.set_intrinsic_timeout(STUNNED, turns);
    }

    /// Blinds the hero for `turns` turns, or 0 to stop it.
    /// C: potion.c:make_blinded()
    pub(crate) fn make_blinded(&mut self, turns: i64, talk: bool) {
        let old = self.intrinsic_timeout_of(BLINDED);
        // What it would do, for a hero whose eyewear decides.
        let u_could_see = !self.blind();
        self.set_intrinsic_timeout(BLINDED, i64::from(turns != 0));
        let can_see_now = !self.blind();
        self.set_intrinsic_timeout(BLINDED, old);
        let talk = talk && !self.unaware();
        let hallucinating = self.hallucination();
        // How a change that changes nothing feels.
        let itch = |g: &mut Game, eyes: &str, vision: (&str, &str)| {
            let permanent =
                g.hero.properties[BLINDED].intrinsic & FROMOUTSIDE != 0 || g.hero.roleplay.blind;
            if permanent || !g.creature_type(Creature::Hero).has_eyes() {
                g.strange_feeling(None, None);
            } else if g
                .worn
                .blindfold
                .is_some_and(|b| g.objects.get(b).kind != LENSES)
            {
                let (eyes, verb) = g.eyes_that(eyes);
                g.your(&format!("{eyes} momentarily {verb}."));
            } else {
                let (verb, odd) = vision;
                let now = if hallucinating { odd } else { "normal" };
                g.your(&format!(
                    "vision seems to {verb} for a moment but is {now} now."
                ));
            }
        };
        if can_see_now && !u_could_see {
            if talk {
                if hallucinating {
                    self.print_message("Far out!  Everything is all cosmic again!");
                } else {
                    self.you("can see again.");
                }
            }
        } else if old != 0 && turns == 0 && talk {
            itch(self, "itch", ("brighten", "sadder"));
        }
        if u_could_see && !can_see_now {
            if talk {
                self.print_message(if hallucinating {
                    "Oh, bummer!  Everything is dark!  Help!"
                } else {
                    "A cloud of darkness falls upon you."
                });
            }
            // Before the hero goes blind, note what is under the ball & chain.
            if self.worn.ball.is_some() {
                self.remember_under_ball_and_chain(false);
            }
        } else if old == 0 && turns != 0 && talk {
            itch(self, "twitch", ("dim", "happier"));
        }
        self.set_intrinsic_timeout(BLINDED, turns);
        if u_could_see != can_see_now {
            self.toggle_blindness();
        }
    }

    /// What changes when the hero goes blind or can see again.
    /// C: potion.c:toggle_blindness()
    pub(super) fn toggle_blindness(&mut self) {
        self.display_state.update_status = true;
        self.vision.full_recalc = true;
        self.recalculate_vision(0);
        let has = |g: &Game, p: u8| {
            let p = g.hero.properties[p];
            p.intrinsic != 0 || p.extrinsic != 0
        };
        let warning_blade =
            self.worn.weapon.is_some() && self.hero.properties[WARN_OF_MON].extrinsic & W_WEP != 0;
        if self.blind_telepathy() || has(self, INFRAVISION) || warning_blade {
            self.see_monsters();
        }
        // So that the message when it stops matches the last one.
        if warning_blade {
            self.warning_blade_glows(-1);
        }
        if !self.blind() {
            self.learn_unseen_inventory();
        }
    }

    /// Makes the hero hallucinate for `turns` turns, or 0 to stop it; or,
    /// with `mask`, gives or (`turns` 0) takes resistance to it by worn
    /// things. Whether it changed anything.
    /// C: potion.c:make_hallucinated()
    pub(crate) fn make_hallucinated(&mut self, turns: i64, talk: bool, mask: i64) -> bool {
        let old = self.hero.properties[HALLUC].intrinsic;
        let mut changed = false;
        let talk = talk && !self.unaware();
        let verb = if self.blind() { "feels" } else { "looks" };
        if mask != 0 {
            changed = old != 0;
            let result = &mut self.hero.properties[HALLUC_RES].extrinsic;
            if turns == 0 {
                *result |= mask;
            } else {
                *result &= !mask;
            }
        } else {
            if self.hero.properties[HALLUC_RES].extrinsic == 0 && (old != 0) != (turns != 0) {
                changed = true;
            }
            self.set_intrinsic_timeout(HALLUC, turns);
            if !changed && self.hero.properties[HALLUC].intrinsic == 0 && old != 0 && talk {
                if !self.creature_type(Creature::Hero).has_eyes() {
                    self.strange_feeling(None, None);
                } else if self.blind() {
                    let (eyes, itch) = self.eyes_that("itch");
                    self.your(&format!("{eyes} momentarily {itch}."));
                } else {
                    self.your("vision seems to flatten for a moment but is normal now.");
                }
            }
        }
        if changed {
            self.update_mimicked_food();
            if self.hero.swallowed {
                self.swallowed(false); // Redraw swallow display.
            } else {
                self.see_monsters();
                self.see_objects();
                self.see_traps();
            }
            self.update_inventory();
            self.display_state.update_status = true;
            if talk {
                self.print_message(&if turns == 0 {
                    format!("Everything {verb} SO boring now.")
                } else {
                    format!("Oh wow!  Everything {verb} so cosmic!")
                });
            }
        }
        changed
    }

    /// Deafens the hero for `turns` turns, or 0 to stop it.
    /// C: potion.c:make_deaf()
    pub(crate) fn make_deaf(&mut self, turns: i64, talk: bool) {
        let old = self.hero.properties[DEAF].intrinsic;
        let talk = talk && !self.unaware();
        self.set_intrinsic_timeout(DEAF, turns);
        if (turns != 0) != (old != 0) {
            self.display_state.update_status = true;
            if talk {
                self.you(if old != 0 && !self.deaf() {
                    "can hear again."
                } else {
                    "are unable to hear anything."
                });
            }
        }
    }

    /// Makes the hero's fingers slippery for `turns` turns, or 0 to stop
    /// it.
    /// C: potion.c:make_glib()
    pub(crate) fn make_glib(&mut self, turns: i64) {
        // UB-027: bug-compatible with C, which asks for a new status line
        // only when the fingers stay as they were.
        if self.glib() == (turns != 0) {
            self.display_state.update_status = true;
        }
        self.set_intrinsic_timeout(GLIB, turns);
        if self.worn.gloves.is_some() {
            self.update_inventory();
        }
    }

    /// The name of a monster there is not.
    /// C: do_name.c:bogusmon()
    pub(crate) fn bogus_monster_name(&mut self) -> String {
        self.bogus_monster_name_and_code().0
    }

    /// The name of a monster there is not, and the code in front of it for
    /// what kind of name it is, if any.
    /// C: do_name.c:bogusmon()
    fn bogus_monster_name_and_code(&mut self) -> (String, Option<u8>) {
        const MD_PAD_BOGONS: usize = 20;
        let name = self.random_text_line("bogusmon", MD_PAD_BOGONS, true);
        if name.is_empty() {
            return ("bogon".to_owned(), None);
        }
        match name.strip_prefix(['-', '_', '+', '|', '=']) {
            Some(rest) => (rest.to_owned(), Some(name.as_bytes()[0])),
            None => (name, None),
        }
    }

    /// Remembers that delayed death `prop` would be from `killer`.
    /// C: end.c:delayed_killer()
    pub(crate) fn delayed_killer(&mut self, prop: u8, killer: Killer) {
        self.free_killer(prop);
        self.loop_state.delayed_killers.push(DelayedKiller {
            property: prop,
            proper: matches!(killer, Killer::By(_)),
            name: killer.name().to_owned(),
        });
    }

    /// What delayed death `prop` would be from, if known.
    /// C: end.c:find_delayed_killer()
    pub(crate) fn delayed_killer_of(&self, prop: u8) -> Option<DelayedKiller> {
        self.loop_state
            .delayed_killers
            .iter()
            .find(|k| k.property == prop)
            .cloned()
    }

    /// Forgets the killer of delayed death `prop`.
    /// C: end.c:dealloc_killer()
    pub(crate) fn free_killer(&mut self, prop: u8) {
        self.loop_state
            .delayed_killers
            .retain(|k| k.property != prop);
    }

    /// The hero is turning to slime in `turns` turns, or no longer if 0.
    /// C: potion.c:make_slimed()
    pub(crate) fn make_slimed(&mut self, turns: i64, message: Option<&str>) {
        let was = self.hero.properties[SLIMED].intrinsic != 0;
        self.set_intrinsic_timeout(SLIMED, turns);
        if (turns != 0) != was {
            self.display_state.update_status = true;
            if let Some(message) = message {
                self.print_message(message);
            }
        }
        if self.hero.properties[SLIMED].intrinsic == 0 {
            self.free_killer(SLIMED);
            // Fake appearance is set late in turn-to-slime countdown.
            let hero = &mut self.hero;
            if hero.appearance_type == crate::monster::creation::APPEARANCE_MONSTER
                && hero.appearance == PM_GREEN_SLIME as u32
            {
                hero.appearance_type = crate::monster::creation::APPEARANCE_NOTHING;
                hero.appearance = 0;
            }
        }
    }

    /// Makes the hero sick from `cause` for `turns` turns, or 0 to cure
    /// sickness of kind `kind` (C `SICK_*`).
    /// C: potion.c:make_sick()
    pub(crate) fn make_sick(&mut self, turns: i64, cause: Option<&str>, talk: bool, kind: u32) {
        let old = self.hero.properties[SICK].intrinsic;
        if turns > 0 {
            if self.resists_sickness() {
                return;
            }
            if old == 0 {
                self.you_feel("deathly sick.");
            } else if talk {
                let how = if turns <= old / 2 { "much" } else { "even" };
                self.you_feel(&format!("{how} worse."));
            }
            self.set_intrinsic_timeout(SICK, turns);
            self.hero.sickness_type |= kind;
            self.display_state.update_status = true;
        } else if old != 0 && kind & self.hero.sickness_type != 0 {
            self.hero.sickness_type &= !kind;
            if self.hero.sickness_type != 0 {
                if talk {
                    self.you_feel("somewhat better.");
                }
                self.set_intrinsic_timeout(SICK, old * 2);
            } else {
                if talk {
                    self.you_feel("cured.  What a relief!");
                }
                self.hero.properties[SICK].intrinsic = 0;
            }
            self.display_state.update_status = true;
        }
        let known = self.delayed_killer_of(SICK).is_some();
        if self.hero.properties[SICK].intrinsic != 0 {
            self.exercise(A_CON, false);
            if turns != 0 || old == 0 || !known {
                let cause = cause.unwrap_or_default();
                let killer = if cause == crate::command::wizard_commands::INTRINSIC_COMMAND {
                    Killer::By(cause)
                } else {
                    Killer::An(cause)
                };
                self.delayed_killer(SICK, killer);
            }
        } else {
            self.free_killer(SICK);
        }
    }

    /// Makes the hero vomit in `turns` turns, or 0 to stop it.
    /// C: potion.c:make_vomiting()
    pub(crate) fn make_vomiting(&mut self, turns: i64, talk: bool) {
        let old = self.hero.properties[VOMITING].intrinsic;
        let talk = talk && !self.unaware();
        self.set_intrinsic_timeout(VOMITING, turns);
        self.display_state.update_status = true;
        if turns == 0 && old != 0 && talk {
            self.you_feel("much less nauseated now.");
        }
    }

    /// The hero turns to stone in `turns` turns because of `killer`, or no
    /// longer if 0, saying `msg`.
    /// C: potion.c:make_stoned()
    pub(crate) fn make_stoned(&mut self, turns: i64, msg: Option<&str>, killer: Option<Killer>) {
        let old = self.hero.properties[STONED].intrinsic;
        self.set_intrinsic_timeout(STONED, turns);
        if (turns != 0) != (old != 0) {
            self.display_state.update_status = true;
            if let Some(msg) = msg {
                self.print_message(msg);
            }
        }
        if self.hero.properties[STONED].intrinsic == 0 {
            self.free_killer(STONED);
        } else if old == 0
            && let Some(killer) = killer
        {
            self.delayed_killer(STONED, killer);
        }
    }

    /// A random monster's name, for a hallucinating hero.
    /// C: do_name.c:rndmonnam()
    pub(crate) fn random_monster_name(&mut self) -> String {
        self.random_monster_name_and_code().0
    }

    /// [`Game::random_monster_name`], with a made-up monster's name code.
    /// C: do_name.c:rndmonnam()
    pub(crate) fn random_monster_name_and_code(&mut self) -> (String, Option<u8>) {
        const BOGUSMONSIZE: i32 = 100;
        let name = loop {
            let name = self
                .rng
                .below_on_display_rng(i32::from(SPECIAL_PM) + BOGUSMONSIZE - i32::from(LOW_PM))
                + i32::from(LOW_PM);
            if name >= i32::from(SPECIAL_PM) {
                break name;
            }
            let monster_type = &self.monster_types[name as usize];
            if !monster_type.type_is_proper_name() && monster_type.generation_flags & G_NOGEN == 0 {
                break name;
            }
        };
        if name >= i32::from(SPECIAL_PM) {
            return self.bogus_monster_name_and_code();
        }
        let gender = self.rng.below_on_display_rng(2) as usize;
        let names = &self.monster_types[name as usize].names;
        let name = names[gender].or(names[2]).expect("a name");
        (name.to_owned(), None)
    }

    /// C: potion.c:self_invis_message()
    pub(crate) fn self_invisibility_message(&mut self) {
        let wow = if self.hallucination() {
            "Far out, man!  You"
        } else {
            "Gee!  All of a sudden, you"
        };
        let how = if self.see_invisible() {
            "can see right through yourself"
        } else {
            "can't see yourself"
        };
        self.print_message(&format!("{wow} {how}."));
    }
}

/// Which potion to drink or dip into.
/// C: potion.c:drink_ok()
fn drink_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        None if game.loop_state.allow_other_choice => ObjectSuitability::ExcludeNoninvent,
        Some(o) if game.objects.get(o).class == POTION_CLASS => ObjectSuitability::Suggest,
        _ => ObjectSuitability::Exclude,
    }
}

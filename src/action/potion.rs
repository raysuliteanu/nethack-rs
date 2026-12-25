// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from potion.c and end.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Potions (`potion.c`): what troubles the hero's senses, for how long,
//! drinking and dipping.
//! C: potion.c

use crate::end_of_game::{DelayedKiller, Killer};
use crate::game::{Context, Game, ObjectId};
use crate::monster::traits::Creature;
use crate::object::inventory::ObjectSuitability;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

mod dipping;
mod drinking;
mod self_changes;
pub(crate) mod thrown;

impl Game {
    /// Confuses the hero for `turns` turns, or 0 to stop it.
    /// C: potion.c:make_confused()
    pub(crate) fn make_confused(&mut self, turns: i64, talk: bool) {
        let old = self.hero.properties[CONFUSION].intrinsic;
        let talk = talk && !self.hero.unaware(&self.context);
        if turns == 0 && old != 0 && talk {
            let how = if self.hero.hallucination() {
                "trippy"
            } else {
                "confused"
            };
            self.you_feel(&format!("less {how} now."));
        }
        if (turns != 0) != (old != 0) {
            self.display.state.update_status = true;
        }
        self.hero.set_intrinsic_timeout(CONFUSION, turns);
    }

    /// Stuns the hero for `turns` turns, or 0 to stop it.
    /// C: potion.c:make_stunned()
    pub(crate) fn make_stunned(&mut self, turns: i64, talk: bool) {
        let old = self.hero.properties[STUNNED].intrinsic;
        let talk = talk && !self.hero.unaware(&self.context);
        if turns == 0 && old != 0 && talk {
            let how = if self.hero.hallucination() {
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
                let form = &self.catalog.monster_types[self.hero.current_species.index()];
                let verb = form.stagger("stagger");
                self.you(&format!("{verb}..."));
            }
        }
        if (turns != 0) != (old != 0) {
            self.display.state.update_status = true;
        }
        self.hero.set_intrinsic_timeout(STUNNED, turns);
    }

    /// Blinds the hero for `turns` turns, or 0 to stop it.
    /// C: potion.c:make_blinded()
    pub(crate) fn make_blinded(&mut self, turns: i64, talk: bool) {
        let old = self.hero.intrinsic_timeout_of(BLINDED);
        // What it would do, for a hero whose eyewear decides.
        let u_could_see = !self.hero.blind();
        self.hero
            .set_intrinsic_timeout(BLINDED, i64::from(turns != 0));
        let can_see_now = !self.hero.blind();
        self.hero.set_intrinsic_timeout(BLINDED, old);
        let talk = talk && !self.hero.unaware(&self.context);
        let hallucinating = self.hero.hallucination();
        // How a change that changes nothing feels.
        let itch = |g: &mut Game, eyes: &str, vision: (&str, &str)| {
            let permanent =
                g.hero.properties[BLINDED].intrinsic & FROMOUTSIDE != 0 || g.hero.roleplay.blind;
            if permanent || !g.creature_type(Creature::Hero).has_eyes() {
                g.strange_feeling(None, None);
            } else if g
                .hero_extras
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
            // Before the hero goes blind, note what is under the ball & chain;
            // the chain need not be on the floor, as when falling down the
            // stairs.
            let chain = self.hero_extras.worn.chain;
            if self.hero_extras.worn.ball.is_some()
                && chain.is_some_and(|c| self.objects.get(c).location == crate::object::OBJ_FLOOR)
            {
                self.remember_under_ball_and_chain(false);
            }
        } else if old == 0 && turns != 0 && talk {
            itch(self, "twitch", ("dim", "happier"));
        }
        self.hero.set_intrinsic_timeout(BLINDED, turns);
        if u_could_see != can_see_now {
            self.toggle_blindness();
        }
    }

    /// What changes when the hero goes blind or can see again.
    /// C: potion.c:toggle_blindness()
    pub(super) fn toggle_blindness(&mut self) {
        self.display.state.update_status = true;
        self.display.vision.full_recalc = true;
        self.recalculate_vision(0);
        let has = |g: &Game, p: u8| {
            let p = g.hero.properties[p];
            p.intrinsic != 0 || !p.extrinsic.is_empty()
        };
        let warning_blade = self.hero_extras.worn.weapon.is_some()
            && self.hero.properties[WARN_OF_MON].extrinsic.contains(W_WEP);
        if self.hero.blind_telepathy() || has(self, INFRAVISION) || warning_blade {
            self.see_monsters();
        }
        // So that the message when it stops matches the last one.
        if warning_blade {
            self.warning_blade_glows(-1);
        }
        if !self.hero.blind() {
            self.learn_unseen_inventory();
        }
    }

    /// Makes the hero hallucinate for `turns` turns, or 0 to stop it; or,
    /// with `mask`, gives or (`turns` 0) takes resistance to it by worn
    /// things. Whether it changed anything.
    /// C: potion.c:make_hallucinated()
    pub(crate) fn make_hallucinated(&mut self, turns: i64, talk: bool, mask: WornSlots) -> bool {
        let old = self.hero.properties[HALLUC].intrinsic;
        let mut changed = false;
        let talk = talk && !self.hero.unaware(&self.context);
        let verb = if self.hero.blind() { "feels" } else { "looks" };
        if !mask.is_empty() {
            changed = old != 0;
            let result = &mut self.hero.properties[HALLUC_RES].extrinsic;
            if turns == 0 {
                *result |= mask;
            } else {
                *result &= !mask;
            }
        } else {
            if self.hero.properties[HALLUC_RES].extrinsic.is_empty() && (old != 0) != (turns != 0) {
                changed = true;
            }
            self.hero.set_intrinsic_timeout(HALLUC, turns);
            if !changed && self.hero.properties[HALLUC].intrinsic == 0 && old != 0 && talk {
                if !self.creature_type(Creature::Hero).has_eyes() {
                    self.strange_feeling(None, None);
                } else if self.hero.blind() {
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
            self.display.state.update_status = true;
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
        let talk = talk && !self.hero.unaware(&self.context);
        self.hero.set_intrinsic_timeout(DEAF, turns);
        if (turns != 0) != (old != 0) {
            self.display.state.update_status = true;
            if talk {
                self.you(if old != 0 && !self.hero.deaf() {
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
        if self.hero.glib() == (turns != 0) {
            self.display.state.update_status = true;
        }
        self.hero.set_intrinsic_timeout(GLIB, turns);
        if self.hero_extras.worn.gloves.is_some() {
            self.update_inventory();
        }
    }

    /// The hero is turning to slime in `turns` turns, or no longer if 0.
    /// C: potion.c:make_slimed()
    pub(crate) fn make_slimed(&mut self, turns: i64, message: Option<&str>) {
        let was = self.hero.properties[SLIMED].intrinsic != 0;
        self.hero.set_intrinsic_timeout(SLIMED, turns);
        if (turns != 0) != was {
            self.display.state.update_status = true;
            if let Some(message) = message {
                self.print_message(message);
            }
        }
        if self.hero.properties[SLIMED].intrinsic == 0 {
            self.context.free_killer(SLIMED);
            // Fake appearance is set late in turn-to-slime countdown.
            let hero = &mut self.hero;
            if hero.appearance_type == crate::monster::creation::APPEARANCE_MONSTER
                && hero.appearance == PM_GREEN_SLIME.0 as u32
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
            self.hero.set_intrinsic_timeout(SICK, turns);
            self.hero.sickness_type |= kind;
            self.display.state.update_status = true;
        } else if old != 0 && kind & self.hero.sickness_type != 0 {
            self.hero.sickness_type &= !kind;
            if self.hero.sickness_type != 0 {
                if talk {
                    self.you_feel("somewhat better.");
                }
                self.hero.set_intrinsic_timeout(SICK, old * 2);
            } else {
                if talk {
                    self.you_feel("cured.  What a relief!");
                }
                self.hero.properties[SICK].intrinsic = 0;
            }
            self.display.state.update_status = true;
        }
        let known = self.context.delayed_killer_of(SICK).is_some();
        if self.hero.properties[SICK].intrinsic != 0 {
            self.exercise(A_CON, false);
            if turns != 0 || old == 0 || !known {
                let cause = cause.unwrap_or_default();
                let killer = if cause == crate::command::wizard_commands::INTRINSIC_COMMAND {
                    Killer::By(cause)
                } else {
                    Killer::An(cause)
                };
                self.context.delayed_killer(SICK, killer);
            }
        } else {
            self.context.free_killer(SICK);
        }
    }

    /// Makes the hero vomit in `turns` turns, or 0 to stop it.
    /// C: potion.c:make_vomiting()
    pub(crate) fn make_vomiting(&mut self, turns: i64, talk: bool) {
        let old = self.hero.properties[VOMITING].intrinsic;
        let talk = talk && !self.hero.unaware(&self.context);
        self.hero.set_intrinsic_timeout(VOMITING, turns);
        self.display.state.update_status = true;
        if turns == 0 && old != 0 && talk {
            self.you_feel("much less nauseated now.");
        }
    }

    /// The hero turns to stone in `turns` turns because of `killer`, or no
    /// longer if 0, saying `msg`.
    /// C: potion.c:make_stoned()
    pub(crate) fn make_stoned(&mut self, turns: i64, msg: Option<&str>, killer: Option<Killer>) {
        let old = self.hero.properties[STONED].intrinsic;
        self.hero.set_intrinsic_timeout(STONED, turns);
        if (turns != 0) != (old != 0) {
            self.display.state.update_status = true;
            if let Some(msg) = msg {
                self.print_message(msg);
            }
        }
        if self.hero.properties[STONED].intrinsic == 0 {
            self.context.free_killer(STONED);
        } else if old == 0
            && let Some(killer) = killer
        {
            self.context.delayed_killer(STONED, killer);
        }
    }

    /// C: potion.c:self_invis_message()
    pub(crate) fn self_invisibility_message(&mut self) {
        let wow = if self.hero.hallucination() {
            "Far out, man!  You"
        } else {
            "Gee!  All of a sudden, you"
        };
        let how = if self.hero.see_invisible() {
            "can see right through yourself"
        } else {
            "can't see yourself"
        };
        self.print_message(&format!("{wow} {how}."));
    }
}

impl Context {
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
}

/// Which potion to drink or dip into.
/// C: potion.c:drink_ok()
fn drink_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        None if game.context.loop_state.allow_other_choice => ObjectSuitability::ExcludeNoninvent,
        Some(o) if game.objects.get(o).class == POTION_CLASS => ObjectSuitability::Suggest,
        _ => ObjectSuitability::Exclude,
    }
}

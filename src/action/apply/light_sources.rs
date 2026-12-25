// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from apply.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Lamps, candles, the Candelabrum and lit potions of oil.
//! C: apply.c

use crate::game::{Game, ObjectId};
use crate::object::creation::is_candle;
use crate::object::names::grammar::{plural_suffix, verb_tense};
use nethack_data::support::util::s_suffix;
use nethack_data::tables::ids::*;

impl Game {
    /// Lights lamp or candles `object`, or puts them out.
    /// C: apply.c:use_lamp()
    pub(super) fn use_lamp(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let object_type = o.kind;
        let candle = object_type == TALLOW_CANDLE || object_type == WAX_CANDLE;
        let lamp = match object_type {
            OIL_LAMP | MAGIC_LAMP => Some("lamp"),
            BRASS_LANTERN => Some("lantern"),
            _ => None,
        };
        if o.lit {
            if let Some(lamp) = lamp {
                let whose = self.shopkeeper_your(object);
                let whose = crate::object::names::grammar::capitalized(whose);
                self.print_message(&format!("{whose}{lamp} is now off."));
            } else {
                let name = self.your_object_name(object);
                self.you(&format!("snuff out {name}."));
            }
            self.end_burn(object, true);
            return;
        }
        if self.underwater() {
            self.print_message(if candle {
                "Sorry, fire and water don't mix."
            } else {
                "This is not a diving lamp."
            });
            return;
        }
        if (!candle && o.age == 0) || (object_type == MAGIC_LAMP && o.special == 0) {
            if object_type == BRASS_LANTERN {
                if self.hero.blind() {
                    self.print_message("Nothing seems to happen.");
                } else {
                    self.your("lantern is out of power.");
                }
            } else {
                let name = self.object_name(object);
                self.print_message(&format!("This {name} has no oil."));
            }
            return;
        }
        if o.cursed && self.rng.below(2) == 0 {
            if object_type != BRASS_LANTERN && lamp.is_some() && self.rng.below(3) == 0 {
                let what = self.fingers_or_gloves(true);
                self.print_message_the(&format!("lamp spills and covers your {what} with oil."));
                let n = self.hero.intrinsic_timeout_of(GLIB) + i64::from(self.rng.dice(2, 10));
                self.make_glib(n);
            } else if self.hero.blind() {
                self.print_message("Nothing seems to happen.");
            } else {
                let flickers = self.the_object_with_verb(object, Some("flicker"));
                let dies = self.objects.object_tense(&self.catalog, object, "die");
                self.print_message(&format!("{flickers} for a moment, then {dies}."));
            }
            return;
        }
        match lamp {
            Some(lamp) => {
                self.charge_for_use(object, false);
                let whose = self.shopkeeper_your(object);
                let whose = crate::object::names::grammar::capitalized(whose);
                self.print_message(&format!("{whose}{lamp} is now on."));
            }
            None => {
                let name = self.your_object_name_capitalized(object);
                let whose = String::from_utf8_lossy(&s_suffix(name.as_bytes())).into_owned();
                let flames = plural_suffix(self.objects.get(object).quantity);
                let burn = self.objects.object_tense(&self.catalog, object, "burn");
                let end = if self.hero.blind() { "." } else { " brightly!" };
                self.print_message(&format!("{whose} flame{flames} {burn}{end}"));
                let hero = self.hero.position;
                let o = self.objects.get(object);
                let new =
                    o.age == 20 * i64::from(self.catalog.object_types.types[o.kind.index()].cost);
                if o.unpaid && self.is_costly_spot(hero.x, hero.y) && new {
                    let it = if o.quantity > 1 { "them" } else { "it" };
                    self.verbalize(&format!("You burn {it}, you bought {it}!"));
                    self.bill_dummy_object(object);
                }
            }
        }
        self.begin_burn(object, false);
    }

    /// C: apply.c:use_candelabrum()
    pub(super) fn use_candelabrum(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let (special, cursed, lit) = (o.special, o.cursed, o.lit);
        let s = if special == 1 { "candle" } else { "candles" };
        let blind = self.hero.blind();
        if lit {
            self.you(&format!("snuff the {s}."));
            self.end_burn(object, true);
            return;
        }
        if special <= 0 {
            let name = self.object_name(object);
            self.print_message(&format!("This {name} has no {s}."));
            let candles = self
                .objects
                .object_chain(self.hero_extras.inventory)
                .into_iter()
                .any(|o| is_candle(self.objects.get(o).kind));
            if candles {
                let name = self.object_name(object);
                self.print_message(&format!(
                    "To attach candles, apply them instead of the {name}."
                ));
            }
            return;
        }
        if self.underwater() {
            self.you("cannot make fire under water.");
            return;
        }
        if self.hero.swallowed || cursed {
            if !blind {
                let flicker = verb_tense(Some(s), "flicker");
                let die = verb_tense(Some(s), "die");
                self.print_message_the(&format!("{s} {flicker} for a moment, then {die}."));
            }
            return;
        }
        let name = self.object_name(object);
        if special < 7 {
            let are = verb_tense(Some(s), "are");
            let name = self.catalog.the(&mut self.program, &name);
            self.print_message(&format!("There {are} only {special} {s} in {name}."));
            if !blind {
                let lit = if special == 1 { "It is" } else { "They are" };
                let shines = self.the_object_with_verb(object, Some("shine"));
                self.print_message(&format!("{lit} lit.  {shines} dimly."));
            }
        } else {
            let name = self.catalog.the_upper(&mut self.program, &name);
            let end = if blind { "." } else { " brightly!" };
            self.print_message(&format!("{name}'s {s} burn{end}"));
        }
        let here = self.hero.position;
        if self.level.invocation_position != Some(here)
            || self.level.stairway_at(here.x, here.y).is_some()
        {
            let are = verb_tense(Some(s), "are");
            self.print_message_the(&format!("{s} {are} being rapidly consumed!"));
            // An age of 0 would make the candelabrum impossible to refill.
            let o = self.objects.get_mut(object);
            o.age = (o.age + 1) / 2;
        } else {
            if special == 7 {
                let radiates =
                    self.the_object_with_verb(object, Some(if blind { "radiate" } else { "glow" }));
                self.print_message(&if blind {
                    format!("{radiates} a strange warmth!")
                } else {
                    format!("{radiates} with a strange light!")
                });
            }
            self.objects.get_mut(object).known = true;
        }
        self.begin_burn(object, false);
    }

    /// Lights candles `object`, or attaches them to a candelabrum.
    /// C: apply.c:use_candle()
    pub(super) fn use_candle(&mut self, object: ObjectId) {
        if self.hero.swallowed {
            self.you("don't have enough elbow-room to maneuver.");
            return;
        }
        let holder = self
            .hero_extras
            .carrying(&self.objects, CANDELABRUM_OF_INVOCATION)
            .filter(|&c| self.objects.get(c).special != 7);
        let Some(holder) = holder else {
            self.use_lamp(object);
            return;
        };
        let name = self.your_object_name(object);
        let to = self.your_object_name(holder);
        if self.ask_yes_or_no(&format!("Attach {name} to {to}?")) == b'n' {
            self.use_lamp(object);
            return;
        }
        let special = i64::from(self.objects.get(holder).special);
        let object = if special + self.objects.get(object).quantity > 7 {
            self.split_object(object, 7 - special)
        } else {
            object
        };
        let lamp_was_lit = self.objects.get(object).lit;
        if lamp_was_lit {
            // So that its age is right.
            self.end_burn(object, true);
        }
        let o = self.objects.get(object);
        let (quantity, age) = (o.quantity, o.age);
        let s = if quantity == 1 { "candle" } else { "candles" };
        let more = if special == 0 { "" } else { " more" };
        let name = self.object_name(holder);
        let the = self.catalog.the(&mut self.program, &name);
        self.you(&format!("attach {quantity}{more} {s} to {the}."));
        let h = self.objects.get_mut(holder);
        if special == 0 || h.age > age {
            h.age = age;
        }
        h.special += quantity as i8;
        let (lit, full) = (h.lit, h.special == 7);
        if lit && !lamp_was_lit {
            let ignite = verb_tense(Some(s), "ignite");
            self.print_message_the(&format!("new {s} magically {ignite}!"));
        } else if !lit && lamp_was_lit {
            let go = if quantity > 1 { "They go" } else { "It goes" };
            self.print_message(&format!("{go} out."));
        }
        if quantity < 7 && full {
            let name = self.object_name(holder);
            let the = self.catalog.the_upper(&mut self.program, &name);
            let lit = if lit { " lit" } else { "" };
            self.print_message(&format!("{the} now has seven{lit} candles attached."));
        }
        if lit {
            self.object_merge_light_sources(holder, holder);
        }
        self.use_up_all(object);
        let weight = self.objects.weight(&self.catalog, holder) as u32;
        self.objects.get_mut(holder).weight = weight;
        self.update_inventory();
    }

    /// Lights potion of oil `object`, or puts it out.
    /// C: apply.c:light_cocktail()
    pub(super) fn light_cocktail(&mut self, object: ObjectId) {
        if self.hero.swallowed {
            self.you("don't have enough elbow-room to maneuver.");
            return;
        }
        if self.objects.get(object).lit {
            let quantity = self.objects.get(object).quantity;
            if quantity > 1 {
                self.you(&format!("snuff the {quantity} lit potions."));
            } else {
                self.you("snuff the lit potion.");
            }
            self.end_burn(object, true);
            if self.objects.get(object).worn_mask.is_empty() {
                // It may merge again.
                self.remove_from_inventory(object);
                self.add_to_inventory(object);
            }
            return;
        }
        if self.underwater() {
            self.print_message("There is not enough oxygen to sustain a fire.");
            return;
        }
        let split = self.objects.get(object).quantity > 1;
        let object = if split {
            self.split_object(object, 1)
        } else {
            object
        };
        let your = self.shopkeeper_your(object);
        let is_dim = if self.hero.blind() {
            ""
        } else {
            "  It gives off a dim light."
        };
        self.you(&format!("light {your}potion.{is_dim}"));
        let hero = self.hero.position;
        if self.objects.get(object).unpaid && self.is_costly_spot(hero.x, hero.y) {
            // Normally, we shouldn't both partially and fully charge for an
            // item, but (Yendorian Fuel) Taxes are inevitable...
            self.charge_for_use(object, false);
            self.verbalize("That's in addition to the cost of the potion, of course.");
            self.bill_dummy_object(object);
        }
        self.make_known(POT_OIL);
        self.begin_burn(object, false);
        if split {
            self.extract_object(object);
            self.objects.get_mut(object).no_merge = true;
            let name = self.full_object_name(object);
            let held = self.hold_another_object(object, Some(&format!("You drop {name}!")), None);
            if let Some(object) = held {
                self.objects.get_mut(object).no_merge = false;
            }
        }
    }

    /// Puts out lit `object`.
    /// C: apply.c:snuff_lit()
    pub(crate) fn snuff_lit(&mut self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        let object_type = o.kind;
        if !o.lit {
            return false;
        }
        if matches!(object_type, OIL_LAMP | MAGIC_LAMP | BRASS_LANTERN | POT_OIL) {
            if self.sees_light_go_out(object) {
                let name = self.your_object_name_capitalized(object);
                let go = self.objects.object_tense(&self.catalog, object, "go");
                self.print_message(&format!("{name} {go} out!"));
            }
            self.end_burn(object, true);
            return true;
        }
        self.snuff_candle(object)
    }
}

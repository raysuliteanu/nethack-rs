// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from eat.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Tins: what they hold, opening them and eating from them.
//! C: eat.c

use super::tin_open_ok;
use crate::command::CommandResult;
use crate::command::chronicle::LOG_CONDUCT;
use crate::game::{Game, ObjectId};
use crate::game_loop::OccupationAction;
use crate::object::inventory::Chosen;
use crate::object::names::grammar::plural;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

/// The variety of tin that `text` starts with, or -1, and how long that is.
/// C: eat.c:tin_variety_txt()
pub(crate) fn tin_variety_named(text: &[u8]) -> (i32, usize) {
    TINTXTS
        .iter()
        .position(|(name, _, _)| {
            text.len() > name.len()
                && text[name.len()] == b' '
                && text[..name.len()].eq_ignore_ascii_case(name.as_bytes())
        })
        .map_or((-1, 0), |k| (k as i32, TINTXTS[k].0.len() + 1))
}

/// How a tin was prepared, its nutrition, and whether it is greasy.
/// C: tintxts[]
const TINTXTS: [(&str, i32, bool); 15] = [
    ("rotten", -50, false),
    ("homemade", 50, false),
    ("soup made from", 20, false),
    ("french fried", 40, true),
    ("pickled", 40, false),
    ("boiled", 50, false),
    ("smoked", 50, false),
    ("dried", 55, false),
    ("deep fried", 60, true),
    ("szechuan", 70, false),
    ("broiled", 80, false),
    ("stir fried", 80, true),
    ("sauteed", 95, false),
    ("candied", 100, false),
    ("pureed", 500, false),
];
const HOMEMADE_TIN: i32 = 1;
const SPINACH_TIN: i32 = -1;

impl Game {
    /// Uses up tin `tin`.
    /// C: eat.c:use_up_tin()
    pub(super) fn use_up_tin(&mut self, tin: ObjectId) {
        if self.objects.carried(tin) {
            self.use_up(tin);
        } else {
            self.use_up_count(tin, 1);
        }
        self.context.action.tin.tin = None;
        self.context.action.tin.tin_id = 0;
    }

    /// The hero pays for the tin they opened, if it is a shop's: the one tin.
    /// C: eat.c:costly_tin()
    fn pay_for_tin(&mut self, alteration: crate::shop::goods::Alteration) -> ObjectId {
        let mut tin = self
            .context
            .action
            .tin
            .tin
            .expect("start_tin() sets the tin before it is opened");
        let o = self.objects.get(tin);
        let costly = if self.objects.carried(tin) {
            o.unpaid
        } else {
            self.is_costly_spot(o.position.x, o.position.y) && !o.no_charge
        };
        if costly {
            if o.quantity > 1 {
                tin = self.split_object(tin, 1);
                self.context.action.tin.tin = Some(tin);
                self.context.action.tin.tin_id = self.objects.get(tin).id;
            }
            self.pay_for_alteration(tin, alteration);
        }
        tin
    }

    /// The hero opens the tin they have been opening, and perhaps eats
    /// what is in it.
    /// C: eat.c:consume_tin()
    fn consume_tin(&mut self, message: &str) {
        // A metal eater who has eaten the tin itself can't refuse its contents.
        let eats_metal =
            self.catalog.monster_types[self.hero.current_species.index()].metallivorous();
        let tin = self
            .context
            .action
            .tin
            .tin
            .expect("start_tin() sets the tin before it is opened");
        let r = self.objects.tin_variety(&mut self.rng, tin, false);
        let o = self.objects.get(tin);
        let (cursed, blessed, species) = (o.cursed, o.blessed, o.corpse_species);
        if o.trapped || (cursed && r != HOMEMADE_TIN && self.rng.below(8) == 0) {
            self.body_part_trapped("tin", false);
            let tin = self.pay_for_tin(crate::shop::goods::Alteration::Destroy);
            self.use_up_tin(tin);
            return;
        }
        self.print_message(message);
        let hallucinating = self.hero.hallucination();
        if r == SPINACH_TIN {
            if cursed {
                let color = if self.hero.blind() {
                    String::new()
                } else {
                    format!(
                        " {}",
                        self.hero.hallucination_color(&mut self.rng, Some("green"))
                    )
                };
                self.print_message(&format!("It contains some decaying{color} substance."));
            } else {
                self.print_message("It contains spinach.");
                self.observe_object(tin);
                self.objects.get_mut(tin).known = true;
            }
            if !eats_metal && self.ask_yes_or_no("Eat it?") == b'n' {
                if self.flags.verbose {
                    self.you("discard the open tin.");
                }
                let tin = self.pay_for_tin(crate::shop::goods::Alteration::Open);
                self.use_up_tin(tin);
                return;
            }
            if self.hero.first_breach(|c| &mut c.food) {
                self.live_log(LOG_CONDUCT, "ate for the first time (spinach)");
            }
            if !cursed {
                let who = if hallucinating {
                    "Swee'pea"
                } else if self.hero.properties[FIXED_ABIL].extrinsic.is_empty() {
                    "Popeye"
                } else if self.flags.female {
                    "Olive Oyl"
                } else {
                    "Bluto"
                };
                self.print_message(&format!("This makes you feel like {who}!"));
            }
            self.gain_strength(Some(tin), 0, false);
            let tin = self.pay_for_tin(crate::shop::goods::Alteration::Open);
            let nut = if blessed {
                600
            } else if !cursed {
                400 + self.rng.roll(200)
            } else {
                200 + self.rng.roll(400)
            } + if eats_metal { 5 } else { 0 };
            self.use_up_tin(tin);
            self.less_hungry(nut);
            return;
        }
        if species == i32::from(NON_PM.0) {
            if hallucinating {
                let what = if self.rng.below(2) != 0 {
                    "air elemental souffle"
                } else {
                    "dehydrated water"
                };
                self.print_message(&format!("It's full of {what}."));
            } else {
                self.print_message("It turns out to be empty.");
            }
            self.observe_object(tin);
            self.objects.get_mut(tin).known = true;
            let tin = self.pay_for_tin(crate::shop::goods::Alteration::Open);
            self.use_up_tin(tin);
            if eats_metal {
                self.less_hungry(5);
            }
            return;
        }
        let species = Species(species as i16);
        let name = self.catalog.monster_types[species.index()].names[2]
            .expect("every monster type has a neutral name");
        let chicken = species == PM_COCKATRICE || species == PM_CHICKATRICE;
        let what = if chicken && (hallucinating || self.hero.has_property(STONE_RES)) {
            "chicken".to_owned()
        } else if hallucinating {
            let name = self
                .program
                .random_monster_name(&self.catalog, &mut self.rng);
            plural(&name)
        } else if crate::object::names::formatting::the_unique_monster(
            &self.catalog.monster_types[species.index()],
        ) {
            self.catalog.the(&mut self.program, name)
        } else if self.catalog.monster_types[species.index()].type_is_proper_name() {
            name.to_owned()
        } else {
            plural(name)
        };
        if !eats_metal {
            self.print_message(&format!("It smells like {what}."));
        }
        if !eats_metal && self.ask_yes_or_no("Eat it?") == b'n' {
            if self.flags.verbose {
                self.you("discard the open tin.");
            }
            if !hallucinating {
                self.observe_object(tin);
                self.objects.get_mut(tin).known = true;
            }
            let tin = self.pay_for_tin(crate::shop::goods::Alteration::Open);
            self.use_up_tin(tin);
            return;
        }
        self.context.clear_victual();
        let (how, nut, greasy) = TINTXTS[r as usize];
        self.you(&format!("consume {how} {name}."));
        self.eating_conducts(species);
        self.observe_object(tin);
        self.objects.get_mut(tin).known = true;
        // Charge for one at pre-eating cost.
        let tin = self.pay_for_tin(crate::shop::goods::Alteration::Open);
        self.corpse_pre_effects(species);
        if self.context.action.tin.tin.is_some() {
            self.corpse_post_effects(species);
        }
        if self.context.action.tin.tin.is_none() {
            return;
        }
        let mut gone = false;
        if nut < 0 {
            let n = self.rng.range(15, 10);
            self.make_vomiting(i64::from(n), false);
        } else {
            let mut nut = nut;
            if r == HOMEMADE_TIN {
                nut = nut.min(i32::from(
                    self.catalog.monster_types[species.index()].corpse_nutrition,
                ));
            }
            if eats_metal {
                nut += 5;
            }
            self.use_up_tin(tin);
            gone = true;
            self.less_hungry(nut);
        }
        if greasy {
            let already = self.hero.intrinsic_timeout_of(GLIB);
            let n = self.rng.range(11, 5);
            self.make_glib(already + i64::from(n));
            let what = self.fingers_or_gloves(true);
            let very = if already != 0 { "even more" } else { "very" };
            self.print_message(&format!(
                "Eating {how} food made your {what} {very} slippery."
            ));
        }
        if !gone {
            self.use_up_tin(tin);
        }
    }

    /// Goes on opening a tin, as an occupation: 1 if it is not open yet.
    /// C: eat.c:opentin()
    pub(crate) fn open_tin(&mut self) -> i32 {
        let tin = self
            .context
            .action
            .tin
            .tin
            .expect("start_tin() sets the tin before it is opened");
        if !self.objects.carried(tin) && (!self.object_here(tin) || !self.can_reach_floor(true)) {
            return 0;
        }
        let used = self.context.action.tin.used_time;
        self.context.action.tin.used_time += 1;
        if used >= 50 {
            self.you("give up your attempt to open the tin.");
            return 0;
        }
        if self.context.action.tin.used_time < self.context.action.tin.required_time {
            return 1;
        }
        self.consume_tin("You succeed in opening the tin.");
        0
    }

    /// Starts opening tin `object`.
    /// C: eat.c:start_tin()
    pub(super) fn start_tin(&mut self, object: ObjectId) {
        if self.catalog.monster_types[self.hero.current_species.index()].metallivorous() {
            self.context.action.tin.tin = Some(object);
            self.context.action.tin.tin_id = self.objects.get(object).id;
            self.consume_tin("You bite right into the metal tin...");
            return;
        }
        if self.catalog.monster_types[self.hero.current_species.index()].cant_wield() {
            self.you("cannot handle the tin properly to open it.");
            return;
        }
        let opener = self.hero_extras.worn.weapon.map(|w| {
            let o = self.objects.get(w);
            (w, o.kind, o.blessed, o.cursed)
        });
        let mut message = None;
        let tmp = if self.objects.get(object).blessed {
            let sure = matches!(opener, Some((_, TIN_OPENER, true, _)));
            let tmp = if sure { 0 } else { self.rng.below(2) };
            if tmp == 0 {
                message = Some("The tin opens like magic!");
            } else {
                self.print_message_the("tin seems easy to open.");
            }
            tmp
        } else {
            let tmp = match opener {
                Some((_, TIN_OPENER, blessed, cursed)) => {
                    message = Some("You easily open the tin.");
                    let n = if cursed {
                        3
                    } else if !blessed {
                        2
                    } else {
                        1
                    };
                    Some(self.rng.below(n))
                }
                Some((
                    _,
                    DAGGER | SILVER_DAGGER | ELVEN_DAGGER | ORCISH_DAGGER | ATHAME | KNIFE
                    | STILETTO | CRYSKNIFE,
                    ..,
                )) => Some(3),
                Some((_, PICK_AXE | AXE, ..)) => Some(6),
                _ => None,
            };
            match (tmp, opener) {
                (Some(tmp), Some((w, ..))) => {
                    let name = self.your_object_with_verb(w, None);
                    self.print_message(&format!("Using {name} you try to open the tin."));
                    tmp
                }
                _ => {
                    self.print_message("It is not so easy to open this tin.");
                    if self.hero.glib() {
                        let what = self.fingers_or_gloves(false);
                        self.print_message_the(&format!("tin slips from your {what}."));
                        let mut object = object;
                        if self.objects.get(object).quantity > 1 {
                            object = self.split_object(object, 1);
                        }
                        if self.objects.carried(object) {
                            self.drop_carried(object);
                        } else {
                            self.stack_object(object);
                        }
                        return;
                    }
                    let dexterity = i32::from(self.current_attribute(A_DEX))
                        + i32::from(self.condensed_strength());
                    self.rng.range(1 + 500 / dexterity, 10)
                }
            }
        };
        self.context.action.tin.tin = Some(object);
        self.context.action.tin.tin_id = self.objects.get(object).id;
        if tmp == 0 {
            self.consume_tin(message.expect("every way to open a tin at once says how"));
        } else {
            self.context.action.tin.required_time = tmp;
            self.context.action.tin.used_time = 0;
            self.context
                .set_occupation(OccupationAction::OpenTin, "opening the tin", 0);
        }
    }

    /// Opens a tin with tin opener `object`.
    /// C: eat.c:use_tin_opener()
    pub(in crate::action) fn use_tin_opener(&mut self, object: ObjectId) -> CommandResult {
        if self.hero_extras.carrying(&self.objects, TIN).is_none() {
            self.you("have no tin to open.");
            return CommandResult::OK;
        }
        let mut result = CommandResult::OK;
        if self.hero_extras.worn.weapon != Some(object) {
            let o = self.objects.get(object);
            if o.cursed && o.buc_known {
                let name = self
                    .fit_name(
                        object,
                        "Really wield ?".len(),
                        Game::full_object_name,
                        Game::the_simple_object_name,
                    )
                    .unwrap_or_else(|| "that".to_owned());
                if self.yes_no_quit(&format!("Really wield {name}?")) != b'y' {
                    return CommandResult::OK;
                }
            }
            if !self.wield_tool(object, "use") {
                return CommandResult::OK;
            }
            result = CommandResult::TIME;
        }
        match self.get_object("open", tin_open_ok, false, false) {
            Some(Chosen::Object(tin)) => {
                self.start_tin(tin);
                CommandResult::TIME
            }
            _ => result | CommandResult::CANCEL,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's tin_variety_txt() in eat.c: the variety that starts the text,
    /// in any case, followed by a space; its index and the length
    /// with the space; no match gives -1 and 0.
    #[test]
    fn a_tin_name_starts_with_its_variety() {
        for (text, expected) in [
            ("rotten newt", (0, 7)),
            ("Homemade lichen", (1, 9)),
            ("soup made from jackal", (2, 15)),
            ("FRENCH FRIED dingo", (3, 13)),
            ("deep fried kobold", (8, 11)),
            ("candied jackal", (13, 8)),
            ("pureed spinach", (14, 7)),
            ("rotten", (-1, 0)),
            ("rotten ", (0, 7)),
            ("rottennewt", (-1, 0)),
            ("spinach", (-1, 0)),
            ("fried egg", (-1, 0)),
            ("", (-1, 0)),
        ] {
            assert_eq!(tin_variety_named(text.as_bytes()), expected, "{text:?}");
        }
    }
}

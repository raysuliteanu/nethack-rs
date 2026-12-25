// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from eat.c. The Git history records each
// change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! Eating what is not food: the diets of heroes in other forms, who may live
//! on metal, or burn or dissolve things.
//!
//! C: eat.c

use crate::command::CommandResult;
use crate::game::HeroExtras;
use crate::game::{Game, ObjectId};
use crate::game_loop::OccupationAction;
use crate::object::ObjectStore;
use nethack_data::rng::GameRng;
use nethack_data::tables::ArtifactNumber;
use nethack_data::tables::ObjectTypeId;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

impl Game {
    /// Whether the hero may take `object` in their mouth, without being
    /// blasted.
    /// C: eat.c:doeat()
    pub(super) fn may_eat_artifact(&mut self, object: ObjectId) -> bool {
        if self.objects.carried(object) {
            self.retouch_object(object, false)
        } else {
            self.hero_touches_artifact(object) != crate::object::artifact::ArtifactTouch::Evaded
        }
    }

    /// A rust monster can't stomach rustproof `object`.
    /// C: eat.c:doeat()
    pub(super) fn spit_out_rustproof_object(&mut self, object: ObjectId) {
        self.objects.get_mut(object).erosion_proof_known = true;
        let mut object = object;
        let quantity = self.objects.get(object).quantity;
        if quantity > 1 {
            if self.objects.carried(object) {
                object = self.split_object(object, 1);
            } else {
                self.split_object(object, quantity - 1);
            }
        }
        let name = self.object_name(object);
        self.print_message(&format!("Ulch - that {name} was rustproofed!"));
        // The regurgitated object's rustproofing is gone now.
        self.objects.get_mut(object).erosion_proof = false;
        let turns = self.hero.intrinsic_timeout_of(STUNNED) + i64::from(self.rng.below(10));
        self.make_stunned(turns, true);
        let name = self.object_name(object);
        let the = self.catalog.the(&mut self.program, &name);
        let o = self.objects.get(object);
        let (cursed, worn) = (o.cursed, o.worn_mask);
        if (self.hero_extras.worn.weapon == Some(object) && self.welded(object))
            || (cursed && worn.intersects(W_RING))
        {
            self.set_buc_known(object, true);
            self.you(&format!("spit out {the}."));
            return;
        }
        let hero = self.hero.position;
        let surface = self.surface(hero.x, hero.y);
        self.you(&format!("spit {the} out onto the {surface}."));
        if self.objects.carried(object) {
            if !worn.is_empty() {
                self.remove_worn_item(object);
            }
            self.remove_from_inventory(object);
            self.drop_free(object, false);
        }
        self.stack_object(object);
    }

    /// The hero eats `object`, which takes one move: coping with partly eaten
    /// plate mail would be ridiculous.
    /// C: eat.c:doeat_nonfood()
    pub(super) fn eat_non_food(&mut self, object: ObjectId) -> CommandResult {
        let o = self.objects.get(object);
        let (class, kind, quantity) = (o.class, o.kind, o.quantity);
        let (id, cursed, poisoned) = (o.id, o.cursed, o.poisoned());
        let nutrition = match class {
            // Gold weighs 1 for each 100 pieces, so gold and non-gold is
            // consistent.
            COIN_CLASS => (quantity / 100).min(2000) as i32,
            BALL_CLASS | CHAIN_CLASS => self.objects.weight(&self.catalog, object),
            _ if kind == SCR_MAIL => 0,
            // This is usually weight anyway.
            _ => i32::from(self.catalog.object_types.types[kind.index()].nutrition),
        };
        let satiated = self.hero.hunger_state == SATIATED;
        let meal = &mut self.context.action.meal;
        meal.required_time = 1;
        meal.piece = Some(object);
        meal.piece_id = id;
        meal.used_time = 0;
        meal.can_choke = satiated;
        meal.nutrition_modifier = nutrition;
        meal.eating = true; // Needed for less_hungry().
        let mut logged = self.hero.first_breach(|c| &mut c.food);
        if logged {
            let what = self.food_name(object, false);
            let text = format!("ate for the first time ({what})");
            self.live_log(crate::command::chronicle::LOG_CONDUCT, &text);
        }
        let material = self.catalog.object_types.types[kind.index()].material;
        if matches!(material, LEATHER | BONE | DRAGON_HIDE | WAX) {
            if self.hero.first_breach(|c| &mut c.unvegan) && !logged {
                self.log_animal_product(object);
                logged = true;
            }
            if material != WAX {
                if self.hero.conduct.unvegetarian == 0 && !logged {
                    self.log_meat(object, "meat by-products");
                }
                self.violated_vegetarian();
            }
        }
        let mut delicious = kind != SCR_MAIL;
        if cursed {
            self.rotten_food(object);
            delicious = false;
        } else if material == PAPER {
            delicious = false;
        }
        if class == WEAPON_CLASS && poisoned {
            self.print_message("Ecch - that must have been poisonous!");
            if self.hero.has_property(POISON_RES) {
                self.you("seem unaffected by the poison.");
            } else {
                // Both are arguments of one C call (UB-022).
                let (strength, damage) = if nethack_data::rng::C_ARGS_RIGHT_TO_LEFT {
                    let damage = self.rng.roll(15);
                    (self.rng.roll(4), damage)
                } else {
                    let strength = self.rng.roll(4);
                    (strength, self.rng.roll(15))
                };
                let name = self.object_name(object);
                self.poison_strength_damage(strength, damage, &name);
            }
        } else if delicious {
            let o = self.objects.get(object);
            let unique = ArtifactNumber(i16::from(o.artifact)) < ART_ORB_OF_DETECTION
                && self.object_is_proper_name(object);
            let this = if unique { "" } else { "This " };
            let name = if class == COIN_CLASS {
                self.food_word(object).to_owned()
            } else {
                self.singular(object, Game::object_name)
            };
            self.print_message(&format!("{this}{name} is delicious!"));
        }
        self.digest_non_food(object);
        CommandResult::TIME
    }

    /// What eating `object` gives, and does.
    /// C: eat.c:eatspecial()
    fn digest_non_food(&mut self, object: ObjectId) {
        // less_hungry() wants an occupation to handle choke messages
        // correctly.
        self.context
            .set_occupation(OccupationAction::Eat, "eating non-food", 0);
        self.less_hungry(self.context.action.meal.nutrition_modifier);
        self.context.loop_state.occupation = None;
        self.context.clear_victual();
        let o = self.objects.get(object);
        let (class, kind, quantity) = (o.class, o.kind, o.quantity);
        let (blessed, cursed) = (o.blessed, o.cursed);
        if class == COIN_CLASS {
            if self.objects.carried(object) {
                self.use_up_all(object);
            } else {
                self.use_up_count(object, quantity);
            }
            self.guard_sees_crime(crate::monster::vault::GoldCrime::Eaten);
            return;
        }
        if self.catalog.object_types.types[kind.index()].material == PAPER {
            let mark = if blessed { '!' } else { '.' };
            let yum = class == SCROLL_CLASS
                && self.catalog.object_types.description(kind.index()) == Some("YUM YUM");
            if kind == SCR_MAIL {
                self.print_message("This junk mail is less than satisfying.");
            } else if kind == SCR_SCARE_MONSTER {
                // To eat a scroll, hero is currently polymorphed.
                self.print_message(&format!("Yuck{mark}"));
            } else if yum {
                self.print_message(&format!("Yum{mark}"));
            } else {
                self.print_message("Needs salt...");
            }
        }
        match class {
            POTION_CLASS => {
                // drink_potion() uses up one.
                self.objects.get_mut(object).quantity += 1;
                self.drink_potion(object);
            }
            RING_CLASS | AMULET_CLASS => self.eat_accessory(object),
            _ if kind == LEASH && self.objects.get(object).corpse_species != 0 => {
                self.release_leash(object);
            }
            _ => {}
        }
        if kind == TRIDENT && !cursed {
            // Sugarless chewing gum which used to be heavily advertised on TV.
            self.print_message(if self.hero.hallucination() {
                "Four out of five dentists agree."
            } else {
                "That was pure chewing satisfaction!"
            });
            self.exercise(A_WIS, true);
        }
        if kind == FLINT && !cursed {
            // Chewable vitamin for kids based on "The Flintstones" TV cartoon.
            self.print_message("Yabba-dabba delicious!");
            self.exercise(A_CON, true);
        }
        let w = &self.hero_extras.worn;
        let mask = if quantity != 1 {
            WornSlots::empty()
        } else if w.weapon == Some(object) {
            W_WEP
        } else if w.quiver == Some(object) {
            W_QUIVER
        } else if w.swap_weapon == Some(object) {
            W_SWAPWEP
        } else {
            WornSlots::empty()
        };
        if !mask.is_empty() {
            self.weapon_slot_gone(mask);
        }
        if self.hero_extras.worn.ball == Some(object) {
            self.unpunish();
        }
        if self.hero_extras.worn.chain == Some(object) {
            self.unpunish(); // But no using it up!
            return;
        }
        if self.objects.carried(object) {
            self.use_up(object);
        } else {
            self.use_up_count(object, 1);
        }
    }

    /// C: eat.c:accessory_has_effect()
    fn accessory_has_effect(&mut self, object: ObjectId) {
        let what = if self.objects.get(object).class == RING_CLASS {
            "ring"
        } else {
            "amulet"
        };
        self.print_message(&format!(
            "Magic spreads through your body as you digest the {what}."
        ));
    }

    /// The hero eats ring or amulet `object`, whose power they may keep.
    /// C: eat.c:eataccessory()
    fn eat_accessory(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let (kind, class, special) = (o.kind, o.class, i32::from(o.special));
        let property = self.catalog.object_types.types[kind.index()].property;
        let before = self.hero.properties[property].intrinsic;
        if self.hero_extras.worn.left_ring == Some(object)
            || self.hero_extras.worn.right_ring == Some(object)
        {
            self.ring_off(object, true);
            if self.hero.hit_points <= 0 {
                return; // Died from sink fall.
            }
        }
        self.observe_object(object);
        self.objects.get_mut(object).known = true; // By taste.
        if self.rng.below(if class == RING_CLASS { 3 } else { 5 }) != 0 {
            return;
        }
        match kind {
            RIN_ADORNMENT | RIN_GAIN_STRENGTH | RIN_GAIN_CONSTITUTION => {
                let attribute = match kind {
                    RIN_ADORNMENT => A_CHA,
                    RIN_GAIN_STRENGTH => A_STR,
                    _ => A_CON,
                };
                self.accessory_has_effect(object);
                if self.adjust_attribute(attribute, special, -1) {
                    self.make_known(kind);
                }
            }
            RIN_INCREASE_ACCURACY => {
                self.accessory_has_effect(object);
                let bonus = i32::from(self.hero.to_hit_bonus);
                self.hero.to_hit_bonus = self.hero_extras.bounded_increase(
                    &self.objects,
                    &mut self.rng,
                    bonus,
                    special,
                    kind,
                ) as i8;
            }
            RIN_INCREASE_DAMAGE => {
                self.accessory_has_effect(object);
                let bonus = i32::from(self.hero.damage_bonus);
                self.hero.damage_bonus = self.hero_extras.bounded_increase(
                    &self.objects,
                    &mut self.rng,
                    bonus,
                    special,
                    kind,
                ) as i8;
            }
            RIN_PROTECTION | AMULET_OF_GUARDING => {
                self.accessory_has_effect(object);
                self.hero.properties[PROTECTION].intrinsic |= FROMOUTSIDE;
                // Fixed amount for amulet.
                let more = if kind == RIN_PROTECTION { special } else { 2 };
                let blessed = self.hero.divine_protection;
                self.hero.divine_protection = self.hero_extras.bounded_increase(
                    &self.objects,
                    &mut self.rng,
                    blessed,
                    more,
                    kind,
                );
                self.display.state.update_status = true;
            }
            RIN_FREE_ACTION => {
                // Give sleep resistance instead.
                if self.hero.properties[SLEEP_RES].intrinsic & FROMOUTSIDE == 0 {
                    self.accessory_has_effect(object);
                }
                if !self.hero.has_property(SLEEP_RES) {
                    self.you_feel("wide awake.");
                }
                self.hero.properties[SLEEP_RES].intrinsic |= FROMOUTSIDE;
            }
            AMULET_OF_CHANGE => {
                self.accessory_has_effect(object);
                self.make_known(kind);
                self.change_sex();
                let how = if self.flags.female {
                    "feminine"
                } else {
                    "masculine"
                };
                self.you(&format!("are suddenly very {how}!"));
                self.display.state.update_status = true;
            }
            AMULET_OF_UNCHANGING => {
                // Un-change: it's a pun.
                if !self.hero.unchanging() && self.hero.is_polymorphed() {
                    self.accessory_has_effect(object);
                    self.make_known(kind);
                    self.return_to_own_form();
                }
            }
            // Bad idea! No message--this gives no permanent effect.
            AMULET_OF_STRANGULATION => self.choke(Some(object)),
            AMULET_OF_RESTFUL_SLEEP => {
                // Another bad idea!
                let sleep_turns = i64::from(self.rng.roll(100));
                let timeout = crate::hero::attributes::TIMEOUT;
                let old = self.hero.properties[SLEEPY].intrinsic & timeout;
                if self.hero.properties[SLEEPY].intrinsic & FROMOUTSIDE == 0 {
                    self.accessory_has_effect(object);
                }
                let sleepy = &mut self.hero.properties[SLEEPY].intrinsic;
                *sleepy |= FROMOUTSIDE;
                // Might also be wearing one; use shorter of two timeouts.
                if sleep_turns < old || old == 0 {
                    *sleepy = (*sleepy & !timeout) | sleep_turns;
                }
            }
            RIN_SUSTAIN_ABILITY
            | AMULET_OF_LIFE_SAVING
            | AMULET_OF_FLYING
            | AMULET_OF_REFLECTION => {}
            _ if property == 0 => {}
            _ => self.keep_accessory_property(object, kind, property, before),
        }
    }

    /// The hero keeps `property`, of eaten ring or amulet `object`.
    /// C: eat.c:eataccessory()
    fn keep_accessory_property(
        &mut self,
        object: ObjectId,
        kind: ObjectTypeId,
        property: u8,
        before: i64,
    ) {
        if self.hero.properties[property].intrinsic & FROMOUTSIDE == 0 {
            self.accessory_has_effect(object);
        }
        self.hero.properties[property].intrinsic |= FROMOUTSIDE;
        let hero = self.hero.position;
        match kind {
            RIN_SEE_INVISIBLE => {
                self.set_mimic_blocking();
                self.see_monsters();
                let you = &self.catalog.monster_types[self.hero.current_species.index()];
                if self.hero.hero_invisible()
                    && before == 0
                    && self.hero.properties[SEE_INVIS].extrinsic.is_empty()
                    && !you.perceives()
                    && !self.hero.blind()
                {
                    self.update_location(hero.x, hero.y);
                    self.print_message("Suddenly you can see yourself.");
                    self.make_known(kind);
                }
            }
            RIN_INVISIBILITY => {
                let invisible = self.hero.properties[INVIS];
                if before == 0
                    && invisible.extrinsic.is_empty()
                    && invisible.blocked.is_empty()
                    && !self.hero.see_invisible()
                    && !self.hero.blind()
                {
                    self.update_location(hero.x, hero.y);
                    let how = if self.hero.hallucination() {
                        "normal"
                    } else {
                        "strange"
                    };
                    self.your(&format!("body takes on a {how} transparency..."));
                    self.make_known(kind);
                }
            }
            RIN_PROTECTION_FROM_SHAPE_CHAN => self.freeze_shape_changers(),
            RIN_LEVITATION => {
                // Not for good.
                self.hero.properties[LEVITATION].intrinsic = before;
                if !self.hero.levitation() {
                    self.float_up();
                    let turns = self.rng.dice(10, 20);
                    self.hero
                        .increment_intrinsic_timeout(LEVITATION, i64::from(turns));
                    self.make_known(kind);
                }
            }
            _ => {}
        }
    }
}

impl HeroExtras {
    /// Bonus `old` after eating a ring of type `kind` that is good for
    /// `increase`: the higher it is, the less it grows.
    /// C: eat.c:bounded_increase()
    fn bounded_increase(
        &self,
        objects: &ObjectStore,
        rng: &mut GameRng,
        old: i32,
        increase: i32,
        kind: ObjectTypeId,
    ) -> i32 {
        // Don't include any amount coming from worn rings (except for
        // protection, which is kept elsewhere).
        let worn: i32 = [self.worn.right_ring, self.worn.left_ring]
            .into_iter()
            .flatten()
            .map(|r| objects.get(r))
            .filter(|r| r.kind == kind && kind != RIN_PROTECTION)
            .map(|r| i32::from(r.special))
            .sum();
        let own = old - worn;
        let (size, more) = (own.abs(), increase.abs());
        let sign = increase.signum();
        let increase = if more == 0 || own.signum() != sign || size + more < 10 {
            increase
        } else if size + more < 20 {
            let more = rng.roll(more);
            sign * if size + more < 10 { 10 - size } else { more }
        } else if size + more < 40 {
            let more = i32::from(rng.below(more) != 0);
            sign * if size + more < 20 {
                rng.roll(20 - size)
            } else {
                more
            }
        } else {
            0 // No further increase allowed via this method.
        };
        old + increase
    }
}

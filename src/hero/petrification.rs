// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from trap.c, timeout.c, pickup.c, do_wear.c,
// wield.c, invent.c and uhitm.c. The Git history records each change and its
// date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2009.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! How the hero turns to stone, at once or slowly.
//!
//! C: trap.c
//! C: timeout.c
//! C: pickup.c
//! C: do_wear.c
//! C: wield.c
//! C: invent.c

use crate::dungeon::level::cell_index;
use crate::end_of_game::{Death, Killer};
use crate::game::Catalog;
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::body_parts::HAND;
use crate::monster::names::species_name;
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use crate::object::names::formatting::{CXN_ARTICLE, CXN_PFX_THE, CXN_SINGULAR};
use crate::object::names::grammar::an;
use nethack_data::tables::ids::*;

impl Game {
    /// Whether touching `object` with the hand petrifies the hero.
    pub(crate) fn hand_is_petrified_by(&self, object: ObjectId) -> bool {
        self.hero_extras.worn.gloves.is_none()
            && self.objects.is_petrifying_corpse(&self.catalog, object)
            && !self.resists_stoning(Creature::Hero)
    }

    /// The hero turns to stone at once, because of `cause`, unless they resist.
    /// C: trap.c:instapetrify()
    pub(crate) fn petrify_hero(&mut self, cause: &str) {
        if self.resists_stoning(Creature::Hero) {
            return;
        }
        if self.stone_makes_golem() {
            return;
        }
        self.urgent_message("You turn to stone...");
        self.hero_dies(Death::Petrified, Killer::By(cause));
    }

    /// Monster `monster` starts turning the hero to stone: whether it does.
    /// C: uhitm.c:do_stone_u()
    pub(crate) fn monster_starts_petrifying_hero(&mut self, monster: MonsterId) -> bool {
        if self.hero.properties[STONED].intrinsic != 0 || self.resists_stoning(Creature::Hero) {
            return false;
        }
        if self.stone_makes_golem() {
            return false;
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        let female = self.monsters.get(monster).female;
        let name = species_name(&t, female);
        if !t.generation_flags.intersects(G_UNIQ) {
            self.make_stoned(5, None, Some(Killer::An(name)));
        } else if t.type_is_proper_name() {
            self.make_stoned(5, None, Some(Killer::By(name)));
        } else {
            let name = self.catalog.the(&mut self.program, name);
            self.make_stoned(5, None, Some(Killer::By(&name)));
        }
        true
    }

    /// The hero turns to stone a little more.
    /// C: timeout.c:stoned_dialogue()
    pub(crate) fn petrification_advances(&mut self) {
        let turns = self.hero.intrinsic_timeout_of(STONED);
        let no_limbs = self.creature_type(Creature::Hero).has_no_limbs();
        let limbs = if no_limbs { "extremities" } else { "limbs" };
        let message = match turns {
            5 => "You are slowing down.".to_owned(),
            4 => format!("Your {limbs} are stiffening."),
            3 => format!("Your {limbs} have turned to stone."),
            2 => "You have turned to stone.".to_owned(),
            1 => "You are a statue.".to_owned(),
            _ => String::new(),
        };
        if !message.is_empty() {
            self.urgent_message(&message);
        }
        match turns {
            5 => {
                self.hero.properties[FAST].intrinsic = 0;
                if self.context.multi_turn > 0 {
                    self.set_multi_turn(0);
                }
            }
            4 => {
                // Just one move left to save oneself so quit fiddling around;
                // don't stop attempt to eat tin--might be lizard or acidic.
                if !self.popeye_hopes(STONED) {
                    self.stop_occupation();
                }
                if self.context.multi_turn > 0 {
                    self.set_multi_turn(0);
                }
            }
            3 => {
                self.stop_occupation();
                self.set_multi_turn(-3); // Can't move anymore.
                self.context.loop_state.multi_reason = Some("getting stoned".to_owned());
                self.context.loop_state.can_move_message = Some("You can move again.".to_owned());
                // "Your limbs have turned to stone" so terminate wounded legs.
                if self.hero.has_property(WOUNDED_LEGS) && self.hero.steed.is_none() {
                    self.heal_legs(2);
                }
            }
            2 => {
                let deaf = self.hero.intrinsic_timeout_of(DEAF);
                if deaf > 0 && deaf < 5 {
                    self.hero.set_intrinsic_timeout(DEAF, 5);
                }
                // If also vomiting or turning into slime, stop those.
                if self.hero.properties[VOMITING].intrinsic != 0 {
                    self.make_vomiting(0, false);
                }
                if self.hero.properties[SLIMED].intrinsic != 0 {
                    self.make_slimed(0, None);
                }
            }
            _ => {}
        }
        self.exercise(A_DEX, false);
    }

    /// A falling hero touches the corpse they wield.
    pub(crate) fn self_touch(&mut self) {
        self.self_touch_as("Falling, you");
    }

    /// `who` ("Falling, you") touches the corpse that the hero wields.
    /// C: trap.c:selftouch()
    pub(crate) fn self_touch_as(&mut self, who: &str) {
        let Some(weapon) = self
            .hero_extras
            .worn
            .weapon
            .filter(|&w| self.objects.is_petrifying_corpse(&self.catalog, w))
        else {
            return;
        };
        if self.resists_stoning(Creature::Hero) {
            return;
        }
        let name = self.objects.object_monster_name(&self.catalog, weapon);
        self.print_message(&format!("{who} touch the {name} corpse."));
        let cause = format!("{} corpse", an(name));
        self.petrify_hero(&cause);
    }

    /// The hero touches `object` with the hand, which is fatal for a
    /// cockatrice's corpse: whether it was, if they live on.
    /// C: pickup.c:fatal_corpse_mistake()
    /// C: pickup.c:u_safe_from_fatal_corpse()
    pub(crate) fn fatal_corpse_mistake(&mut self, object: ObjectId) -> bool {
        if !self.hand_is_petrified_by(object) {
            return false;
        }
        if self.stone_makes_golem() {
            let messages = self.interface.windows.message;
            self.window.display_window(messages, false); // --More--
            return false;
        }
        let what =
            self.objects
                .corpse_name(&self.catalog, object, None, CXN_SINGULAR | CXN_ARTICLE);
        self.print_message(&format!("Touching {what} is a fatal mistake."));
        let cause = self.killer_object_name(object);
        self.petrify_hero(&cause);
        true
    }

    /// The hero tries to wield `object` with bare hands.
    /// C: wield.c:cant_wield_corpse()
    pub(crate) fn wield_corpse_bare_handed(&mut self, object: ObjectId) {
        if !self.hand_is_petrified_by(object) {
            return;
        }
        let what = self
            .objects
            .corpse_name(&self.catalog, object, None, CXN_PFX_THE);
        let hands = crate::object::names::grammar::plural(self.hero.body_part(&self.catalog, HAND));
        self.you(&format!("wield {what} in your bare {hands}."));
        let cause = self.killer_object_name(object);
        self.petrify_hero(&format!("wielding {cause} bare-handed"));
    }

    /// The hero, wielding `object`, has lost what protected them from it: the
    /// armor `how`, taken off on purpose if `voluntary`, or a resistance that
    /// ran out.
    /// C: do_wear.c:wielding_corpse()
    pub(crate) fn wielded_corpse_petrifies(
        &mut self,
        object: Option<ObjectId>,
        how: Option<ObjectId>,
        voluntary: bool,
    ) {
        let Some(object) = object.filter(|&o| self.hand_is_petrified_by(o)) else {
            return;
        };
        let gloves = how.is_some_and(|h| {
            let kind = self.objects.get(h).kind.index();
            self.catalog.object_types.types[kind].subtype == ARM_GLOVES
        });
        let verb = if gloves { "now wield" } else { "are wielding" };
        let what = self
            .objects
            .corpse_name(&self.catalog, object, None, CXN_ARTICLE);
        let hands = crate::object::names::grammar::plural(self.hero.body_part(&self.catalog, HAND));
        self.you(&format!("{verb} {what} in your bare {hands}."));
        let loss = match how {
            Some(armor) => {
                let verb = if voluntary { "removing" } else { "losing" };
                let name = if gloves {
                    self.armor_simple_name(armor)
                } else {
                    self.simple_object_names(armor).replacen("set of ", "", 1)
                };
                format!("{verb} {name}")
            }
            None => "resistance timing out".to_owned(),
        };
        let cause = self.killer_object_name(object);
        self.petrify_hero(&format!("{loss} while wielding {cause}"));
    }

    /// A blind hero who feels around (`x`, `y`) may touch a cockatrice corpse
    /// bare-handed.
    pub(crate) fn feel_for_cockatrice(&mut self, x: i16, y: i16) {
        let head = self.level.objects_at[cell_index(x, y)];
        for object in self.objects.next_here_chain(head) {
            self.feel_cockatrice(object);
        }
    }

    /// Whether a blind hero feeling `object` would turn to stone.
    /// C: invent.c:will_feel_cockatrice()
    pub(crate) fn will_feel_cockatrice(&self, object: ObjectId) -> bool {
        self.hero.blind() && self.hand_is_petrified_by(object)
    }

    /// The hero, if blind, feels `object`.
    /// C: invent.c:feel_cockatrice()
    pub(crate) fn feel_cockatrice(&mut self, object: ObjectId) {
        if self.will_feel_cockatrice(object) {
            self.petrified_by_touching(object);
        }
    }

    /// The hero handles `object` and, if it petrifies their hand, turns to
    /// stone.
    /// C: invent.c:feel_cockatrice(), with `force_touch`
    pub(super) fn touch_cockatrice(&mut self, object: ObjectId) {
        if self.hand_is_petrified_by(object) {
            self.petrified_by_touching(object);
        }
    }

    /// C: invent.c:feel_cockatrice()
    fn petrified_by_touching(&mut self, object: ObjectId) {
        let what = self
            .objects
            .corpse_name(&self.catalog, object, None, CXN_PFX_THE);
        if self.becomes_golem_when_stoned(Creature::Hero) {
            let hands =
                crate::object::names::grammar::plural(self.hero.body_part(&self.catalog, HAND));
            self.you(&format!("touched {what} with your bare {hands}."));
        } else {
            self.print_message(&format!("Touching {what} is a fatal mistake..."));
        }
        // Normalize body shape here; hand, not body_part(HAND).
        let cause = self.killer_object_name(object);
        self.petrify_hero(&format!("touching {cause} bare-handed"));
    }
}

impl ObjectStore {
    /// Whether `object` is a corpse that turns whoever touches it to stone.
    pub(crate) fn is_petrifying_corpse(&self, catalog: &Catalog, object: ObjectId) -> bool {
        let o = self.get(object);
        o.kind == CORPSE && catalog.monster_types[o.corpse_species as usize].touch_petrifies()
    }
}

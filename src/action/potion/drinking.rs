// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from potion.c, apply.c, zap.c, wizard.c,
// objnam.c, dungeon.c and stairs.c. The Git history records each change and
// its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2013.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Robert Patrick Rankin, 2016.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) 2024 by Pasi Kallinen
// NetHack may be freely redistributed.  See license for details.

//! Drinking potions, and breathing their vapors.
//! C: potion.c
//! C: apply.c
//! C: zap.c
//! C: wizard.c
//! C: objnam.c
//! C: dungeon.c
//! C: stairs.c

use super::drink_ok;
use crate::action::eat::SICK_ALL;
use crate::command::CommandResult;
use crate::dungeon::level::Terrain;
use crate::game::Catalog;
use crate::game::Context;
use crate::game::{Game, Hero, ObjectId};
use crate::hero::attributes::TIMEOUT;
use crate::monster::traits::Creature;
use crate::object::inventory::Chosen;
use nethack_data::support::coord::Coord;
use nethack_data::tables::SpeciesStatus;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

/// How a potion's effects showed; C keeps these in `gp.potion_nothing`
/// and `gp.potion_unkn`.
#[derive(Clone, Copy, Debug, Default)]
struct PotionFeedback {
    /// Nothing much happened.
    nothing: i32,
    /// The effect did not say what the potion is.
    /// C: gp.potion_unkn
    unidentified: i32,
}

// Drinking.
impl Game {
    /// The `q` command.
    /// C: potion.c:dodrink()
    pub(crate) fn drink_command(&mut self) -> CommandResult {
        if self.hero.properties[STRANGLED].intrinsic != 0 {
            self.print_message("If you can't breathe air, how can you drink liquid?");
            return CommandResult::OK;
        }
        self.context.loop_state.allow_other_choice = false;
        if !self.options.instance_flags.menu_requested {
            let here = self
                .level
                .terrain_at(self.hero.position.x, self.hero.position.y);
            // Is there a fountain to drink from here? Or a kitchen sink? Not as
            // low as floor level but similar restrictions apply.
            if here == Terrain::Fountain && self.can_reach_floor(false) {
                if self.ask_yes_or_no("Drink from the fountain?") == b'y' {
                    self.drink_from_fountain();
                    return CommandResult::TIME;
                }
                self.context.loop_state.allow_other_choice = true;
            }
            if here == Terrain::Sink && self.can_reach_floor(false) {
                if self.ask_yes_or_no("Drink from the sink?") == b'y' {
                    self.drink_from_sink();
                    return CommandResult::TIME;
                }
                self.context.loop_state.allow_other_choice = true;
            }
            // Or are you surrounded by water?
            if self.underwater() && !self.hero.swallowed {
                if self.ask_yes_or_no("Drink the water around you?") == b'y' {
                    self.print_message("Do you know what lives in this water?");
                    return CommandResult::TIME;
                }
                self.context.loop_state.allow_other_choice = true;
            }
        }
        let chosen = self.get_object("drink", drink_ok, false, false);
        self.context.loop_state.allow_other_choice = false;
        let Some(Chosen::Object(mut object)) = chosen else {
            return CommandResult::CANCEL;
        };
        if !self.objects.get(object).worn_mask.is_empty() {
            if self.objects.get(object).quantity > 1 {
                object = self.split_object(object, 1);
                self.objects.get_mut(object).worn_mask = WornSlots::empty();
            } else {
                self.remove_worn_item(object);
            }
        }
        self.objects.get_mut(object).in_use = true;
        let object_type = self.objects.get(object).kind;
        let occupant = match self.catalog.object_types.description(object_type.index()) {
            Some("milky") => Some(PM_GHOST),
            Some("smoky") => Some(PM_DJINNI),
            _ => None,
        };
        if let Some(species) = occupant {
            const G_GONE: SpeciesStatus = SpeciesStatus::from_bits_retain(0x03);
            let v = &self.catalog.monster_vitals[species.index()];
            let chance = 13 + 2 * i32::from(v.born);
            if !v.flags.intersects(G_GONE) && self.rng.below(chance) == 0 {
                if species == PM_GHOST {
                    self.ghost_appears();
                } else {
                    self.djinni_appears(object);
                }
                self.use_up(object);
                return CommandResult::TIME;
            }
        }
        self.drink_potion(object)
    }

    /// The hero drinks potion `object`.
    /// C: potion.c:dopotion()
    pub(in crate::action) fn drink_potion(&mut self, object: ObjectId) -> CommandResult {
        self.objects.get_mut(object).in_use = true;
        let mut feedback = PotionFeedback::default();
        if let Some(result) = self.potion_effects(object, &mut feedback) {
            return result;
        }
        if feedback.nothing != 0 {
            feedback.unidentified += 1;
            let how = if self.hero.hallucination() {
                "normal"
            } else {
                "peculiar"
            };
            self.you(&format!(
                "have a {how} feeling for a moment, then it passes."
            ));
        }
        let o = self.objects.get(object);
        let object_type = o.kind;
        if o.description_known && !self.catalog.object_types.types[object_type.index()].name_known {
            if feedback.unidentified == 0 {
                self.make_known(object_type);
                self.more_experienced(0, 10);
            } else {
                self.try_call(object);
            }
        }
        self.use_up(object);
        CommandResult::TIME
    }

    /// What spell `object`, which works as a potion does, does to the hero.
    pub(crate) fn spell_potion(&mut self, object: ObjectId) {
        self.potion_effects(object, &mut PotionFeedback::default());
    }

    /// What potion (or spell) `object` does to the hero, and what the
    /// command returns if that ends it: having found nothing to detect, or
    /// on a potion of no known type.
    /// C: potion.c:peffects()
    /// C: potion.c:peffect_enlightenment()
    /// C: potion.c:peffect_sleeping()
    /// C: potion.c:peffect_monster_detection()
    /// C: potion.c:peffect_object_detection()
    /// C: potion.c:peffect_confusion()
    /// C: potion.c:peffect_blindness()
    /// C: potion.c:peffect_healing()
    /// C: potion.c:peffect_extra_healing()
    /// C: potion.c:peffect_full_healing()
    /// C: potion.c:peffect_oil()
    /// C: potion.c:peffect_acid()
    /// C: potion.c:peffect_polymorph()
    fn potion_effects(
        &mut self,
        object: ObjectId,
        feedback: &mut PotionFeedback,
    ) -> Option<CommandResult> {
        let o = self.objects.get(object);
        let (cursed, blessed) = (o.cursed, o.blessed);
        let blessing = self.objects.blessing_sign(object);
        match o.kind {
            POT_RESTORE_ABILITY | SPE_RESTORE_ABILITY => {
                self.potion_effect_restore_ability(object, feedback)
            }
            POT_HALLUCINATION => self.potion_effect_hallucination(object, feedback),
            POT_WATER => self.potion_effect_water(object, feedback),
            POT_BOOZE => self.potion_effect_booze(object, feedback),
            POT_ENLIGHTENMENT => {
                if cursed {
                    feedback.unidentified += 1;
                    self.you("have an uneasy feeling...");
                    self.exercise(A_WIS, false);
                } else {
                    if blessed {
                        self.adjust_attribute(A_INT, 1, 0);
                        self.adjust_attribute(A_WIS, 1, 0);
                    }
                    self.hero_gains_insight();
                }
            }
            POT_INVISIBILITY | SPE_INVISIBILITY => {
                self.potion_effect_invisibility(object, feedback)
            }
            POT_SEE_INVISIBLE | POT_FRUIT_JUICE => {
                self.potion_effect_see_invisible(object, feedback)
            }
            POT_PARALYSIS => self.potion_effect_paralysis(blessing),
            POT_SLEEPING => {
                if self.hero.has_property(SLEEP_RES)
                    || !self.hero.properties[FREE_ACTION].extrinsic.is_empty()
                {
                    self.monsters_notice_resistance(nethack_data::tables::ids::M_SEEN_SLEEP);
                    self.you("yawn.");
                } else {
                    self.you("suddenly fall asleep!");
                    self.monsters_forget_resistance(nethack_data::tables::ids::M_SEEN_SLEEP);
                    let n = self.rng.range(10, 25 - 12 * blessing);
                    self.fall_asleep(-n, true);
                }
            }
            POT_MONSTER_DETECTION | SPE_DETECT_MONSTERS => {
                if self.potion_effect_monster_detection(object, feedback) {
                    return Some(CommandResult::TIME); // Nothing detected.
                }
            }
            POT_OBJECT_DETECTION | SPE_DETECT_TREASURE => {
                if self.detect_objects(Some(object), 0) {
                    return Some(CommandResult::TIME); // Nothing detected.
                }
                self.exercise(A_WIS, true);
            }
            POT_SICKNESS => self.potion_effect_sickness(object),
            POT_CONFUSION => {
                if self.hero.confusion() {
                    feedback.nothing += 1;
                } else if self.hero.hallucination() {
                    self.print_message("What a trippy feeling!");
                    feedback.unidentified += 1;
                } else {
                    self.print_message("Huh, What?  Where am I?");
                }
                let n = self.rng.range(7, 16 - 8 * blessing);
                let n = self.hero.intrinsic_timeout_plus(CONFUSION, n);
                self.make_confused(n, false);
            }
            POT_GAIN_ABILITY => self.potion_effect_gain_ability(cursed, blessed, feedback),
            POT_SPEED | SPE_HASTE_SELF => self.potion_effect_speed(object, feedback),
            POT_BLINDNESS => {
                let p = self.hero.properties[BLINDED];
                if self.hero.blind()
                    || ((p.intrinsic != 0 || !p.extrinsic.is_empty()) && !p.blocked.is_empty())
                {
                    feedback.nothing += 1;
                }
                let n = self.rng.range(200, 250 - 125 * blessing);
                let n = self.hero.intrinsic_timeout_plus(BLINDED, n);
                let talk = !self.hero.blind();
                self.make_blinded(n, talk);
            }
            POT_GAIN_LEVEL => self.potion_effect_gain_level(cursed, blessed, feedback),
            POT_HEALING => {
                self.you_feel("better.");
                let n = 8 + self.rng.dice(4 + 2 * blessing, 4);
                self.heal_up(n, i32::from(!cursed), blessed, !cursed);
                self.exercise(A_CON, true);
            }
            POT_EXTRA_HEALING => {
                self.you_feel("much better.");
                let n = 16 + self.rng.dice(4 + 2 * blessing, 8);
                let extra_max = if blessed {
                    5
                } else if !cursed {
                    2
                } else {
                    0
                };
                self.heal_up(n, extra_max, !cursed, true);
                self.make_hallucinated(0, true, WornSlots::empty());
                self.exercise(A_CON, true);
                self.exercise(A_STR, true);
                if blessed && self.hero.steed.is_none() {
                    self.heal_legs(0);
                }
            }
            POT_FULL_HEALING => {
                self.you_feel("completely healed.");
                self.heal_up(400, 4 + 4 * blessing, !cursed, true);
                if blessed && self.hero.experience_level < self.hero.max_experience_level {
                    self.hero.max_experience_level -= 1;
                    self.gain_experience_level(false);
                }
                self.make_hallucinated(0, true, WornSlots::empty());
                self.exercise(A_STR, true);
                self.exercise(A_CON, true);
                if blessed || (!cursed && self.hero.steed.is_none()) {
                    self.heal_legs(0);
                }
            }
            POT_LEVITATION | SPE_LEVITATION => {
                self.potion_effect_levitation(cursed, blessed, feedback)
            }
            POT_GAIN_ENERGY => self.potion_effect_gain_energy(cursed, blessed),
            POT_OIL => {
                let refreshing = self.objects.get(object).lit
                    && self.catalog.monster_types[self.hero.current_species.index()].likes_fire();
                if refreshing {
                    self.print_message("Ahh, a refreshing drink.");
                    self.burn_away_slime();
                } else if self.objects.get(object).lit {
                    let face = self
                        .hero
                        .body_part(&self.catalog, crate::monster::body_parts::FACE);
                    self.you(&format!("burn your {face}."));
                    let vulnerable =
                        !self.hero.has_property(FIRE_RES) || self.hero.has_property(COLD_RES);
                    let damage = self.rng.dice(if vulnerable { 4 } else { 2 }, 4);
                    self.lose_hit_points(
                        damage,
                        crate::end_of_game::Killer::By("quaffing a burning potion of oil"),
                    );
                    self.burn_away_slime();
                } else if cursed {
                    self.print_message("This tastes like castor oil.");
                } else {
                    self.print_message("That was smooth!");
                }
                self.exercise(A_WIS, refreshing);
            }
            POT_ACID => {
                if self.hero.has_property(ACID_RES) {
                    let how = if self.hero.hallucination() {
                        "tangy"
                    } else {
                        "sour"
                    };
                    self.print_message(&format!("This tastes {how}."));
                } else {
                    let how = if blessed {
                        " a little"
                    } else if cursed {
                        " a lot"
                    } else {
                        " like acid"
                    };
                    self.print_message(&format!("This burns{how}!"));
                    let (n, sides) = (1 + i32::from(cursed), if blessed { 4 } else { 8 });
                    let damage = self.rng.dice(n, sides);
                    let damage = self.hero.maybe_half_physical_damage(damage);
                    self.lose_hit_points(damage, "potion of acid");
                    self.exercise(A_CON, false);
                }
                if self.hero.properties[STONED].intrinsic != 0 {
                    self.fix_petrification();
                }
                feedback.unidentified += 1;
            }
            POT_POLYMORPH => {
                let how = if self.hero.hallucination() {
                    "normal"
                } else {
                    "strange"
                };
                self.you_feel(&format!("a little {how}."));
                if !self.hero.unchanging() {
                    let changed = |g: &Self| g.hero.current_species != g.hero.original_species;
                    let options = crate::hero::polymorph::PolymorphOptions::default();
                    if !blessed || changed(self) {
                        self.polymorph_hero(options);
                    } else {
                        self.polymorph_hero(crate::hero::polymorph::PolymorphOptions {
                            controlled: true,
                            low_control: true,
                            ..options
                        });
                        if self.hero.polymorph_turns_left != 0 && changed(self) {
                            // C's min() macro draws again for its result
                            // (UB-044, bug-compatible with C).
                            let limit = self.rng.below(15) + 10;
                            if self.hero.polymorph_turns_left >= limit {
                                self.hero.polymorph_turns_left = self.rng.below(15) + 10;
                            }
                        }
                    }
                }
            }
            // Only a damaged file gives a potion another type.
            object_type => {
                self.impossible(&format!("What a funny potion! ({})", object_type.0));
                return Some(CommandResult::OK);
            }
        }
        None
    }

    /// C: potion.c:peffect_restore_ability()
    fn potion_effect_restore_ability(&mut self, object: ObjectId, feedback: &mut PotionFeedback) {
        feedback.unidentified += 1;
        let o = self.objects.get(object);
        let (cursed, blessed, potion) = (o.cursed, o.blessed, o.kind == POT_RESTORE_ABILITY);
        if cursed {
            self.print_message("Ulch!  This makes you feel mediocre!");
            return;
        }
        let how = if !blessed {
            "good"
        } else if self.hero.unfixable_trouble_count(false) != 0 {
            "better"
        } else {
            "great"
        };
        self.print_message(&format!("Wow!  This makes you feel {how}!"));
        let mut i = self.rng.below(A_MAX as i32) as usize;
        for _ in 0..A_MAX {
            let limit = self.hero.attribute_max.values[i];
            if self.hero.attributes.values[i] < limit {
                self.hero.attributes.values[i] = limit;
                self.hero.attribute_exercise.values[i] =
                    self.hero.attribute_exercise.values[i].max(0);
                self.display.state.update_status = true;
                if !blessed {
                    break;
                }
            }
            i = (i + 1) % A_MAX;
        }
        if potion {
            while self.hero.experience_level < self.hero.max_experience_level {
                self.gain_experience_level(false);
                if !blessed {
                    break;
                }
            }
        }
    }

    /// C: potion.c:peffect_hallucination()
    fn potion_effect_hallucination(&mut self, object: ObjectId, feedback: &mut PotionFeedback) {
        if !self.hero.properties[HALLUC_RES].extrinsic.is_empty() {
            feedback.nothing += 1;
            return;
        }
        if self.hero.hallucination() {
            feedback.nothing += 1;
        }
        let o = self.objects.get(object);
        let (cursed, blessed) = (o.cursed, o.blessed);
        let blessing = self.objects.blessing_sign(object);
        let n = self.rng.range(200, 600 - 300 * blessing);
        let n = self.hero.intrinsic_timeout_plus(HALLUC, n);
        self.make_hallucinated(n, true, WornSlots::empty());
        if (blessed && self.rng.below(3) == 0) || (!cursed && self.rng.below(6) == 0) {
            self.you("perceive yourself...");
            self.show_messages();
            self.show_enlightenment(
                false,
                true,
                crate::command::enlightenment::LookedAt::Playing,
            );
            self.your("awareness re-normalizes.");
            self.exercise(A_WIS, true);
        }
    }

    /// The hero gets to know themself.
    /// C: zap.c:do_enlightenment_effect()
    pub(in crate::action) fn hero_gains_insight(&mut self) {
        self.you_feel("self-knowledgeable...");
        self.show_messages();
        self.show_enlightenment(
            false,
            true,
            crate::command::enlightenment::LookedAt::Playing,
        );
        self.print_message_the("feeling subsides.");
        self.exercise(A_WIS, true);
    }

    /// Detects monsters with potion or spell `object`: whether that found none,
    /// which used it up.
    /// C: potion.c:peffect_monster_detection()
    fn potion_effect_monster_detection(
        &mut self,
        object: ObjectId,
        feedback: &mut PotionFeedback,
    ) -> bool {
        let o = self.objects.get(object);
        if o.blessed {
            let book = o.class == SPBOOK_CLASS;
            if self.hero.detect_monsters() {
                feedback.nothing += 1;
            }
            feedback.unidentified += 1;
            // After a while, repeated uses become less effective.
            let more = if self.hero.properties[DETECT_MONSTERS].intrinsic & TIMEOUT >= 300 {
                1
            } else if book {
                self.rng.range(40, 21)
            } else {
                self.rng.below(100) + 100
            };
            self.hero
                .increment_intrinsic_timeout(DETECT_MONSTERS, i64::from(more));
            for x in 1..crate::dungeon::level::COLNO as i16 {
                for y in 0..crate::dungeon::level::ROWNO as i16 {
                    self.unmap_invisible(x, y);
                    if self.level.monster_at_position(x, y).is_some() {
                        feedback.unidentified = 0;
                    }
                }
            }
            // If swallowed or underwater, fall through to uncursed case.
            if !self.hero.swallowed && !self.underwater() {
                self.see_monsters();
                if feedback.unidentified != 0 {
                    self.you_feel("lonely.");
                }
                return false;
            }
        }
        if self.detect_monsters_on_level(Some(object), 0) {
            return true; // Nothing detected.
        }
        self.exercise(A_WIS, true);
        false
    }

    /// C: potion.c:peffect_water()
    fn potion_effect_water(&mut self, object: ObjectId, feedback: &mut PotionFeedback) {
        let o = self.objects.get(object);
        let (cursed, blessed) = (o.cursed, o.blessed);
        if !blessed && !cursed {
            let water = self
                .hero
                .hallucination_liquid(&self.program, &mut self.rng, "water");
            self.print_message(&format!("This tastes like {water}."));
            self.hero.nutrition += self.rng.roll(10);
            self.update_hunger_state(false);
            return;
        }
        feedback.unidentified += 1;
        let lycanthropy = self.hero.lycanthropy;
        let is_lycanthrope = lycanthropy >= LOW_PM;
        let align = self.hero.alignment.kind;
        let you = self.catalog.monster_types[self.hero.current_species.index()];
        if align < 0 || you.hates_blessings() || self.hero.is_shifted_vampire(&self.catalog) {
            if blessed {
                let acid = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "acid");
                self.print_message(&format!("This burns like {acid}!"));
                self.exercise(A_CON, false);
                if is_lycanthrope {
                    let kind = self.catalog.monster_types[lycanthropy.index()].names
                        [nethack_data::tables::monster_type::NEUTRAL as usize]
                        .expect("every monster type has a neutral name");
                    let kind = crate::object::names::grammar::plural(kind);
                    self.your(&format!("affinity to {kind} disappears!"));
                    if self.hero.current_species == lycanthropy {
                        self.hero_turns_back(false);
                    }
                    self.set_hero_lycanthropy(NON_PM); // Cure lycanthropy.
                }
                let damage = self.rng.dice(2, 6);
                let damage = self.hero.maybe_half_physical_damage(damage);
                self.lose_hit_points(damage, "potion of holy water");
            } else {
                self.you_feel("quite proud of yourself.");
                let n = self.rng.dice(2, 6);
                self.heal_up(n, 0, false, false);
                if is_lycanthrope && !self.hero.is_polymorphed() {
                    self.hero_turns_beast();
                }
                self.exercise(A_CON, true);
            }
        } else if blessed {
            self.you_feel("full of awe.");
            self.make_sick(0, None, true, SICK_ALL);
            self.exercise(A_WIS, true);
            self.exercise(A_CON, true);
            if is_lycanthrope {
                self.hero_turns_back(true); // "Purified".
            }
        } else {
            if align > 0 {
                let acid = self
                    .hero
                    .hallucination_liquid(&self.program, &mut self.rng, "acid");
                self.print_message(&format!("This burns like {acid}!"));
                let damage = self.rng.dice(2, 6);
                let damage = self.hero.maybe_half_physical_damage(damage);
                self.lose_hit_points(damage, "potion of unholy water");
            } else {
                self.you_feel("full of dread.");
            }
            if is_lycanthrope && !self.hero.is_polymorphed() {
                self.hero_turns_beast();
            }
            self.exercise(A_CON, false);
        }
    }

    /// C: potion.c:peffect_booze()
    fn potion_effect_booze(&mut self, object: ObjectId, feedback: &mut PotionFeedback) {
        feedback.unidentified += 1;
        let o = self.objects.get(object);
        // C `odiluted`
        let (diluted, cursed, blessed) = (o.erosion != 0, o.cursed, o.blessed);
        let what = if self.hero.hallucination() {
            "dandelion wine"
        } else {
            "liquid fire"
        };
        let watered = if diluted { "watered down " } else { "" };
        self.print_message(&format!("Ooph!  This tastes like {watered}{what}!"));
        if !blessed {
            let n = self.rng.dice(2 + self.hero.hunger_state as i32, 8);
            let n = self.hero.intrinsic_timeout_plus(CONFUSION, n);
            self.make_confused(n, false);
        }
        if !diluted {
            self.heal_up(1, 0, false, false);
        }
        self.hero.nutrition += 10 * (2 + self.objects.blessing_sign(object));
        self.update_hunger_state(false);
        self.exercise(A_WIS, false);
        if cursed {
            self.you("pass out.");
            self.context.multi_turn = -self.rng.roll(15);
            self.context.loop_state.can_move_message =
                Some("You awake with a headache.".to_owned());
        }
    }

    /// C: potion.c:peffect_invisibility()
    fn potion_effect_invisibility(&mut self, object: ObjectId, feedback: &mut PotionFeedback) {
        let o = self.objects.get(object);
        let (cursed, blessed) = (o.cursed, o.blessed);
        let blocked = !self.hero.properties[INVIS].blocked.is_empty();
        if o.class == SPBOOK_CLASS
            && blocked
            && let Some(cloak) = self
                .hero_extras
                .worn
                .cloak
                .filter(|&c| self.objects.get(c).kind == MUMMY_WRAPPING)
        {
            let name = self.your_object_name(cloak);
            self.you_feel(&format!("rather itchy under {name}."));
            return;
        }
        if self.hero.invisible() || self.hero.blind() || blocked {
            feedback.nothing += 1;
        } else {
            self.self_invisibility_message();
        }
        let chance = if self.hero.properties[INVIS].intrinsic != 0 {
            15
        } else {
            30
        };
        if blessed && self.rng.below(chance) == 0 {
            self.hero.properties[INVIS].intrinsic |= FROMOUTSIDE;
        } else {
            let blessing = self.objects.blessing_sign(object);
            let n = self.rng.dice(6 - 3 * blessing, 100) + 100;
            self.hero.increment_intrinsic_timeout(INVIS, i64::from(n));
        }
        self.update_location(self.hero.position.x, self.hero.position.y);
        if cursed {
            self.print_message("For some reason, you feel your presence is known.");
            self.aggravate();
            self.hero.properties[INVIS].intrinsic &= !FROMOUTSIDE;
        }
    }

    /// The hero rouses every monster, inside the Wizard's Tower or outside as
    /// they are.
    /// C: wizard.c:aggravate()
    pub(crate) fn aggravate(&mut self) {
        let hero = self.hero.position;
        let in_tower = self.in_wizards_tower(hero);
        for id in self.monsters.monster_chain(self.level.monsters) {
            let m = self.monsters.get(id);
            if m.is_dead() || in_tower != self.in_wizards_tower(m.position) {
                continue;
            }
            let m = self.monsters.get_mut(id);
            m.strategy &= !(STRAT_WAITFORU | STRAT_APPEARMSG);
            m.sleeping = false;
            if !m.can_move && self.rng.below(5) == 0 {
                let m = self.monsters.get_mut(id);
                m.frozen_timeout = 0;
                m.can_move = true;
            }
        }
    }

    /// Of see invisible, and of fruit juice, which tastes like it.
    /// C: potion.c:peffect_see_invisible()
    fn potion_effect_see_invisible(&mut self, object: ObjectId, feedback: &mut PotionFeedback) {
        // C `Invisible`: invisible even to the hero.
        let msg = self.hero.invisible() && !self.hero.see_invisible() && !self.hero.blind();
        let o = self.objects.get(object);
        let (object_type, diluted, cursed, blessed) = (o.kind, o.erosion != 0, o.cursed, o.blessed);
        let p = &self.hero.properties;
        let permanent_chance = 10
            - if p[INVIS].intrinsic != 0 { 3 } else { 0 }
            - if p[SEE_INVIS].intrinsic != 0 { 6 } else { 0 };
        feedback.unidentified += 1;
        let hallucinating = self.hero.hallucination();
        if cursed {
            let how = if hallucinating { "overripe" } else { "rotten" };
            self.print_message(&format!("Yecch!  This tastes {how}."));
        } else {
            let prefix_re = if diluted { "reconstituted " } else { "" };
            let fruit = self.catalog.fruit_name(&self.context, true);
            self.print_message(&if hallucinating {
                format!("This tastes like 10% real {prefix_re}{fruit} all-natural beverage.")
            } else {
                format!("This tastes like {prefix_re}{fruit}.")
            });
        }
        if object_type == POT_FRUIT_JUICE {
            self.hero.nutrition +=
                if diluted { 5 } else { 10 } * (2 + self.objects.blessing_sign(object));
            self.update_hunger_state(false);
            return;
        }
        if !cursed {
            self.make_blinded(0, true);
        }
        if blessed && self.rng.below(permanent_chance) == 0 {
            self.hero.properties[SEE_INVIS].intrinsic |= FROMOUTSIDE;
        } else {
            let n = self.rng.range(100, 750);
            self.hero
                .increment_intrinsic_timeout(SEE_INVIS, i64::from(n));
        }
        self.set_mimic_blocking();
        self.see_monsters();
        self.update_location(self.hero.position.x, self.hero.position.y);
        if msg && !self.hero.blind() {
            self.you("can see through yourself, but you are visible!");
            feedback.unidentified -= 1;
        }
    }

    /// C: potion.c:peffect_paralysis()
    fn potion_effect_paralysis(&mut self, blessing: i32) {
        if !self.hero.properties[FREE_ACTION].extrinsic.is_empty() {
            self.you("stiffen momentarily.");
            return;
        }
        let hero_level = self.hero.level;
        if self.hero.levitation()
            || self.topology.is_named(hero_level, "air")
            || self.topology.is_named(hero_level, "water")
        {
            self.you("are motionlessly suspended.");
        } else if self.hero.steed.is_some() {
            self.you("are frozen in place!");
        } else {
            let feet = crate::object::names::grammar::plural(
                self.hero
                    .body_part(&self.catalog, crate::monster::body_parts::FOOT),
            );
            let floor = self.surface(self.hero.position.x, self.hero.position.y);
            self.your(&format!("{feet} are frozen to the {floor}!"));
        }
        let n = self.rng.range(10, 25 - 12 * blessing);
        self.set_multi_turn(-n);
        self.context.loop_state.multi_reason = Some("frozen by a potion".to_owned());
        self.context.loop_state.can_move_message = Some("You can move again.".to_owned());
        self.exercise(A_DEX, false);
    }

    /// C: potion.c:peffect_sickness()
    fn potion_effect_sickness(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        // C `from_sink`
        let (blessed, cursed, from_sink) = (o.blessed, o.cursed, o.corpse_species != 0);
        self.print_message("Yecch!  This stuff tastes like poison.");
        let healer = self.hero_extras.role.species == PM_HEALER;
        let resists = self.hero.has_property(POISON_RES);
        if blessed {
            let juice = self.catalog.fruit_name(&self.context, true);
            self.print_message(&format!("(But in fact it was mildly stale {juice}.)"));
            if !healer {
                self.lose_hit_points(1, "mildly contaminated potion");
            }
        } else {
            if resists {
                let juice = self.catalog.fruit_name(&self.context, true);
                self.print_message(&format!(
                    "(But in fact it was biologically contaminated {juice}.)"
                ));
            }
            if healer {
                self.print_message("Fortunately, you have been immunized.");
            } else {
                let attribute = self.rng.below(A_MAX as i32) as usize;
                let contaminant = format!(
                    "{}contaminated {}",
                    if resists { "mildly " } else { "" },
                    if from_sink { "tap water" } else { "potion" }
                );
                if self.hero.properties[FIXED_ABIL].extrinsic.is_empty() {
                    self.poison_message(attribute, false);
                    let loss = if resists { 1 } else { self.rng.range(4, 3) };
                    self.adjust_attribute(attribute, -loss, 1);
                }
                let damage = if resists {
                    1 + self.rng.below(2)
                } else {
                    self.rng.roll(10) + 5 * i32::from(cursed)
                };
                let killer = if from_sink {
                    crate::end_of_game::Killer::By(&contaminant)
                } else {
                    crate::end_of_game::Killer::An(&contaminant)
                };
                self.lose_hit_points(damage, killer);
                self.exercise(A_CON, false);
            }
        }
        if self.hero.hallucination() {
            self.you("are shocked back to your senses!");
            self.make_hallucinated(0, false, WornSlots::empty());
        }
    }

    /// C: potion.c:peffect_gain_ability()
    fn potion_effect_gain_ability(
        &mut self,
        cursed: bool,
        blessed: bool,
        feedback: &mut PotionFeedback,
    ) {
        if cursed {
            self.print_message("Ulch!  That potion tasted foul!");
            feedback.unidentified += 1;
        } else if !self.hero.properties[FIXED_ABIL].extrinsic.is_empty() {
            feedback.nothing += 1;
        } else {
            // Blessed, all of them; otherwise one that can go up.
            for attribute in 0..A_MAX {
                let i = if blessed {
                    attribute
                } else {
                    self.rng.below(A_MAX as i32) as usize
                };
                let message_flag = if blessed || attribute == A_MAX - 1 {
                    0
                } else {
                    -1
                };
                if self.adjust_attribute(i, 1, message_flag) && !blessed {
                    break;
                }
            }
        }
    }

    /// C: potion.c:peffect_speed()
    fn potion_effect_speed(&mut self, object: ObjectId, feedback: &mut PotionFeedback) {
        let o = self.objects.get(object);
        let (is_potion, cursed) = (o.kind == POT_SPEED, o.cursed);
        if is_potion && self.hero.has_property(WOUNDED_LEGS) && !cursed && self.hero.steed.is_none()
        {
            self.heal_legs(0);
            feedback.unidentified += 1;
            return;
        }
        let blessing = self.objects.blessing_sign(object);
        let n = self.rng.range(10, 100 + 60 * blessing);
        self.speed_up(i64::from(n));
        if is_potion && !cursed && self.hero.properties[FAST].intrinsic & INTRINSIC == 0 {
            self.your("quickness feels very natural.");
            self.hero.properties[FAST].intrinsic |= FROMOUTSIDE;
        }
    }

    /// The hero gets faster for `duration` turns.
    /// C: potion.c:speed_up()
    pub(in crate::action) fn speed_up(&mut self, duration: i64) {
        if self.hero.very_fast() {
            let legs = crate::object::names::grammar::plural(
                self.hero
                    .body_part(&self.catalog, crate::monster::body_parts::LEG),
            );
            self.your(&format!("{legs} get new energy."));
        } else {
            let much = if self.hero.fast() { "" } else { "much " };
            self.you(&format!("are suddenly moving {much}faster."));
        }
        self.exercise(A_DEX, true);
        self.hero.increment_intrinsic_timeout(FAST, duration);
    }

    /// C: potion.c:peffect_gain_level()
    fn potion_effect_gain_level(
        &mut self,
        cursed: bool,
        blessed: bool,
        feedback: &mut PotionFeedback,
    ) {
        if !cursed {
            self.gain_experience_level(false);
            if blessed {
                self.hero.experience = self.hero.random_experience(&mut self.rng, true);
            }
            return;
        }
        feedback.unidentified += 1;
        let hero_level = self.hero.level;
        let on_level_1 = self.topology.ledger_no(hero_level) == 1;
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        let rises = if on_level_1 {
            self.hero.special_items.amulet
        } else {
            self.can_rise_up(Coord { x, y })
        };
        if !rises {
            self.you("have an uneasy feeling.");
            return;
        }
        let new_level = if on_level_1 {
            self.topology.named_levels["earth"]
        } else {
            let depth = self.topology.depth(hero_level);
            self.topology.get_level(hero_level, depth - 1)
        };
        if new_level == hero_level {
            self.print_message("It tasted bad.");
            return;
        }
        let ceiling = self.ceiling(Coord { x, y });
        self.you(&format!("rise up, through the {ceiling}!"));
        self.go_to_level(new_level, false, false, false);
    }

    /// Whether something at `at` could go up through the ceiling.
    /// C: dungeon.c:Can_rise_up()
    /// C: stairs.c:stairway_find_special_dir()
    pub(crate) fn can_rise_up(&self, at: Coord) -> bool {
        let Coord { x, y } = at;
        let hero_level = self.hero.level;
        // Nothing can rise up from inside the top of the Wizard's Tower.
        if self.topology.in_endgame(hero_level)
            || self.topology.in_sokoban(hero_level)
            || (self.topology.is_named(hero_level, "wizard1")
                && self.in_wizards_tower(Coord { x, y }))
        {
            return false;
        }
        let way_out = || {
            let mut stairs = self.level.stairs.iter();
            stairs.any(|s| s.destination.dungeon != hero_level.dungeon && s.up)
        };
        hero_level.level > 1
            || (self.topology.dungeon(hero_level).entry_level == 1
                && self.topology.ledger_no(hero_level) != 1
                && way_out())
    }

    /// C: potion.c:peffect_levitation()
    fn potion_effect_levitation(
        &mut self,
        cursed: bool,
        blessed: bool,
        feedback: &mut PotionFeedback,
    ) {
        let blocked = !self.hero.properties[LEVITATION].blocked.is_empty();
        if !self.hero.levitation() && !blocked {
            self.hero.set_intrinsic_timeout(LEVITATION, 1);
            self.float_up();
        } else {
            feedback.nothing += 1;
        }
        if cursed {
            let (x, y) = (self.hero.position.x, self.hero.position.y);
            self.hero.properties[LEVITATION].intrinsic &= !I_SPECIAL;
            let upstairs = self
                .level
                .stairway_at(x, y)
                .is_some_and(|s| self.level.stairs[s].up);
            if blocked {
            } else if upstairs {
                self.up_command();
                feedback.nothing = 0;
            } else if !self.topology.in_endgame(self.hero.level)
                || self.topology.is_named(self.hero.level, "earth")
            {
                let sides = match self.hero_extras.worn.helmet {
                    None => 10,
                    Some(h) if !self.objects.hard_helmet(&self.catalog, Some(h)) => 6,
                    Some(_) => 3,
                };
                let damage = self.rng.roll(sides);
                let head = self
                    .hero
                    .body_part(&self.catalog, crate::monster::body_parts::HEAD);
                let ceiling = self.ceiling(Coord { x, y });
                self.you(&format!("hit your {head} on the {ceiling}."));
                let damage = self.hero.maybe_half_physical_damage(damage);
                self.lose_hit_points(
                    damage,
                    crate::end_of_game::Killer::By("colliding with the ceiling"),
                );
                feedback.nothing = 0;
            }
        } else if blessed {
            let n = self.rng.range(50, 250);
            self.hero
                .increment_intrinsic_timeout(LEVITATION, i64::from(n));
            self.hero.properties[LEVITATION].intrinsic |= I_SPECIAL;
        } else {
            let n = self.rng.range(140, 10);
            self.hero
                .increment_intrinsic_timeout(LEVITATION, i64::from(n));
        }
        let here = self
            .level
            .terrain_at(self.hero.position.x, self.hero.position.y);
        if self.hero.levitation() && here == Terrain::Sink {
            self.spot_effects(false);
        }
        self.float_vs_flight();
    }

    /// C: potion.c:peffect_gain_energy()
    fn potion_effect_gain_energy(&mut self, cursed: bool, blessed: bool) {
        if cursed {
            self.you_feel("lackluster.");
        } else {
            self.print_message("Magical energies course through your body.");
        }
        let dice = if blessed {
            3
        } else if !cursed {
            2
        } else {
            1
        };
        let mut count = self.rng.dice(dice, 6);
        if cursed {
            count = -count;
        }
        let h = &mut self.hero;
        h.max_energy = (h.max_energy + count).max(0);
        h.peak_energy = h.peak_energy.max(h.max_energy);
        h.energy = (h.energy + 3 * count).min(h.max_energy).max(0);
        self.display.state.update_status = true;
        self.exercise(A_WIS, true);
    }

    /// Heals the hero of `hit_points` hit points, adding `extra_max` to the most
    /// they can have if that is too many.
    /// C: potion.c:healup()
    pub(crate) fn heal_up(
        &mut self,
        hit_points: i32,
        extra_max: i32,
        cure_sickness: bool,
        cure_blindness: bool,
    ) {
        if hit_points != 0 {
            let polymorphed = self.hero.is_polymorphed();
            let h = &mut self.hero;
            if polymorphed {
                h.polymorph_hit_points += hit_points;
                if h.polymorph_hit_points > h.polymorph_max_hit_points {
                    h.polymorph_max_hit_points += extra_max;
                    h.polymorph_hit_points = h.polymorph_max_hit_points;
                }
            } else {
                h.hit_points += hit_points;
            }
            if !polymorphed && h.hit_points > h.max_hit_points {
                h.max_hit_points += extra_max;
                h.hit_points = h.max_hit_points;
                h.peak_hit_points = h.peak_hit_points.max(h.max_hit_points);
            }
        }
        if cure_blindness {
            self.hero.creamed = 0;
            self.make_blinded(0, true);
            self.make_deaf(0, true);
        }
        if cure_sickness {
            self.make_vomiting(0, true);
            self.make_sick(0, None, true, SICK_ALL);
        }
        self.display.state.update_status = true;
    }

    /// The hero uses up `object` to no effect, saying `text`.
    /// C: potion.c:strange_feeling()
    pub(in crate::action) fn strange_feeling(
        &mut self,
        object: Option<ObjectId>,
        text: Option<&str>,
    ) {
        match text.filter(|_| !self.flags.beginner) {
            Some(text) => self.print_message(text),
            None => {
                let how = if self.hero.hallucination() {
                    "normal"
                } else {
                    "strange"
                };
                self.you(&format!(
                    "have a {how} feeling for a moment, then it passes."
                ));
            }
        }
        let Some(object) = object else { return };
        if self.objects.get(object).description_known {
            self.try_call(object);
        }
        self.use_up(object);
    }

    /// Whether the hero's form does not breathe.
    pub(in crate::action) fn hero_form_breathless(&self) -> bool {
        self.creature_type(Creature::Hero).breathless()
    }

    /// The hero's eye or eyes, and `verb` to go with them.
    pub(in crate::action) fn eyes_that(&mut self, verb: &str) -> (String, String) {
        let one = self.creature_type(Creature::Hero).eye_count() == 1;
        let eye = self
            .hero
            .body_part(&self.catalog, crate::monster::body_parts::EYE);
        let eyes = if one {
            eye.to_owned()
        } else {
            crate::object::names::grammar::plural(eye)
        };
        let verb = crate::object::names::grammar::verb_tense(Some(&eyes), verb);
        (eyes, verb)
    }

    /// The hero breathes the vapors of potion `object`.
    /// C: potion.c:potionbreathe()
    pub(in crate::action) fn potion_vapors(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let already_in_use = o.in_use;
        let (object_type, cursed, blessed) = (o.kind, o.cursed, o.blessed);
        self.objects.get_mut(object).in_use = true;
        let mut known = false;
        let free_action = !self.hero.properties[FREE_ACTION].extrinsic.is_empty();
        // A wet towel over the face keeps them out.
        let towel = self.hero_extras.worn.blindfold.is_some_and(|b| {
            let b = self.objects.get(b);
            b.kind == TOWEL && b.special > 0
        });
        match object_type {
            _ if towel => self.print_message("Some vapor passes harmlessly around you."),
            POT_RESTORE_ABILITY | POT_GAIN_ABILITY => {
                if cursed {
                    if !self.hero_form_breathless() {
                        self.print_message("Ulch!  That potion smells terrible!");
                    } else if self.creature_type(Creature::Hero).has_eyes() {
                        let (eyes, sting) = self.eyes_that("sting");
                        self.your(&format!("{eyes} {sting}!"));
                    }
                } else {
                    let mut i = self.rng.below(A_MAX as i32) as usize;
                    for _ in 0..A_MAX {
                        if self.hero.attributes.values[i] < self.hero.attribute_max.values[i] {
                            self.hero.attributes.values[i] += 1;
                            self.display.state.update_status = true;
                            if !blessed {
                                break;
                            }
                        }
                        i = (i + 1) % A_MAX;
                    }
                }
            }
            POT_HEALING | POT_EXTRA_HEALING | POT_FULL_HEALING => {
                let n = match object_type {
                    POT_FULL_HEALING => 3,
                    POT_EXTRA_HEALING => 2,
                    _ => 1,
                };
                let hero = &mut self.hero;
                for _ in 0..n {
                    if self.catalog.monster_types[hero.current_species.index()].index
                        != i32::from(hero.original_species.0)
                        && hero.polymorph_hit_points < hero.polymorph_max_hit_points
                    {
                        hero.polymorph_hit_points += 1;
                        self.display.state.update_status = true;
                    }
                    if hero.hit_points < hero.max_hit_points {
                        hero.hit_points += 1;
                        self.display.state.update_status = true;
                    }
                }
                if blessed
                    || object_type == POT_FULL_HEALING
                    || (object_type == POT_EXTRA_HEALING && !cursed)
                {
                    let talk = self.hero.creamed == 0;
                    self.make_blinded(0, talk);
                    self.make_deaf(0, true);
                }
                self.exercise(A_CON, true);
            }
            POT_SICKNESS => {
                if self.hero_extras.role.species != PM_HEALER {
                    let hit_points = if self.hero.is_polymorphed() {
                        &mut self.hero.polymorph_hit_points
                    } else {
                        &mut self.hero.hit_points
                    };
                    *hit_points = (*hit_points - 5).max(1);
                    self.display.state.update_status = true;
                    self.exercise(A_CON, false);
                }
            }
            POT_HALLUCINATION => self.you("have a momentary vision."),
            POT_CONFUSION | POT_BOOZE => {
                if !self.hero.confusion() {
                    self.you_feel("somewhat dizzy.");
                }
                let n = self.rng.roll(5);
                let n = self.hero.intrinsic_timeout_plus(CONFUSION, n);
                self.make_confused(n, false);
            }
            POT_INVISIBILITY => {
                if !self.hero.blind() && !self.hero.invisible() {
                    known = true;
                    let how = if self.hero.see_invisible() {
                        "could see right through yourself"
                    } else {
                        "couldn't see yourself"
                    };
                    self.print_message(&format!("For an instant you {how}!"));
                }
            }
            POT_PARALYSIS | POT_SLEEPING => {
                known = true;
                let sleep = object_type == POT_SLEEPING;
                if !free_action && !(sleep && self.hero.has_property(SLEEP_RES)) {
                    if sleep {
                        self.you_feel("rather tired.");
                    } else {
                        self.print_message("Something seems to be holding you.");
                    }
                    let n = self.rng.roll(5);
                    self.set_multi_turn(-n);
                    self.context.loop_state.multi_reason = Some(
                        if sleep {
                            "sleeping off a magical draught"
                        } else {
                            "frozen by a potion"
                        }
                        .to_owned(),
                    );
                    self.context.loop_state.can_move_message =
                        Some("You can move again.".to_owned());
                    self.exercise(A_DEX, false);
                } else {
                    self.you(if sleep {
                        "yawn."
                    } else {
                        "stiffen momentarily."
                    });
                    if sleep {
                        self.monsters_notice_resistance(nethack_data::tables::ids::M_SEEN_SLEEP);
                    }
                }
            }
            POT_SPEED => {
                if !self.hero.fast() {
                    self.your("knees seem more flexible now.");
                }
                let n = self.rng.roll(5);
                self.hero.increment_intrinsic_timeout(FAST, i64::from(n));
                self.exercise(A_DEX, true);
            }
            POT_BLINDNESS => {
                if !self.hero.blind() && !self.hero.unaware(&self.context) {
                    known = true;
                    self.print_message("It suddenly gets dark.");
                }
                let n = self.rng.roll(5);
                let n = self.hero.intrinsic_timeout_plus(BLINDED, n);
                self.make_blinded(n, false);
                if !self.hero.blind() && !self.hero.unaware(&self.context) {
                    self.your("vision quickly clears.");
                }
            }
            POT_WATER => {
                let lycanthropy = self.hero.lycanthropy;
                if self.hero.current_species == PM_GREMLIN {
                    self.split_monster(Creature::Hero, None);
                } else if lycanthropy >= LOW_PM {
                    // Vapor from [un]holy water will trigger transformation but
                    // won't cure lycanthropy.
                    if blessed && self.hero.current_species == lycanthropy {
                        self.hero_turns_back(false);
                    } else if cursed && !self.hero.is_polymorphed() {
                        self.hero_turns_beast();
                    }
                }
            }
            POT_ACID | POT_POLYMORPH => self.exercise(A_CON, false),
            _ => {}
        }
        if !already_in_use {
            self.objects.get_mut(object).in_use = false;
        }
        if self.objects.get(object).description_known {
            if known {
                self.make_known(object_type);
            } else {
                self.try_call(object);
            }
        }
    }
}

impl Catalog {
    /// The fruit's name, or its juice's.
    /// C: objnam.c:fruitname()
    pub(in crate::action) fn fruit_name(&self, context: &Context, juice: bool) -> String {
        let name = self
            .fruits
            .iter()
            .find(|f| f.id == context.action.current_fruit)
            .map_or(&b"slime mold"[..], |f| &f.name);
        let of = nethack_data::support::util::find_substring_ignore_case(name, b" of ");
        let name = of.map_or(name, |i| &name[i + 4..]);
        let name = crate::object::names::grammar::make_singular(name);
        let juice = if juice { " juice" } else { "" };
        format!("{}{juice}", String::from_utf8_lossy(&name))
    }
}

impl Hero {
    /// The timeout of property `p` with `increase` more turns.
    fn intrinsic_timeout_plus(&self, p: u8, increase: i32) -> i64 {
        (self.intrinsic_timeout_of(p) + i64::from(increase)).clamp(0, TIMEOUT)
    }
}

impl Hero {
    /// How many troubles the hero has that restoring ability (or, with
    /// `is_horn`, a unicorn horn) does not help with.
    /// C: apply.c:unfixable_trouble_count()
    fn unfixable_trouble_count(&self, is_horn: bool) -> i32 {
        let has = |p: u8| self.has_property(p);
        // A horn only helps with what is timed.
        let unhelped =
            |p: u8, has: bool| has && (!is_horn || self.properties[p].intrinsic & !TIMEOUT != 0);
        [
            has(STONED),
            has(SLIMED),
            has(STRANGLED),
            self.attribute_temporary.values[A_DEX] < 0 && has(WOUNDED_LEGS),
            self.attribute_temporary.values[A_STR] < 0 && self.hunger_state >= WEAK,
            unhelped(SICK, has(SICK)),
            unhelped(STUNNED, self.stunned()),
            unhelped(CONFUSION, self.confusion()),
            unhelped(HALLUC, self.hallucination()),
            unhelped(VOMITING, has(VOMITING)),
            unhelped(DEAF, self.deaf()),
        ]
        .into_iter()
        .filter(|&t| t)
        .count() as i32
    }
}

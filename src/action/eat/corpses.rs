// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from eat.c and mkobj.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Eating corpses: conducts, cannibalism, what a corpse does before and
//! after it is eaten, and the intrinsics it gives.
//! C: eat.c
//! C: mkobj.c

use super::SICK_VOMITABLE;
use crate::action::eat::two_randoms;
use crate::command::chronicle::LOG_CONDUCT;
use crate::end_of_game::{Death, Killer};
use crate::game::Clock;
use crate::game::{Catalog, Game, ObjectId};
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use crate::object::names::formatting::CXN_NORMAL;
use nethack_data::rng::GameRng;
use nethack_data::tables::Species;
use nethack_data::tables::WornSlots;
use nethack_data::tables::ids::*;

impl Game {
    /// The conducts eating a `species` breaks.
    /// C: eat.c:eating_conducts()
    pub(crate) fn eating_conducts(&mut self, species: Species) {
        let monster_type = &self.catalog.monster_types[species.index()];
        let (vegan, vegetarian) = (monster_type.vegan(), monster_type.vegetarian());
        let name = monster_type.names[2].unwrap_or_default();
        // Only the first breach of a meal is logged.
        let mut logged = self.hero.first_breach(|c| &mut c.food);
        if logged {
            self.live_log(LOG_CONDUCT, &format!("ate for the first time - {name}"));
        }
        if !vegan && self.hero.first_breach(|c| &mut c.unvegan) && !logged {
            let text = format!("consumed animal products ({name}) for the first time");
            self.live_log(LOG_CONDUCT, &text);
            logged = true;
        }
        if !vegetarian {
            if self.hero.conduct.unvegetarian == 0 && !logged {
                let text = format!("tasted meat ({name}) for the first time");
                self.live_log(LOG_CONDUCT, &text);
            }
            self.violated_vegetarian();
        }
    }

    /// Logs the first animal product the hero eats, `food`.
    pub(in crate::action) fn log_animal_product(&mut self, food: ObjectId) {
        let what = self.food_name(food, false);
        let what = crate::object::names::grammar::an(&what);
        let text = format!("consumed animal products for the first time, by eating {what}");
        self.live_log(LOG_CONDUCT, &text);
    }

    /// Logs the first time the hero tastes `meat`, in `food`.
    pub(in crate::action) fn log_meat(&mut self, food: ObjectId, meat: &str) {
        let what = self.food_name(food, false);
        let what = crate::object::names::grammar::an(&what);
        let text = format!("tasted {meat} for the first time, by eating {what}");
        self.live_log(LOG_CONDUCT, &text);
    }

    /// C: eat.c:violated_vegetarian()
    pub(in crate::action) fn violated_vegetarian(&mut self) {
        self.hero.conduct.unvegetarian += 1;
        if self.hero_extras.role.species == PM_MONK {
            self.you_feel("guilty.");
            self.adjust_alignment(-1);
        }
    }

    /// Whether eating a `species` was eating the hero's own kind, which has
    /// its price.
    /// C: eat.c:maybe_cannibal()
    pub(crate) fn maybe_cannibal(&mut self, species: Species, allow_message: bool) -> bool {
        if self.clock.moves == self.context.loop_state.ate_brains {
            return false;
        }
        self.context.loop_state.ate_brains = self.clock.moves;
        // Non-cannibalistic heroes shouldn't eat own species ever and also
        // shouldn't eat current species when polymorphed.
        let eaten = self.catalog.monster_types[species.index()];
        let own = eaten.your_race(self.hero_extras.race.self_mask);
        let polymorphed = self.hero.is_polymorphed();
        let you = &self.catalog.monster_types[self.hero.current_species.index()];
        let lycanthropy = self.hero.lycanthropy;
        let kin = own
            || (polymorphed && crate::monster::monster_type::same_race(you, &eaten))
            || (lycanthropy >= LOW_PM
                && crate::monster::lycanthropy::were_form_like(species) == lycanthropy);
        if self.hero_extras.cannibal_allowed() || !kin {
            return false;
        }
        if allow_message {
            if polymorphed && own {
                self.you("have a bad feeling deep inside.");
            }
            self.you("cannibal!  You will regret this!");
        }
        self.hero.properties[AGGRAVATE_MONSTER].intrinsic |= FROMOUTSIDE;
        let n = self.rng.range(4, 2);
        self.hero.change_luck(-n as i8);
        true
    }

    /// What eating a `species` does at the first bite.
    /// C: eat.c:cprefx()
    pub(super) fn corpse_pre_effects(&mut self, species: Species) {
        self.maybe_cannibal(species, true);
        let monster_type = &self.catalog.monster_types[species.index()];
        let (acidic, stone) = (monster_type.acidic(), monster_type.flesh_petrifies());
        if stone && !self.resists_stoning(Creature::Hero) && !self.stone_makes_golem() {
            // If food was a tin, use it up early to keep it out of bones.
            if let Some(tin) = self.context.action.tin.tin {
                self.use_up_tin(tin);
            }
            let name = self.catalog.monster_types[species.index()].names[2]
                .expect("every monster type has a neutral name");
            self.you("turn to stone.");
            let cause = format!("tasting {name} meat");
            self.hero_dies(Death::Petrified, Killer::By(&cause));
            if self.context.action.meal.piece.is_some() {
                self.context.action.meal.eating = false;
            }
            return; // Life-saved.
        }
        match species {
            PM_LITTLE_DOG | PM_DOG | PM_LARGE_DOG | PM_KITTEN | PM_HOUSECAT | PM_LARGE_CAT => {
                if !self.hero_extras.cannibal_allowed() {
                    let name = self.catalog.monster_types[species.index()].names[2]
                        .expect("every monster type has a neutral name");
                    self.you_feel(&format!("that eating the {name} was a bad idea."));
                    self.hero.properties[AGGRAVATE_MONSTER].intrinsic |= FROMOUTSIDE;
                }
            }
            PM_LIZARD => {
                if self.hero.properties[STONED].intrinsic != 0 {
                    self.fix_petrification();
                }
            }
            PM_DEATH | PM_PESTILENCE | PM_FAMINE => {
                self.print_message("Eating that is instantly fatal.");
                let name = self.catalog.monster_types[species.index()].names[2]
                    .expect("every monster type has a neutral name");
                let cause = format!("unwisely ate the body of {name}");
                self.hero_dies(Death::Died, Killer::Plain(&cause));
                // Life-saving needed to reach here.
                self.exercise(A_WIS, false);
                // Revive an actual corpse; can't do that if it was a tin.
                if let Some(piece) = self.context.action.meal.piece
                    && self.objects.get(piece).kind == CORPSE
                    && self.revive_corpse(piece)
                {
                    self.context.clear_victual();
                }
            }
            _ => {
                let you = &self.catalog.monster_types[self.hero.current_species.index()];
                if species == PM_GREEN_SLIME
                    && self.hero.properties[SLIMED].intrinsic == 0
                    && !self.hero.unchanging()
                    && !you.slimeproof()
                {
                    self.you("don't feel very well.");
                    self.make_slimed(10, None);
                    self.context.delayed_killer(SLIMED, Killer::An(""));
                }
                if acidic && self.hero.properties[STONED].intrinsic != 0 {
                    self.fix_petrification();
                }
            }
        }
    }

    /// Stops the hero turning to stone.
    /// C: eat.c:fix_petrification()
    pub(in crate::action) fn fix_petrification(&mut self) {
        let msg = if self.hero.hallucination() {
            let fine = if self.current_attribute(A_CHA) > 15 {
                "fine "
            } else {
                ""
            };
            format!("What a pity--you just ruined a future piece of {fine}art!")
        } else {
            "You feel limber!".to_owned()
        };
        self.make_stoned(0, Some(&msg), None);
    }

    /// Perhaps gives the hero property `prop` from eating a `species`.
    /// C: eat.c:givit()
    fn give_intrinsic(&mut self, prop: u8, species: Species) {
        if !self
            .catalog
            .should_give_intrinsic(&mut self.rng, prop, species)
            && !self
                .catalog
                .temporary_intrinsic(&mut self.rng, prop, species)
        {
            return;
        }
        let hallucinating = self.hero.hallucination();
        if prop == ACID_RES || prop == STONE_RES {
            if !self.hero.has_property(prop) {
                let how = match (prop, hallucinating) {
                    (ACID_RES, true) => "secure from flashbacks",
                    (ACID_RES, false) => "less concerned about being harmed by acid",
                    (_, true) => "unusually limber",
                    _ => "less concerned about becoming petrified",
                };
                self.you_feel(&format!("{how}."));
            }
            let n = self.rng.dice(3, 6);
            self.hero.increment_intrinsic_timeout(prop, i64::from(n));
            return;
        }
        if self.hero.properties[prop].intrinsic & FROMOUTSIDE != 0 {
            return;
        }
        let pick =
            |trippy: &'static str, sober: &'static str| if hallucinating { trippy } else { sober };
        match prop {
            FIRE_RES => self.you(pick("be chillin'.", "feel a momentary chill.")),
            SLEEP_RES => self.you_feel("wide awake."),
            COLD_RES => self.you_feel("full of hot air."),
            DISINT_RES => self.you_feel(pick("totally together, man.", "very firm.")),
            SHOCK_RES if hallucinating => self.you_feel("grounded in reality."),
            SHOCK_RES => self.your("health currently feels amplified!"),
            POISON_RES => {
                let how = if self.hero.has_property(POISON_RES) {
                    "especially healthy."
                } else {
                    "healthy."
                };
                self.you_feel(how);
            }
            TELEPORT => self.you_feel(pick("diffuse.", "very jumpy.")),
            TELEPORT_CONTROL => self.you_feel(pick(
                "centered in your personal space.",
                "in control of yourself.",
            )),
            TELEPAT => self.you_feel(pick(
                "in touch with the cosmos.",
                "a strange mental acuity.",
            )),
            _ => return,
        }
        self.hero.properties[prop].intrinsic |= FROMOUTSIDE;
        if prop == TELEPAT && self.hero.blind() {
            self.see_monsters();
        }
    }

    /// A small magical boost.
    /// C: eat.c:eye_of_newt_buzz()
    fn eye_of_newt_buzz(&mut self) {
        if self.rng.below(3) == 0 && 3 * self.hero.energy > 2 * self.hero.max_energy {
            return;
        }
        let old = self.hero.energy;
        self.hero.energy += self.rng.roll(3);
        if self.hero.energy > self.hero.max_energy {
            if self.rng.below(3) == 0 {
                self.hero.max_energy += 1;
                self.hero.peak_energy = self.hero.peak_energy.max(self.hero.max_energy);
            }
            self.hero.energy = self.hero.max_energy;
        }
        if old != self.hero.energy {
            self.you_feel("a mild buzz.");
            self.display.state.update_status = true;
        }
    }

    /// The hero no longer poses as a pile of gold.
    /// C: eat.c:eatmdone()
    pub(crate) fn stop_mimicking(&mut self) {
        if self.hero.appearance_type != crate::monster::creation::APPEARANCE_NOTHING {
            self.hero.appearance_type = crate::monster::creation::APPEARANCE_NOTHING;
            let hero = self.hero.position;
            self.update_location(hero.x, hero.y);
        }
    }

    /// The hero mimics a pile of gold for `turns` turns.
    /// C: eat.c:cpostfx()
    fn mimic_gold(&mut self, turns: i32) {
        let hallucinating = self.hero.hallucination();
        let shape = if hallucinating {
            "an orange"
        } else {
            "a pile of gold"
        };
        // You're changing form.
        if self.hero.first_breach(|c| &mut c.polymorphed_self) {
            let text = format!("changed form for the first time by mimicking {shape}");
            self.live_log(LOG_CONDUCT, &text);
        }
        self.you_cant(&format!("resist the temptation to mimic {shape}."));
        // A pile of gold can't ride.
        if self.hero.steed.is_some() {
            self.dismount(crate::monster::death::DismountReason::Fell);
        }
        self.set_multi_turn(-turns);
        self.context.loop_state.multi_reason = Some("pretending to be a pile of gold".to_owned());
        let own = crate::object::names::grammar::an(if self.hero.is_polymorphed() {
            self.hero_form_name()
        } else {
            self.hero_extras.race.noun.expect("every race has a noun")
        });
        self.context.loop_state.can_move_message = Some(if hallucinating {
            format!("You suddenly dread being peeled and mimic {own} again!")
        } else {
            format!("You now prefer mimicking {own} again.")
        });
        self.context.loop_state.after_move = Some(crate::game_loop::AfterMove::StopMimicking);
        self.hero.appearance_type = crate::monster::creation::APPEARANCE_OBJECT;
        self.hero.appearance = if hallucinating { ORANGE } else { GOLD_PIECE }.0 as u32;

        let hero = self.hero.position;
        self.update_location(hero.x, hero.y);
        self.cursor_on_hero();
        // Make gold symbol show up now.
        let map = self.interface.windows.map;
        self.window.display_window(map, true);
    }

    /// What eating all of a `species` does.
    /// C: eat.c:cpostfx()
    pub(crate) fn corpse_post_effects(&mut self, species: Species) {
        let mut check_intrinsics = false;
        let mut catches_lycanthropy = NON_PM;
        match species {
            PM_WRAITH => self.gain_experience_level(false),
            PM_HUMAN_WERERAT | PM_HUMAN_WEREJACKAL | PM_HUMAN_WEREWOLF => {
                catches_lycanthropy = crate::monster::lycanthropy::other_were_form(species);
            }
            PM_NURSE => {
                if self.hero.is_polymorphed() {
                    self.hero.polymorph_hit_points = self.hero.polymorph_max_hit_points;
                } else {
                    self.hero.hit_points = self.hero.max_hit_points;
                }
                let talk = self.hero.creamed == 0;
                self.make_blinded(0, talk);
                self.display.state.update_status = true;
                check_intrinsics = true;
            }
            PM_STALKER | PM_YELLOW_LIGHT | PM_GIANT_BAT | PM_BAT => {
                if species == PM_STALKER {
                    if !self.hero.invisible() {
                        let n = self.rng.range(100, 50);
                        self.hero.set_intrinsic_timeout(INVIS, i64::from(n));
                        if !self.hero.blind() && self.hero.properties[INVIS].blocked.is_empty() {
                            self.self_invisibility_message();
                        }
                    } else {
                        if self.hero.properties[INVIS].intrinsic & INTRINSIC == 0 {
                            self.you_feel("hidden!");
                        }
                        self.hero.properties[INVIS].intrinsic |= FROMOUTSIDE;
                        self.hero.properties[SEE_INVIS].intrinsic |= FROMOUTSIDE;
                    }
                    self.update_location(self.hero.position.x, self.hero.position.y);
                }
                let times = if species == PM_BAT { 1 } else { 2 };
                for _ in 0..times {
                    let n = self.hero.intrinsic_timeout_of(STUNNED) + 30;
                    self.make_stunned(n, false);
                }
            }
            PM_GIANT_MIMIC | PM_LARGE_MIMIC | PM_SMALL_MIMIC => {
                if self.catalog.monster_types[self.hero.current_species.index()].symbol != S_MIMIC
                    && !self.hero.unchanging()
                {
                    self.mimic_gold(match species {
                        PM_GIANT_MIMIC => 50,
                        PM_LARGE_MIMIC => 40,
                        _ => 20,
                    });
                }
            }
            PM_QUANTUM_MECHANIC => {
                self.your("velocity suddenly seems very uncertain!");
                let fast = &mut self.hero.properties[FAST].intrinsic;
                if *fast & INTRINSIC != 0 {
                    *fast &= !INTRINSIC;
                    self.you("seem slower.");
                } else {
                    *fast |= FROMOUTSIDE;
                    self.you("seem faster.");
                }
            }
            PM_LIZARD => {
                if self.hero.intrinsic_timeout_of(STUNNED) > 2 {
                    self.make_stunned(2, false);
                }
                if self.hero.intrinsic_timeout_of(CONFUSION) > 2 {
                    self.make_confused(2, false);
                }
                check_intrinsics = true;
            }
            PM_CHAMELEON | PM_DOPPELGANGER | PM_SANDESTIN | PM_GENETIC_ENGINEER => {
                if self.hero.unchanging() {
                    self.you_feel("momentarily different.");
                } else {
                    // Polymorphing is potentially fatal; if food is a tin, use
                    // it up early to keep it out of bones.
                    if let Some(tin) = self.context.action.tin.tin {
                        self.use_up_tin(tin);
                        // Most tin effects end up being skipped.
                        let eats_metal = self.catalog.monster_types
                            [self.hero.current_species.index()]
                        .metallivorous();
                        self.less_hungry(200 + if eats_metal { 5 } else { 0 });
                    }
                    self.you(if species == PM_GENETIC_ENGINEER {
                        "undergo a freakish metamorphosis."
                    } else {
                        "feel a change coming over you."
                    });
                    self.polymorph_hero(crate::hero::polymorph::PolymorphOptions::default());
                }
            }
            PM_DISPLACER_BEAST => {
                let p = self.hero.properties[DISPLACED];
                if p.intrinsic == 0 && p.extrinsic.is_empty() {
                    self.toggle_displacement(None, WornSlots::empty(), true);
                }
                let n = self.rng.dice(6, 6);
                self.hero
                    .increment_intrinsic_timeout(DISPLACED, i64::from(n));
            }
            PM_DISENCHANTER => {
                // Picks an intrinsic at random and removes it.
                self.lose_random_intrinsic();
            }
            PM_DEATH | PM_PESTILENCE | PM_FAMINE => {}
            _ => {
                check_intrinsics = true;
                if species == PM_MIND_FLAYER || species == PM_MASTER_MIND_FLAYER {
                    if i32::from(self.hero.attributes.values[A_INT]) < self.attribute_maximum(A_INT)
                    {
                        if self.rng.below(2) == 0 {
                            self.print_message("Yum!  That was real brain food!");
                            self.adjust_attribute(A_INT, 1, 0);
                            check_intrinsics = false;
                        }
                    } else {
                        self.print_message("For some reason, that tasted bland.");
                    }
                }
            }
        }
        if check_intrinsics {
            self.corpse_conveys_intrinsics(species);
        }
        if catches_lycanthropy >= LOW_PM {
            self.set_hero_lycanthropy(catches_lycanthropy);
            self.retouch_equipment(crate::object::artifact_powers::DropUntouchable::Weapons);
        }
    }

    /// What eating a `species` may give for good, and to its magic.
    /// C: eat.c:cpostfx()
    fn corpse_conveys_intrinsics(&mut self, species: Species) {
        let monster_type = &self.catalog.monster_types[species.index()];
        let trippy = monster_type.has_damage_type(AD_STUN)
            || monster_type.has_damage_type(AD_HALU)
            || species == PM_VIOLET_FUNGUS;
        let magical = monster_type.has_attack_type(AT_MAGC) || species == PM_NEWT;
        if trippy {
            self.print_message("Oh wow!  Great stuff!");
            let n = self.hero.intrinsic_timeout_of(HALLUC) + 200;
            self.make_hallucinated(n, false, WornSlots::empty());
        }
        if magical {
            self.eye_of_newt_buzz();
        }
        match self.catalog.corpse_intrinsic(&mut self.rng, species) {
            Some(None) => self.gain_strength(None, 0, true),
            Some(Some(prop)) => self.give_intrinsic(prop, species),
            None => {}
        }
    }

    /// Starts on corpse `object`: 0 to go on eating it, 1 not to, 2 if it
    /// is used up.
    /// C: eat.c:eatcorpse()
    pub(super) fn eat_corpse(&mut self, object: ObjectId) -> i32 {
        let o = self.objects.get(object);
        let (species, glob, cursed, blessed) = (o.corpse_species, o.globby, o.cursed, o.blessed);
        let monster_type = &self.catalog.monster_types[species as usize];
        let (vegan, vegetarian) = (monster_type.vegan(), monster_type.vegetarian());
        let (acidic, poisonous) = (monster_type.acidic(), monster_type.poisonous());
        let (fungus, weight) = (monster_type.symbol == S_FUNGUS, monster_type.corpse_weight);
        let nutrition = monster_type.corpse_nutrition;
        let you = &self.catalog.monster_types[self.hero.current_species.index()];
        let stoneable = monster_type.flesh_petrifies()
            && !self.hero.has_property(STONE_RES)
            && !self.becomes_golem_when_stoned(Creature::Hero);
        let slimeable = species == i32::from(PM_GREEN_SLIME.0)
            && self.hero.properties[SLIMED].intrinsic == 0
            && !self.hero.unchanging()
            && !you.slimeproof();
        let nonrotting = self.catalog.non_rotting_corpse(species);
        let rises_as_zombie = self.level_extras.peek_timer(
            crate::timer::ZOMBIFY_MON,
            crate::timer::TimerArg::Object(object),
        ) != 0;
        let mut logged = false;
        if !vegan && self.hero.first_breach(|c| &mut c.unvegan) {
            self.log_animal_product(object);
            logged = true;
        }
        if !vegetarian {
            if self.hero.conduct.unvegetarian == 0 && !logged {
                self.log_meat(object, "meat");
            }
            self.violated_vegetarian();
        }
        let mut rotted = 0;
        if !nonrotting {
            let age = self.objects.peek_at_iced_corpse_age(&self.clock, object);
            rotted = (self.clock.moves - age) / (10 + i64::from(self.rng.below(20)));
            if cursed {
                rotted += 2;
            } else if blessed {
                rotted -= 2;
            }
            if rises_as_zombie {
                rotted += 5;
            }
        }
        let resists_sickness = self.resists_sickness();
        let sick = self.hero.properties[SICK].intrinsic;
        let mut told = false;
        if !glob && !stoneable && !slimeable && rotted > 5 {
            let cannibal = self.maybe_cannibal(Species(species as i16), false);
            let what = if fungus {
                "fungoid vegetation"
            } else if vegetarian {
                "protoplasm"
            } else {
                "meat"
            };
            let you = if cannibal { ", you cannibal" } else { "" };
            self.print_message(&format!("Ulch - that {what} was tainted{you}!"));
            if resists_sickness {
                self.print_message("It doesn't seem at all sickening, though...");
            } else {
                let mut time = i64::from(self.rng.range(10, 10));
                if sick != 0 && time > sick {
                    time = (sick - 1).max(1);
                }
                let name =
                    self.objects
                        .corpse_name(&self.catalog, object, Some("rotted"), CXN_NORMAL);
                self.make_sick(time, Some(&name), true, SICK_VOMITABLE);
                self.print_message("(It must have died too long ago to be safe to eat.)");
            }
            self.use_up_food(object);
            return 2;
        } else if acidic && !self.hero.has_property(ACID_RES) {
            told = true;
            self.you("have a very bad case of stomach acid.");
            let n = self.rng.roll(15);
            self.lose_hit_points(n, if glob { "acidic glob" } else { "acidic corpse" });
        } else if poisonous && self.rng.below(5) != 0 {
            told = true;
            self.print_message("Ecch - that must have been poisonous!");
            if self.hero.has_property(POISON_RES) {
                self.you("seem unaffected by the poison.");
            } else {
                // C evaluates these arguments in either order.
                let (loss, damage) = two_randoms(&mut self.rng, 4, 15);
                self.poison_strength_damage(
                    loss,
                    damage,
                    if glob {
                        "poisonous glob"
                    } else {
                        "poisonous corpse"
                    },
                );
            }
        } else if (rotted > 5 || (rotted > 3 && self.rng.below(5) != 0)) && !resists_sickness {
            told = true;
            let very = if sick != 0 { "very " } else { "" };
            self.you_feel(&format!("{very}sick."));
            let n = self.rng.roll(8);
            self.lose_hit_points(n, if glob { "rotted glob" } else { "cadaver" });
        }
        let weight = if glob {
            self.objects.get(object).weight
        } else {
            weight
        };
        self.context.action.meal.required_time = 3 + (weight >> 6) as i32;
        let mut return_code = 0;
        if !told && !nonrotting && (self.objects.get(object).erosion != 0 || self.rng.below(7) == 0)
        {
            let mut object = object;
            if self.rotten_food(object) {
                self.objects.get_mut(object).erosion = 1;
                match self.touch_food(object) {
                    Some(o) => object = o,
                    None => return 1,
                }
                return_code = 1;
            }
            if nutrition == 0 {
                if return_code == 0 {
                    self.print_message_the("corpse rots away completely.");
                }
                self.use_up_food(object);
                return_code = 2;
            }
            if return_code == 0 {
                self.consume_eaten_nutrition(object, 2);
            }
        } else if (species == i32::from(PM_COCKATRICE.0) || species == i32::from(PM_CHICKATRICE.0))
            && (self.hero.has_property(STONE_RES) || self.hero.hallucination())
        {
            self.print_message("This tastes just like chicken!");
        } else if species == i32::from(PM_FLOATING_EYE.0) && self.hero.current_species == PM_RAVEN {
            self.you("peck the eyeball with delight.");
        } else if !told && self.catalog.monster_types[species as usize].noncorporeal() {
            // A wraith should be the only noncorporeal corpse; it is not
            // "stringy", "fatty" or the like.
            let how = if self.hero.hallucination() {
                "funny."
            } else {
                "remarkable!"
            };
            self.print_message(&format!("This tastes {how}"));
        } else if !told {
            self.taste_corpse(object, rotted);
        }
        return_code
    }

    /// How corpse `object` tastes.
    /// C: eat.c:eatcorpse()
    fn taste_corpse(&mut self, object: ObjectId, rotted: i64) {
        // Tastes, or is.
        const PALATABLE: [(bool, &str); 5] = [
            (false, "okay"),
            (true, "stringy"),
            (true, "gamey"),
            (true, "fatty"),
            (true, "tough"),
        ];
        let species = self.objects.get(object).corpse_species as usize;
        let you = &self.catalog.monster_types[self.hero.current_species.index()];
        let (carnivore, herbivore) = (you.carnivorous(), you.herbivorous());
        let monster_type = &self.catalog.monster_types[species];
        let (vegan, vegetarian) = (monster_type.vegan(), monster_type.vegetarian());
        let (is_proper_name, unique) = (
            monster_type.type_is_proper_name(),
            crate::object::names::formatting::the_unique_monster(monster_type),
        );
        let yummy = if vegan {
            !carnivore && herbivore
        } else {
            carnivore && !herbivore
        };
        let palatable = (if vegetarian { herbivore } else { carnivore })
            && self.rng.below(10) != 0
            && (rotted < 1 || self.rng.below(rotted as i32 + 1) == 0);
        let name = self.food_name(object, false);
        let index = if vegetarian {
            0
        } else {
            self.rng.below(PALATABLE.len() as i32) as usize
        };
        let hallucinating = self.hero.hallucination();
        let (is, taste) = PALATABLE[index];
        let verb = if hallucinating || (palatable && is) {
            "is"
        } else {
            "tastes"
        };
        let this = if is_proper_name {
            ""
        } else if unique {
            "The "
        } else {
            "This "
        };
        let how = match (hallucinating, yummy, palatable) {
            (true, true, _) if self.hero.current_species == PM_TIGER => "gr-r-reat",
            (true, true, _) => "gnarly",
            (true, _, true) => "copacetic",
            (true, ..) => "grody",
            (_, true, _) => "delicious",
            (_, _, true) => taste,
            _ => "terrible",
        };
        let name =
            if nethack_data::support::util::compare_ignore_case_n(name.as_bytes(), b"the ", 4) == 0
            {
                &name[4..]
            } else {
                &name
            };
        let end = if yummy || !palatable { '!' } else { '.' };
        self.print_message(&format!("{this}{name} {verb} {how}{end}"));
    }
}

impl ObjectStore {
    /// The age of corpse `object`, which ice slows.
    /// C: mkobj.c:peek_at_iced_corpse_age()
    pub(crate) fn peek_at_iced_corpse_age(&self, clock: &Clock, object: ObjectId) -> i64 {
        const ROT_ICE_ADJUSTMENT: i64 = 2;
        let o = self.get(object);
        let mut age = o.age;
        if o.kind == CORPSE && o.recharge_count != 0 {
            age += (clock.moves - o.age) * (ROT_ICE_ADJUSTMENT - 1) / ROT_ICE_ADJUSTMENT;
        }
        age
    }
}

impl Catalog {
    /// Whether eating a `species` can give property `prop`.
    /// C: eat.c:intrinsic_possible()
    pub(crate) fn intrinsic_possible(&self, prop: u8, species: Species) -> bool {
        let monster_type = &self.monster_types[species.index()];
        let conveys = |resistance: u8| monster_type.conveys & resistance != 0;
        match prop {
            FIRE_RES => conveys(MR_FIRE),
            SLEEP_RES => conveys(MR_SLEEP),
            COLD_RES => conveys(MR_COLD),
            DISINT_RES => conveys(MR_DISINT),
            SHOCK_RES => conveys(MR_ELEC),
            POISON_RES => conveys(MR_POISON),
            ACID_RES => conveys(MR_ACID),
            STONE_RES => conveys(MR_STONE),
            TELEPORT => monster_type.can_teleport(),
            TELEPORT_CONTROL => monster_type.control_teleport(),
            TELEPAT => monster_type.telepathic(),
            _ => false,
        }
    }

    /// Whether eating a `species` gives property `prop`, which it can.
    /// C: eat.c:should_givit()
    pub(crate) fn should_give_intrinsic(
        &self,
        rng: &mut GameRng,
        prop: u8,
        species: Species,
    ) -> bool {
        let chance = match prop {
            POISON_RES => {
                if (species == PM_KILLER_BEE || species == PM_SCORPION) && rng.below(4) == 0 {
                    1
                } else {
                    15
                }
            }
            TELEPORT => 10,
            TELEPORT_CONTROL => 12,
            TELEPAT => 1,
            _ => 15,
        };
        i32::from(self.monster_types[species.index()].level) > rng.below(chance)
    }

    /// C: eat.c:temp_givit()
    fn temporary_intrinsic(&self, rng: &mut GameRng, prop: u8, species: Species) -> bool {
        let chance = match prop {
            STONE_RES => 6,
            ACID_RES => 3,
            _ => return false,
        };
        i32::from(self.monster_types[species.index()].level) > rng.below(chance)
    }

    /// What eating a `species` might give: a property, or strength
    /// (`Some(None)`).
    /// C: eat.c:corpse_intrinsic()
    pub(crate) fn corpse_intrinsic(
        &self,
        rng: &mut GameRng,
        species: Species,
    ) -> Option<Option<u8>> {
        let strong = self.monster_types[species.index()].is_giant();
        let mut count = i32::from(strong);
        let mut prop = strong.then_some(None);
        for i in 1..=LAST_PROP {
            if !self.intrinsic_possible(i, species) {
                continue;
            }
            count += 1;
            if rng.below(count) == 0 {
                prop = Some(Some(i));
            }
        }
        if strong && count == 1 && rng.below(2) == 0 {
            prop = None;
        }
        prop
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::Object;

    /// C's intrinsic_possible() in eat.c: resistances the monster conveys
    /// (mconveys, not what it resists), teleportitis and teleport control
    /// from its flags, and telepathy from floating eyes and mind flayers.
    #[test]
    fn corpses_can_give_what_their_monster_conveys() {
        let catalog = Catalog::default();
        for (prop, species, possible) in [
            (FIRE_RES, PM_RED_DRAGON, true),
            (COLD_RES, PM_RED_DRAGON, false),
            (FIRE_RES, PM_NEWT, false),
            (DISINT_RES, PM_BLACK_DRAGON, true),
            (SHOCK_RES, PM_BLUE_DRAGON, true),
            (POISON_RES, PM_KILLER_BEE, true),
            (SLEEP_RES, PM_ACID_BLOB, false),
            (ACID_RES, PM_ACID_BLOB, true),
            (STONE_RES, PM_LIZARD, true),
            (TELEPORT, PM_TENGU, true),
            (TELEPORT_CONTROL, PM_TENGU, true),
            (TELEPORT, PM_NEWT, false),
            (TELEPAT, PM_FLOATING_EYE, true),
            (TELEPAT, PM_MIND_FLAYER, true),
            (TELEPAT, PM_MASTER_MIND_FLAYER, true),
            (TELEPAT, PM_TENGU, false),
            (SEE_INVIS, PM_FLOATING_EYE, false),
        ] {
            assert_eq!(
                catalog.intrinsic_possible(prop, species),
                possible,
                "{prop} {species:?}"
            );
        }
    }

    /// C's peek_at_iced_corpse_age() in mkobj.c: a corpse on ice ages at
    /// half speed (ROT_ICE_ADJUSTMENT 2), so it seems younger by half the
    /// turns since its age; nothing else changes.
    #[test]
    fn a_corpse_on_ice_ages_at_half_speed() {
        // (kind, on ice, age, turn, seeming age)
        let cases = [
            (CORPSE, true, 100, 200, 150),
            (CORPSE, true, 100, 201, 150),
            (CORPSE, true, 100, 100, 100),
            (CORPSE, true, 100, 90, 95),
            (CORPSE, false, 100, 200, 100),
            (EGG, true, 100, 200, 100),
        ];
        for (i, (kind, on_ice, age, moves, seeming)) in cases.into_iter().enumerate() {
            let mut store = ObjectStore::default();
            let object = store.insert(Object {
                id: i as u32 + 1,
                kind,
                class: FOOD_CLASS,
                age,
                recharge_count: u8::from(on_ice),
                quantity: 1,
                ..Object::default()
            });
            let clock = Clock {
                moves,
                ..Clock::default()
            };
            assert_eq!(
                store.peek_at_iced_corpse_age(&clock, object),
                seeming,
                "{kind:?} on ice {on_ice}, age {age}, turn {moves}"
            );
        }
    }
}

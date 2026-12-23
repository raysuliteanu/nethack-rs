// Part of nethack-rs, a modified version of NetHack 5.0.0, rewritten in Rust
// from 2026. This file is derived from eat.c, apply.c, invent.c, mkobj.c,
// rumors.c, timeout.c, do.c, attrib.c, trap.c and hack.c. The Git history
// records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// Copyright (c) Robert Patrick Rankin, 2018.
// Copyright 1988, 1989, 1990, 1992, M. Stephenson
// Copyright (c) Robert Patrick Rankin, 2013.
// NetHack may be freely redistributed.  See license for details.

//! Hunger and eating (`eat.c`).
//! C: eat.c

use crate::command::chronicle::LOG_CONDUCT;
use crate::command::item_actions::plural;
use crate::command::{ECMD_CANCEL, ECMD_OK, ECMD_TIME};
use crate::end_of_game::{Death, Killer};
use crate::game::{Game, ObjectId};
use crate::game_loop::{AfterMove, OccupationAction};
use crate::monster::traits::Creature;
use crate::object::inventory::{Chosen, ObjectSuitability};
use crate::object::names::formatting::{CXN_NORMAL, CXN_PFX_THE, CXN_SINGULAR};
use crate::tables::MonsterType;
use crate::tables::ids::*;

impl Game {
    /// The hero's nutrition drops: each turn, more with regeneration,
    /// hunger, conflict, a heavy load, rings and amulets.
    /// C: eat.c:gethungry()
    pub fn get_hungry(&mut self) {
        if self.hero.invulnerable || self.instance_flags.debug_hunger {
            return;
        }
        let monster_type = &self.monster_types[self.hero.current_species as usize];
        let eats = monster_type.carnivorous()
            || monster_type.herbivorous()
            || monster_type.metallivorous();
        // A slow metabolic rate while asleep.
        if (!self.unaware() || self.rng.below(10) == 0) && eats && !self.slow_digestion() {
            self.hero.nutrition -= 1;
        }
        // 5.0: a random trigger instead of (moves % 20).
        let accessory_roll = self.rng.below(20);
        let object_type =
            |g: &Self, o: Option<crate::game::ObjectId>| o.map(|o| g.objects.get(o).kind);
        if accessory_roll % 2 != 0 {
            // Regeneration uses up food, unless due to an artifact.
            let regeneration = self.hero.properties[REGENERATION];
            if regeneration.intrinsic & !FROMFORM != 0
                || regeneration.extrinsic & !(W_ARTI | W_WEP) != 0
            {
                self.hero.nutrition -= 1;
            }
            if self.near_capacity() > crate::hero::movement::SLT_ENCUMBER {
                self.hero.nutrition -= 1;
            }
        } else {
            if self.hunger() {
                self.hero.nutrition -= 1;
            }
            let conflict = self.hero.properties[CONFLICT];
            if conflict.intrinsic != 0 || conflict.extrinsic & !W_ARTI != 0 {
                self.hero.nutrition -= 1;
            }
            let (left_ring, right_ring) = (self.worn.left_ring, self.worn.right_ring);
            match accessory_roll {
                0 => {
                    if self.slow_digestion()
                        && object_type(self, right_ring) != Some(RIN_SLOW_DIGESTION)
                        && object_type(self, left_ring) != Some(RIN_SLOW_DIGESTION)
                    {
                        self.hero.nutrition -= 1;
                    }
                }
                4 => {
                    if let Some(l) = left_ring {
                        let ring = self.objects.get(l);
                        let extrinsic_protection = self.hero.properties[PROTECTION].extrinsic;
                        if ring.kind != MEAT_RING
                            && (ring.special != 0
                                || !self.object_types.types[ring.kind as usize].charged
                                || (ring.kind == RIN_PROTECTION
                                    && (extrinsic_protection & !W_RINGL == 0
                                        || (extrinsic_protection & !W_RINGL == W_RINGR
                                            && right_ring.is_some_and(|r| {
                                                let r = self.objects.get(r);
                                                r.kind == RIN_PROTECTION && r.special == 0
                                            })))))
                        {
                            self.hero.nutrition -= 1;
                        }
                    }
                }
                8 => {
                    if self
                        .worn
                        .amulet
                        .is_some_and(|a| self.objects.get(a).kind != FAKE_AMULET_OF_YENDOR)
                    {
                        self.hero.nutrition -= 1;
                    }
                }
                12 => {
                    if let Some(r) = right_ring {
                        let ring = self.objects.get(r);
                        let extrinsic_protection = self.hero.properties[PROTECTION].extrinsic;
                        if ring.kind != MEAT_RING
                            && (ring.special != 0
                                || !self.object_types.types[ring.kind as usize].charged
                                || (ring.kind == RIN_PROTECTION
                                    && extrinsic_protection & !W_RINGR == 0))
                        {
                            self.hero.nutrition -= 1;
                        }
                    }
                }
                16 if self.hero.special_items.amulet => self.hero.nutrition -= 1,
                _ => {}
            }
        }
        self.update_hunger_state(true);
    }

    /// Updates the hunger state from the nutrition, with its messages;
    /// `increase` is true when getting hungrier.
    /// C: eat.c:newuhs()
    pub fn update_hunger_state(&mut self, increase: bool) {
        let h = self.hero.nutrition;
        let new_hunger_state = if h > 1000 {
            SATIATED
        } else if h > 150 {
            NOT_HUNGRY
        } else if h > 50 {
            HUNGRY
        } else if h > 0 {
            WEAK
        } else {
            FAINTING
        };
        // The state of hunger at the start of a meal is kept for its end.
        if self.eating_now() || self.loop_state.force_save_hunger_state {
            self.loop_state
                .saved_hunger_state
                .get_or_insert(self.hero.hunger_state);
            self.hero.hunger_state = new_hunger_state;
            return;
        }
        if let Some(saved_hunger_state) = self.loop_state.saved_hunger_state.take() {
            self.hero.hunger_state = saved_hunger_state;
        }
        let mut new_hunger_state = new_hunger_state;
        if new_hunger_state == FAINTING {
            let tenth = h.signum() * ((h.abs() + 5) / 10);
            let fainted = self.hero.hunger_state == FAINTED;
            if fainted {
                new_hunger_state = FAINTED;
            }
            if self.hero.hunger_state <= WEAK || self.rng.below(20 - tenth) >= 19 {
                if !fainted && self.multi_turn >= 0 {
                    let duration = 10 - tenth;
                    self.stop_occupation();
                    self.you("faint from lack of food.");
                    self.increment_intrinsic_timeout(DEAF, i64::from(duration));
                    self.display_state.update_status = true;
                    self.set_multi_turn(-duration);
                    self.loop_state.multi_reason = Some("fainted from lack of food".to_owned());
                    self.loop_state.can_move_message = Some("You regain consciousness.".to_owned());
                    self.loop_state.after_move = Some(AfterMove::Unfaint);
                    new_hunger_state = FAINTED;
                    if !self.levitation() {
                        self.self_touch();
                    }
                }
            } else if h < -(100 + 10 * i32::from(self.current_attribute(A_CON))) {
                self.hero.hunger_state = STARVED;
                self.display_state.update_status = true;
                self.update_status_lines();
                self.you("die from starvation.");
                self.hero_dies(Death::Starved, Killer::By("starvation"));
                return;
            }
        }
        if new_hunger_state != self.hero.hunger_state {
            if new_hunger_state >= WEAK && self.hero.hunger_state < WEAK {
                // Overrides Fixed_abil; the status line waits for the
                // message.
                self.hero.attribute_temporary.values[A_STR] = -1;
            } else if new_hunger_state < WEAK && self.hero.hunger_state >= WEAK {
                self.hero.attribute_temporary.values[A_STR] = 0;
            }
            let busy = self.loop_state.occupation.as_ref().is_some_and(|o| {
                !matches!(o.action, OccupationAction::Eat | OccupationAction::OpenTin)
            });
            match new_hunger_state {
                HUNGRY => {
                    if self.hallucination() {
                        self.you(if !increase {
                            "now have a lesser case of the munchies."
                        } else {
                            "are getting the munchies."
                        });
                    } else {
                        let what = if !increase {
                            "only feel hungry now"
                        } else if self.hero.nutrition < 145 {
                            "feel hungry"
                        } else {
                            "are beginning to feel hungry"
                        };
                        self.you(&format!("{what}."));
                    }
                    if increase && busy {
                        self.stop_occupation();
                    }
                    self.end_running(true);
                }
                WEAK => {
                    let role = self.role.species;
                    if self.hallucination() {
                        self.print_message(if !increase {
                            "You still have the munchies."
                        } else {
                            "The munchies are interfering with your motor capabilities."
                        });
                    } else if increase
                        && (role == PM_WIZARD || self.race.species == PM_ELF || role == PM_VALKYRIE)
                    {
                        let who = if role == PM_WIZARD || role == PM_VALKYRIE {
                            self.role.name.male.unwrap_or_default()
                        } else {
                            "Elf"
                        };
                        self.print_message(&format!("{who} needs food, badly!"));
                    } else {
                        let what = if !increase {
                            "are still"
                        } else if self.hero.nutrition < 45 {
                            "feel"
                        } else {
                            "are beginning to feel"
                        };
                        self.you(&format!("{what} weak."));
                    }
                    if increase && busy {
                        self.stop_occupation();
                    }
                    self.end_running(true);
                }
                _ => {}
            }
            self.hero.hunger_state = new_hunger_state;
            self.display_state.update_status = true;
            self.update_status_lines();
            let hit_points = if self.hero_polymorphed() {
                self.hero.polymorph_hit_points
            } else {
                self.hero.hit_points
            };
            if hit_points < 1 {
                self.you("die from hunger and exhaustion.");
                self.hero_dies(Death::Starved, Killer::By("exhaustion"));
            }
        }
    }

    /// Marks an interrupted meal to be reset.
    /// C: eat.c:reset_eat()
    pub fn reset_eat(&mut self) {
        let v = &mut self.action_context.meal;
        if v.eating && !v.do_reset {
            v.do_reset = true;
        }
    }

    /// Finishes a meal that was all but eaten when it is interrupted;
    /// true if it did.
    /// C: eat.c:maybe_finished_meal()
    pub fn maybe_finished_meal(&mut self, stopping: bool) -> bool {
        let v = &self.action_context.meal;
        if !self.eating_now() || v.used_time < v.required_time {
            return false;
        }
        if stopping {
            self.loop_state.occupation = None;
        }
        self.eat_food();
        true
    }
}

/// The variety of tin that `text` starts with, or -1, and how long that is.
/// C: eat.c:tin_variety_txt()
pub(crate) fn tin_variety_named(text: &[u8]) -> (i32, usize) {
    TINTXTS[..TINTXTS.len() - 1]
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

/// Kinds of sickness.
/// C: SICK_VOMITABLE, SICK_ALL
pub const SICK_VOMITABLE: u32 = 1;
pub const SICK_NONVOMITABLE: u32 = 2;
pub const SICK_ALL: u32 = 3;

/// How suitable `object` is to eat.
/// C: eat.c:eat_ok()
fn eat_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        None if game.loop_state.allow_other_choice => ObjectSuitability::ExcludeNoninvent,
        None => ObjectSuitability::Exclude,
        Some(o) if game.is_edible(o) => ObjectSuitability::Suggest,
        Some(o) if game.objects.get(o).class == COIN_CLASS => ObjectSuitability::Exclude,
        Some(_) => ObjectSuitability::ExcludeSelectable,
    }
}

/// Whether `object` is a corpse that can be tinned.
/// C: apply.c:tinnable()
fn tinnable(game: &Game, object: ObjectId) -> bool {
    let o = game.objects.get(object);
    o.kind == CORPSE
        && o.nutrition_left == 0
        && game.monster_types[o.corpse_species as usize].corpse_nutrition != 0
}

/// C: eat.c:tin_ok()
fn tin_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        None if game.loop_state.allow_other_choice => ObjectSuitability::ExcludeNoninvent,
        None => ObjectSuitability::Exclude,
        Some(o) if game.objects.get(o).class != FOOD_CLASS => ObjectSuitability::Exclude,
        Some(o) if tinnable(game, o) => ObjectSuitability::Suggest,
        Some(_) => ObjectSuitability::ExcludeSelectable,
    }
}

/// C: eat.c:offer_ok()
fn offer_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    let Some(object) = object else {
        return if game.loop_state.allow_other_choice {
            ObjectSuitability::ExcludeNoninvent
        } else {
            ObjectSuitability::Exclude
        };
    };
    let o = game.objects.get(object);
    if o.class != FOOD_CLASS && o.class != AMULET_CLASS {
        return ObjectSuitability::Exclude;
    }
    if !matches!(o.kind, CORPSE | AMULET_OF_YENDOR | FAKE_AMULET_OF_YENDOR) {
        return ObjectSuitability::ExcludeSelectable;
    }
    let astral = game.topology.is_named(game.hero.level, "astral");
    if astral != (o.class == AMULET_CLASS) {
        ObjectSuitability::Downplay
    } else {
        ObjectSuitability::Suggest
    }
}

/// C: eat.c:tinopen_ok()
fn tin_open_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        Some(o) if game.objects.get(o).kind == TIN => ObjectSuitability::Suggest,
        _ => ObjectSuitability::Exclude,
    }
}

/// C macro: eat.c:nonrotting_corpse()
fn non_rotting_corpse(g: &Game, species: i32) -> bool {
    species == i32::from(PM_LIZARD)
        || species == i32::from(PM_LICHEN)
        || g.monster_types[species as usize].is_rider()
        || species == i32::from(PM_ACID_BLOB)
}

// Eating. A polymorphed hero's diet is in `eat_non_food.rs`.
impl Game {
    /// No meal is under way.
    /// C: zero_victual
    pub(crate) fn clear_victual(&mut self) {
        let v = &mut self.action_context.meal;
        v.piece = None;
        v.piece_id = 0;
        v.used_time = 0;
        v.required_time = 0;
        v.nutrition_modifier = 0;
        v.can_choke = false;
        v.full_warning = false;
        v.eating = false;
        v.do_reset = false;
    }

    /// Forgets a meal of `object`, which is going away.
    /// C: eat.c:food_disappears()
    pub fn food_disappears(&mut self, object: ObjectId) {
        if self.action_context.meal.piece == Some(object) {
            self.clear_victual();
        }
        if self.objects.get(object).timer_count != 0 {
            self.object_stop_timers(object);
        }
    }

    /// The nutrition of `object`.
    /// C: eat.c:obj_nutrition()
    pub fn object_nutrition(&self, object: ObjectId) -> u32 {
        let o = self.objects.get(object);
        if o.kind == CORPSE {
            u32::from(self.monster_types[o.corpse_species as usize].corpse_nutrition)
        } else if o.globby {
            o.weight
        } else {
            u32::from(self.object_types.types[o.kind as usize].nutrition)
        }
    }

    /// The part of `base` that is left of partly eaten `object`.
    /// C: eat.c:eaten_stat()
    pub fn eaten_portion(&self, base: i32, object: ObjectId) -> i32 {
        let full = i64::from(self.object_nutrition(object));
        let uneaten = i64::from(self.objects.get(object).nutrition_left).min(full);
        let left = if full == 0 {
            0
        } else {
            i64::from(base) * uneaten / full
        };
        (left as i32).max(1)
    }

    /// The name of `food`, with "the" if `with_the`.
    /// C: eat.c:food_xname()
    pub(crate) fn food_name(&mut self, food: ObjectId, with_the: bool) -> String {
        let o = self.objects.get(food);
        let mut with_the = with_the;
        let name = if o.kind == CORPSE {
            let is_proper_name =
                self.monster_types[o.corpse_species as usize].type_is_proper_name();
            let flags = CXN_SINGULAR | if with_the { CXN_PFX_THE } else { 0 };
            with_the &= !is_proper_name;
            self.corpse_name(food, None, flags)
        } else {
            self.singular(food, Game::object_name)
        };
        if with_the { self.the(&name) } else { name }
    }

    /// Royal jelly does `amount` of good or bad to a polymorphed hero.
    /// C: eat.c:fpostfx()
    fn royal_jelly_heals_form(&mut self, amount: i32) {
        self.hero.polymorph_hit_points += amount;
        self.display_state.update_status = true;
        if self.hero.polymorph_hit_points > self.hero.polymorph_max_hit_points {
            if self.rng.below(17) == 0 {
                self.set_max_hit_points(self.hero.polymorph_max_hit_points + 1);
            }
            self.hero.polymorph_hit_points = self.hero.polymorph_max_hit_points;
        } else if self.hero.polymorph_hit_points <= 0 {
            self.return_to_own_form();
        }
    }

    /// The hero, satiated, chokes on `food`.
    /// C: eat.c:choke()
    pub(crate) fn choke(&mut self, food: Option<ObjectId>) {
        let strangler = food.is_some_and(|f| self.objects.get(f).kind == AMULET_OF_STRANGULATION);
        if self.hero.hunger_state != SATIATED {
            if !strangler {
                return;
            }
        } else if self.role.species == PM_KNIGHT && self.hero.alignment.kind == 1 {
            self.adjust_alignment(-1);
            self.you_feel("like a glutton!");
        }
        self.exercise(A_CON, false);
        let hunger = self.hunger();
        let strangled = self.hero.properties[STRANGLED].intrinsic != 0;
        if self.hero_breathless() || hunger || (!strangled && self.rng.below(20) == 0) {
            if strangler {
                self.you("choke, but recover your composure.");
                return;
            }
            self.you("stuff yourself and then vomit voluminously.");
            let n = if hunger {
                self.hero.nutrition - 60
            } else {
                1000
            };
            self.more_hungry(n);
            self.vomit();
        } else {
            let meal = match food {
                Some(food) => {
                    let word = self.food_word(food);
                    self.you(&format!("choke over your {word}."));
                    if self.objects.get(food).class == COIN_CLASS {
                        None
                    } else {
                        Some(self.killer_object_name(food))
                    }
                }
                None => {
                    self.you("choke over it.");
                    None
                }
            };
            self.you("die...");
            let killer = match &meal {
                Some(meal) => Killer::By(meal),
                None if food.is_some() => Killer::An("very rich meal"),
                None => Killer::An("quick snack"),
            };
            self.hero_dies(Death::Choked, killer);
        }
    }

    /// Works out the weight of the meal again.
    /// C: eat.c:recalc_wt()
    fn recalculate_weight(&mut self) {
        if let Some(piece) = self.action_context.meal.piece {
            self.objects.get_mut(piece).weight = self.weight(piece) as u32;
        }
    }

    /// The nutrition of the next bite, for the hero's race.
    /// C: eat.c:adj_victual_nutrition()
    fn adjust_meal_nutrition(&self) -> i32 {
        let piece = self.action_context.meal.piece.expect("a meal");
        let mut nut = -self.action_context.meal.nutrition_modifier;
        match self.objects.get(piece).kind {
            LEMBAS_WAFER if self.hero_counts_as(PM_ELF, MonsterType::is_elf) => {
                nut += (nut + 2) / 4;
            }
            LEMBAS_WAFER if self.hero_counts_as(PM_ORC, MonsterType::is_orc) => {
                nut -= (nut + 2) / 4;
            }
            CRAM_RATION if self.hero_counts_as(PM_DWARF, MonsterType::is_dwarf) => {
                nut += (nut + 3) / 6;
            }
            _ => {}
        }
        nut.max(1)
    }

    /// Takes one of food `object` to eat, marking it partly eaten: `None`
    /// if it is gone.
    /// C: eat.c:touchfood()
    fn touch_food(&mut self, object: ObjectId) -> Option<ObjectId> {
        let mut object = object;
        let quantity = self.objects.get(object).quantity;
        if quantity > 1 {
            if self.carried(object) {
                object = self.split_object(object, 1);
            } else {
                self.split_object(object, quantity - 1);
            }
        }
        if self.objects.get(object).nutrition_left == 0 {
            self.pay_for_alteration(object, crate::shop::goods::Alteration::Bite);
            let nut = self.object_nutrition(object);
            self.objects.get_mut(object).nutrition_left = nut;
        }
        if self.carried(object) {
            if self.inventory_count(false) > 52 {
                self.remove_from_inventory(object);
                self.set_sell_mode(crate::shop::dealings::SellMode::DontSell);
                self.drop_free(object, false);
                self.set_sell_mode(crate::shop::dealings::SellMode::Normal);
            } else {
                self.finish_splitting(object);
            }
        }
        Some(object)
    }

    /// Ends an interrupted meal.
    /// C: eat.c:do_reset_eat()
    fn do_reset_eat(&mut self) {
        if let Some(piece) = self.action_context.meal.piece {
            self.action_context.meal.piece_id = 0;
            let object = self.touch_food(piece);
            self.action_context.meal.piece = object;
            if let Some(o) = object {
                self.action_context.meal.piece_id = self.objects.get(o).id;
                self.recalculate_weight();
            }
        }
        let v = &mut self.action_context.meal;
        v.full_warning = false;
        v.eating = false;
        v.do_reset = false;
        self.stop_occupation();
        self.update_hunger_state(false);
    }

    /// Whether `object` is on the floor with the hero.
    /// C: invent.c:obj_here()
    pub fn object_here(&self, object: ObjectId) -> bool {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        self.objects
            .next_here_chain(self.level.objects_at[crate::dungeon::level::cell_index(x, y)])
            .contains(&object)
    }

    /// Goes on eating, as an occupation: 1 if there is more.
    /// C: eat.c:eatfood()
    pub fn eat_food(&mut self) -> i32 {
        let food = self
            .action_context
            .meal
            .piece
            .filter(|&f| self.carried(f) || self.object_here(f));
        if food.is_none() {
            self.do_reset_eat();
            return 0;
        }
        if !self.action_context.meal.eating {
            return 0;
        }
        self.action_context.meal.used_time += 1;
        if self.action_context.meal.used_time <= self.action_context.meal.required_time {
            i32::from(!self.bite())
        } else {
            self.done_eating(true);
            0
        }
    }

    /// The meal is over.
    /// C: eat.c:done_eating()
    fn done_eating(&mut self, message: bool) {
        let piece = self.action_context.meal.piece.expect("a meal");
        self.objects.get_mut(piece).in_use = true;
        self.loop_state.occupation = None;
        self.update_hunger_state(false);
        if let Some(msg) = self.loop_state.can_move_message.take() {
            if message {
                self.print_message_even_if_blank(&msg);
            }
        } else if message {
            let name = self.food_name(piece, true);
            let eating = if self.hero.current_species == PM_FIRE_ELEMENTAL {
                "consuming"
            } else {
                "eating"
            };
            self.you(&format!("finish {eating} {name}."));
        }
        let o = self.objects.get(piece);
        if o.kind == CORPSE || o.globby {
            let species = o.corpse_species;
            self.corpse_post_effects(species as i16);
        } else {
            self.food_post_effects(piece);
        }
        if self.carried(piece) {
            self.use_up(piece);
        } else {
            self.use_up_count(piece, 1);
        }
        self.clear_victual();
    }

    /// The conducts eating a `species` breaks.
    /// C: eat.c:eating_conducts()
    pub(crate) fn eating_conducts(&mut self, species: i16) {
        let monster_type = &self.monster_types[species as usize];
        let (vegan, vegetarian) = (monster_type.vegan(), monster_type.vegetarian());
        let name = monster_type.names[2].unwrap_or_default();
        // Only the first breach of a meal is logged.
        let mut logged = self.first_breach(|c| &mut c.food);
        if logged {
            self.live_log(LOG_CONDUCT, &format!("ate for the first time - {name}"));
        }
        if !vegan && self.first_breach(|c| &mut c.unvegan) && !logged {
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
    pub(crate) fn log_animal_product(&mut self, food: ObjectId) {
        let what = self.food_name(food, false);
        let what = crate::object::names::grammar::an(&what);
        let text = format!("consumed animal products for the first time, by eating {what}");
        self.live_log(LOG_CONDUCT, &text);
    }

    /// Logs the first time the hero tastes `meat`, in `food`.
    pub(crate) fn log_meat(&mut self, food: ObjectId, meat: &str) {
        let what = self.food_name(food, false);
        let what = crate::object::names::grammar::an(&what);
        let text = format!("tasted {meat} for the first time, by eating {what}");
        self.live_log(LOG_CONDUCT, &text);
    }

    /// C: eat.c:violated_vegetarian()
    pub(crate) fn violated_vegetarian(&mut self) {
        self.hero.conduct.unvegetarian += 1;
        if self.role.species == PM_MONK {
            self.you_feel("guilty.");
            self.adjust_alignment(-1);
        }
    }

    /// C macro: eat.c:CANNIBAL_ALLOWED()
    fn cannibal_allowed(&self) -> bool {
        self.role.species == PM_CAVE_DWELLER || self.race.species == PM_ORC
    }

    /// Whether eating a `species` was eating the hero's own kind, which has
    /// its price.
    /// C: eat.c:maybe_cannibal()
    pub(crate) fn maybe_cannibal(&mut self, species: i16, allow_message: bool) -> bool {
        if self.moves == self.loop_state.ate_brains {
            return false;
        }
        self.loop_state.ate_brains = self.moves;
        // Non-cannibalistic heroes shouldn't eat own species ever and also
        // shouldn't eat current species when polymorphed.
        let eaten = self.monster_types[species as usize];
        let own = eaten.your_race(self.race.self_mask);
        let polymorphed = self.hero_polymorphed();
        let you = &self.monster_types[self.hero.current_species as usize];
        let lycanthropy = self.hero.lycanthropy;
        let kin = own
            || (polymorphed && crate::monster::monster_type::same_race(you, &eaten))
            || (lycanthropy >= LOW_PM
                && crate::monster::lycanthropy::were_form_like(species) == lycanthropy);
        if self.cannibal_allowed() || !kin {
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
        self.change_luck(-n as i8);
        true
    }

    /// What eating a `species` does at the first bite.
    /// C: eat.c:cprefx()
    fn corpse_pre_effects(&mut self, species: i16) {
        self.maybe_cannibal(species, true);
        let monster_type = &self.monster_types[species as usize];
        let (acidic, stone) = (monster_type.acidic(), monster_type.flesh_petrifies());
        if stone && !self.resists_stoning(Creature::Hero) && !self.stone_makes_golem() {
            // If food was a tin, use it up early to keep it out of bones.
            if let Some(tin) = self.action_context.tin.tin {
                self.use_up_tin(tin);
            }
            let name = self.monster_types[species as usize].names[2].expect("a name");
            self.you("turn to stone.");
            let cause = format!("tasting {name} meat");
            self.hero_dies(Death::Petrified, Killer::By(&cause));
            if self.action_context.meal.piece.is_some() {
                self.action_context.meal.eating = false;
            }
            return; // Life-saved.
        }
        match species {
            PM_LITTLE_DOG | PM_DOG | PM_LARGE_DOG | PM_KITTEN | PM_HOUSECAT | PM_LARGE_CAT => {
                if !self.cannibal_allowed() {
                    let name = self.monster_types[species as usize].names[2].expect("a name");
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
                let name = self.monster_types[species as usize].names[2].expect("a name");
                let cause = format!("unwisely ate the body of {name}");
                self.hero_dies(Death::Died, Killer::Plain(&cause));
                // Life-saving needed to reach here.
                self.exercise(A_WIS, false);
                // Revive an actual corpse; can't do that if it was a tin.
                if let Some(piece) = self.action_context.meal.piece
                    && self.objects.get(piece).kind == CORPSE
                    && self.revive_corpse(piece)
                {
                    self.clear_victual();
                }
            }
            _ => {
                let you = &self.monster_types[self.hero.current_species as usize];
                if species == PM_GREEN_SLIME
                    && self.hero.properties[SLIMED].intrinsic == 0
                    && !self.unchanging()
                    && !you.slimeproof()
                {
                    self.you("don't feel very well.");
                    self.make_slimed(10, None);
                    self.delayed_killer(SLIMED, Killer::An(""));
                }
                if acidic && self.hero.properties[STONED].intrinsic != 0 {
                    self.fix_petrification();
                }
            }
        }
    }

    /// Stops the hero turning to stone.
    /// C: eat.c:fix_petrification()
    pub fn fix_petrification(&mut self) {
        let msg = if self.hallucination() {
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

    /// Whether eating a `species` can give property `prop`.
    /// C: eat.c:intrinsic_possible()
    pub(crate) fn intrinsic_possible(&self, prop: u8, species: i16) -> bool {
        let monster_type = &self.monster_types[species as usize];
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
    pub(crate) fn should_give_intrinsic(&mut self, prop: u8, species: i16) -> bool {
        let chance = match prop {
            POISON_RES => {
                if (species == PM_KILLER_BEE || species == PM_SCORPION) && self.rng.below(4) == 0 {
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
        i32::from(self.monster_types[species as usize].level) > self.rng.below(chance)
    }

    /// C: eat.c:temp_givit()
    fn temporary_intrinsic(&mut self, prop: u8, species: i16) -> bool {
        let chance = match prop {
            STONE_RES => 6,
            ACID_RES => 3,
            _ => return false,
        };
        i32::from(self.monster_types[species as usize].level) > self.rng.below(chance)
    }

    /// Perhaps gives the hero property `prop` from eating a `species`.
    /// C: eat.c:givit()
    fn give_intrinsic(&mut self, prop: u8, species: i16) {
        if !self.should_give_intrinsic(prop, species) && !self.temporary_intrinsic(prop, species) {
            return;
        }
        let hallucinating = self.hallucination();
        if prop == ACID_RES || prop == STONE_RES {
            if !self.has_property(prop) {
                let how = match (prop, hallucinating) {
                    (ACID_RES, true) => "secure from flashbacks",
                    (ACID_RES, false) => "less concerned about being harmed by acid",
                    (_, true) => "unusually limber",
                    _ => "less concerned about becoming petrified",
                };
                self.you_feel(&format!("{how}."));
            }
            let n = self.rng.dice(3, 6);
            self.increment_intrinsic_timeout(prop, i64::from(n));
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
                let how = if self.has_property(POISON_RES) {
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
        if prop == TELEPAT && self.blind() {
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
            self.display_state.update_status = true;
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
        let hallucinating = self.hallucination();
        let shape = if hallucinating {
            "an orange"
        } else {
            "a pile of gold"
        };
        // You're changing form.
        if self.first_breach(|c| &mut c.polymorphed_self) {
            let text = format!("changed form for the first time by mimicking {shape}");
            self.live_log(LOG_CONDUCT, &text);
        }
        self.you_cant(&format!("resist the temptation to mimic {shape}."));
        // A pile of gold can't ride.
        if self.hero.steed.is_some() {
            self.dismount(crate::monster::death::DismountReason::Fell);
        }
        self.set_multi_turn(-turns);
        self.loop_state.multi_reason = Some("pretending to be a pile of gold".to_owned());
        let own = crate::object::names::grammar::an(if self.hero_polymorphed() {
            self.hero_form_name()
        } else {
            self.race.noun.expect("a race noun")
        });
        self.loop_state.can_move_message = Some(if hallucinating {
            format!("You suddenly dread being peeled and mimic {own} again!")
        } else {
            format!("You now prefer mimicking {own} again.")
        });
        self.loop_state.after_move = Some(crate::game_loop::AfterMove::StopMimicking);
        self.hero.appearance_type = crate::monster::creation::APPEARANCE_OBJECT;
        self.hero.appearance = if hallucinating { ORANGE } else { GOLD_PIECE } as u32;
        let hero = self.hero.position;
        self.update_location(hero.x, hero.y);
        self.cursor_on_hero();
        // Make gold symbol show up now.
        let map = self.windows.map;
        self.window.display_window(map, true);
    }

    /// What eating all of a `species` does.
    /// C: eat.c:cpostfx()
    pub(crate) fn corpse_post_effects(&mut self, species: i16) {
        let mut check_intrinsics = false;
        let mut catches_lycanthropy = NON_PM;
        match species {
            PM_WRAITH => self.gain_experience_level(false),
            PM_HUMAN_WERERAT | PM_HUMAN_WEREJACKAL | PM_HUMAN_WEREWOLF => {
                catches_lycanthropy = crate::monster::lycanthropy::other_were_form(species);
            }
            PM_NURSE => {
                if self.hero_polymorphed() {
                    self.hero.polymorph_hit_points = self.hero.polymorph_max_hit_points;
                } else {
                    self.hero.hit_points = self.hero.max_hit_points;
                }
                let talk = self.hero.creamed == 0;
                self.make_blinded(0, talk);
                self.display_state.update_status = true;
                check_intrinsics = true;
            }
            PM_STALKER | PM_YELLOW_LIGHT | PM_GIANT_BAT | PM_BAT => {
                if species == PM_STALKER {
                    if !self.invisible() {
                        let n = self.rng.range(100, 50);
                        self.set_intrinsic_timeout(INVIS, i64::from(n));
                        if !self.blind() && self.hero.properties[INVIS].blocked == 0 {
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
                    let n = self.intrinsic_timeout_of(STUNNED) + 30;
                    self.make_stunned(n, false);
                }
            }
            PM_GIANT_MIMIC | PM_LARGE_MIMIC | PM_SMALL_MIMIC => {
                if self.monster_types[self.hero.current_species as usize].symbol != S_MIMIC
                    && !self.unchanging()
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
                if self.intrinsic_timeout_of(STUNNED) > 2 {
                    self.make_stunned(2, false);
                }
                if self.intrinsic_timeout_of(CONFUSION) > 2 {
                    self.make_confused(2, false);
                }
                check_intrinsics = true;
            }
            PM_CHAMELEON | PM_DOPPELGANGER | PM_SANDESTIN | PM_GENETIC_ENGINEER => {
                if self.unchanging() {
                    self.you_feel("momentarily different.");
                } else {
                    // Polymorphing is potentially fatal; if food is a tin, use
                    // it up early to keep it out of bones.
                    if let Some(tin) = self.action_context.tin.tin {
                        self.use_up_tin(tin);
                        // Most tin effects end up being skipped.
                        let eats_metal =
                            self.monster_types[self.hero.current_species as usize].metallivorous();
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
                if p.intrinsic == 0 && p.extrinsic == 0 {
                    self.toggle_displacement(None, 0, true);
                }
                let n = self.rng.dice(6, 6);
                self.increment_intrinsic_timeout(DISPLACED, i64::from(n));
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
    fn corpse_conveys_intrinsics(&mut self, species: i16) {
        let monster_type = &self.monster_types[species as usize];
        let trippy = monster_type.has_damage_type(AD_STUN)
            || monster_type.has_damage_type(AD_HALU)
            || species == PM_VIOLET_FUNGUS;
        let magical = monster_type.has_attack_type(AT_MAGC) || species == PM_NEWT;
        if trippy {
            self.print_message("Oh wow!  Great stuff!");
            let n = self.intrinsic_timeout_of(HALLUC) + 200;
            self.make_hallucinated(n, false, 0);
        }
        if magical {
            self.eye_of_newt_buzz();
        }
        match self.corpse_intrinsic(species) {
            Some(None) => self.gain_strength(None, 0, true),
            Some(Some(prop)) => self.give_intrinsic(prop, species),
            None => {}
        }
    }

    /// What eating a `species` might give: a property, or strength
    /// (`Some(None)`).
    /// C: eat.c:corpse_intrinsic()
    pub(crate) fn corpse_intrinsic(&mut self, species: i16) -> Option<Option<u8>> {
        let strong = self.monster_types[species as usize].is_giant();
        let mut count = i32::from(strong);
        let mut prop = strong.then_some(None);
        for i in 1..=LAST_PROP {
            if !self.intrinsic_possible(i, species) {
                continue;
            }
            count += 1;
            if self.rng.below(count) == 0 {
                prop = Some(Some(i));
            }
        }
        if strong && count == 1 && self.rng.below(2) == 0 {
            prop = None;
        }
        prop
    }

    /// Uses up tin `tin`.
    /// C: eat.c:use_up_tin()
    fn use_up_tin(&mut self, tin: ObjectId) {
        if self.carried(tin) {
            self.use_up(tin);
        } else {
            self.use_up_count(tin, 1);
        }
        self.action_context.tin.tin = None;
        self.action_context.tin.tin_id = 0;
    }

    /// The hero pays for the tin they opened, if it is a shop's: the one tin.
    /// C: eat.c:costly_tin()
    fn pay_for_tin(&mut self, alteration: crate::shop::goods::Alteration) -> ObjectId {
        let mut tin = self.action_context.tin.tin.expect("a tin");
        let o = self.objects.get(tin);
        let costly = if self.carried(tin) {
            o.unpaid
        } else {
            self.is_costly_spot(o.x, o.y) && !o.no_charge
        };
        if costly {
            if o.quantity > 1 {
                tin = self.split_object(tin, 1);
                self.action_context.tin.tin = Some(tin);
                self.action_context.tin.tin_id = self.objects.get(tin).id;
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
        let eats_metal = self.monster_types[self.hero.current_species as usize].metallivorous();
        let tin = self.action_context.tin.tin.expect("a tin");
        let r = self.tin_variety(tin, false);
        let o = self.objects.get(tin);
        let (cursed, blessed, species) = (o.cursed, o.blessed, o.corpse_species);
        if o.trapped || (cursed && r != HOMEMADE_TIN && self.rng.below(8) == 0) {
            self.body_part_trapped("tin", false);
            let tin = self.pay_for_tin(crate::shop::goods::Alteration::Destroy);
            self.use_up_tin(tin);
            return;
        }
        self.print_message(message);
        let hallucinating = self.hallucination();
        if r == SPINACH_TIN {
            if cursed {
                let color = if self.blind() {
                    String::new()
                } else {
                    format!(" {}", self.hallucination_color(Some("green")))
                };
                self.print_message(&format!("It contains some decaying{color} substance."));
            } else {
                self.print_message("It contains spinach.");
                self.observe_object(tin);
                self.objects.get_mut(tin).known = true;
            }
            if !eats_metal && self.y_n("Eat it?") == b'n' {
                if self.flags.verbose {
                    self.you("discard the open tin.");
                }
                let tin = self.pay_for_tin(crate::shop::goods::Alteration::Open);
                self.use_up_tin(tin);
                return;
            }
            if self.first_breach(|c| &mut c.food) {
                self.live_log(LOG_CONDUCT, "ate for the first time (spinach)");
            }
            if !cursed {
                let who = if hallucinating {
                    "Swee'pea"
                } else if self.hero.properties[FIXED_ABIL].extrinsic == 0 {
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
        if species == i32::from(NON_PM) {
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
        let species = species as i16;
        let name = self.monster_types[species as usize].names[2].expect("a name");
        let chicken = species == PM_COCKATRICE || species == PM_CHICKATRICE;
        let what = if chicken && (hallucinating || self.has_property(STONE_RES)) {
            "chicken".to_owned()
        } else if hallucinating {
            let name = self.random_monster_name();
            plural(&name)
        } else if crate::object::names::formatting::the_unique_monster(
            &self.monster_types[species as usize],
        ) {
            self.the(name)
        } else if self.monster_types[species as usize].type_is_proper_name() {
            name.to_owned()
        } else {
            plural(name)
        };
        if !eats_metal {
            self.print_message(&format!("It smells like {what}."));
        }
        if !eats_metal && self.y_n("Eat it?") == b'n' {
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
        self.clear_victual();
        let (how, nut, greasy) = TINTXTS[r as usize];
        self.you(&format!("consume {how} {name}."));
        self.eating_conducts(species);
        self.observe_object(tin);
        self.objects.get_mut(tin).known = true;
        // Charge for one at pre-eating cost.
        let tin = self.pay_for_tin(crate::shop::goods::Alteration::Open);
        self.corpse_pre_effects(species);
        if self.action_context.tin.tin.is_some() {
            self.corpse_post_effects(species);
        }
        if self.action_context.tin.tin.is_none() {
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
                    self.monster_types[species as usize].corpse_nutrition,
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
            let already = self.intrinsic_timeout_of(GLIB);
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

    /// C macro: hack.h:y_n()
    pub fn y_n(&mut self, query: &str) -> u8 {
        self.ask_yes_no(query, "yn", b'n', true)
    }

    /// Goes on opening a tin, as an occupation: 1 if it is not open yet.
    /// C: eat.c:opentin()
    pub fn open_tin(&mut self) -> i32 {
        let tin = self.action_context.tin.tin.expect("a tin");
        if !self.carried(tin) && (!self.object_here(tin) || !self.can_reach_floor(true)) {
            return 0;
        }
        let used = self.action_context.tin.used_time;
        self.action_context.tin.used_time += 1;
        if used >= 50 {
            self.you("give up your attempt to open the tin.");
            return 0;
        }
        if self.action_context.tin.used_time < self.action_context.tin.required_time {
            return 1;
        }
        self.consume_tin("You succeed in opening the tin.");
        0
    }

    /// Starts opening tin `object`.
    /// C: eat.c:start_tin()
    fn start_tin(&mut self, object: ObjectId) {
        if self.monster_types[self.hero.current_species as usize].metallivorous() {
            self.action_context.tin.tin = Some(object);
            self.action_context.tin.tin_id = self.objects.get(object).id;
            self.consume_tin("You bite right into the metal tin...");
            return;
        }
        if self.monster_types[self.hero.current_species as usize].cant_wield() {
            self.you("cannot handle the tin properly to open it.");
            return;
        }
        let opener = self.worn.weapon.map(|w| {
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
                    if self.glib() {
                        let what = self.fingers_or_gloves(false);
                        self.print_message_the(&format!("tin slips from your {what}."));
                        let mut object = object;
                        if self.objects.get(object).quantity > 1 {
                            object = self.split_object(object, 1);
                        }
                        if self.carried(object) {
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
        self.action_context.tin.tin = Some(object);
        self.action_context.tin.tin_id = self.objects.get(object).id;
        if tmp == 0 {
            self.consume_tin(message.expect("opened at once"));
        } else {
            self.action_context.tin.required_time = tmp;
            self.action_context.tin.used_time = 0;
            self.set_occupation(OccupationAction::OpenTin, "opening the tin", 0);
        }
    }

    /// If the hero has fainted, wakes them up.
    /// C: eat.c:reset_faint()
    pub(crate) fn revive_if_fainted(&mut self) {
        if self.loop_state.after_move == Some(crate::game_loop::AfterMove::Unfaint) {
            self.end_multi_turn(Some("You revive."));
        }
    }

    /// The hero might hear again, on waking up.
    /// C: eat.c:Hear_again()
    pub fn hear_again(&mut self) {
        if self.rng.below(2) == 0 {
            self.make_deaf(0, false);
            self.display_state.update_status = true;
        }
    }

    /// The first bite of rotten food `object`: whether the hero passes out.
    /// C: eat.c:rottenfood()
    pub(crate) fn rotten_food(&mut self, object: ObjectId) -> bool {
        let how = if self.is_rottable(object) {
            "Rotten"
        } else {
            "Awful"
        };
        let what = self.food_word(object);
        self.print_message(&format!("Blecch!  {how} {what}!"));
        if self.rng.below(4) == 0 {
            let how = if self.hallucination() {
                "trippy"
            } else {
                self.body_part(crate::object::names::body_parts::LIGHT_HEADED)
            };
            self.you_feel(&format!("rather {how}."));
            let n = self.hero.properties[CONFUSION].intrinsic + i64::from(self.rng.dice(2, 4));
            self.make_confused(n, false);
        } else if self.rng.below(4) == 0 && !self.blind() {
            self.print_message("Everything suddenly goes dark.");
            let n = self.intrinsic_timeout_of(BLINDED) + i64::from(self.rng.dice(2, 10));
            self.make_blinded(n, false);
            if !self.blind() {
                self.your("vision quickly clears.");
            }
        } else if self.rng.below(3) == 0 {
            let duration = self.rng.roll(10);
            let (x, y) = (self.hero.position.x, self.hero.position.y);
            let how = if !self.blind() {
                "goes dark".to_owned()
            } else if self.levitation()
                || self.topology.is_named(self.hero.level, "air")
                || self.topology.is_named(self.hero.level, "water")
            {
                "you lose control of yourself".to_owned()
            } else if self.hero.steed.is_some() {
                "you slap against the saddle".to_owned()
            } else {
                format!("you slap against the {}", self.surface(x, y))
            };
            self.print_message_the(&format!("world spins and {how}."));
            self.increment_intrinsic_timeout(DEAF, i64::from(duration));
            self.display_state.update_status = true;
            self.set_multi_turn(-duration);
            self.loop_state.multi_reason = Some("unconscious from rotten food".to_owned());
            self.loop_state.can_move_message = Some("You are conscious again.".to_owned());
            self.loop_state.after_move = Some(AfterMove::HearAgain);
            return true;
        }
        false
    }

    /// C: eat.c:foodword()
    pub(crate) fn food_word(&mut self, object: ObjectId) -> &'static str {
        const FOODWORDS: [&str; 22] = [
            "meal",
            "liquid",
            "wax",
            "food",
            "meat",
            "paper",
            "cloth",
            "leather",
            "wood",
            "bone",
            "scale",
            "metal",
            "metal",
            "metal",
            "silver",
            "gold",
            "platinum",
            "mithril",
            "plastic",
            "glass",
            "rich food",
            "stone",
        ];
        let o = self.objects.get(object);
        if o.class == FOOD_CLASS {
            return "food";
        }
        let (object_type, gem, description_known) =
            (o.kind, o.class == GEM_CLASS, o.description_known);
        let material = self.object_types.types[object_type as usize].material;
        if gem && material == GLASS && description_known {
            self.make_known(object_type);
        }
        FOODWORDS[material as usize]
    }

    /// The age of corpse `object`, which ice slows.
    /// C: mkobj.c:peek_at_iced_corpse_age()
    pub fn peek_at_iced_corpse_age(&self, object: ObjectId) -> i64 {
        const ROT_ICE_ADJUSTMENT: i64 = 2;
        let o = self.objects.get(object);
        let mut age = o.age;
        if o.kind == CORPSE && o.recharge_count != 0 {
            age += (self.moves - o.age) * (ROT_ICE_ADJUSTMENT - 1) / ROT_ICE_ADJUSTMENT;
        }
        age
    }

    /// Starts on corpse `object`: 0 to go on eating it, 1 not to, 2 if it
    /// is used up.
    /// C: eat.c:eatcorpse()
    fn eat_corpse(&mut self, object: ObjectId) -> i32 {
        let o = self.objects.get(object);
        let (species, glob, cursed, blessed) = (o.corpse_species, o.globby, o.cursed, o.blessed);
        let monster_type = &self.monster_types[species as usize];
        let (vegan, vegetarian) = (monster_type.vegan(), monster_type.vegetarian());
        let (acidic, poisonous) = (monster_type.acidic(), monster_type.poisonous());
        let (fungus, weight) = (monster_type.symbol == S_FUNGUS, monster_type.corpse_weight);
        let nutrition = monster_type.corpse_nutrition;
        let you = &self.monster_types[self.hero.current_species as usize];
        let stoneable = monster_type.flesh_petrifies()
            && !self.has_property(STONE_RES)
            && !self.becomes_golem_when_stoned(Creature::Hero);
        let slimeable = species == i32::from(PM_GREEN_SLIME)
            && self.hero.properties[SLIMED].intrinsic == 0
            && !self.unchanging()
            && !you.slimeproof();
        let nonrotting = non_rotting_corpse(self, species);
        let mut logged = false;
        if !vegan && self.first_breach(|c| &mut c.unvegan) {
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
            let age = self.peek_at_iced_corpse_age(object);
            rotted = (self.moves - age) / (10 + i64::from(self.rng.below(20)));
            if cursed {
                rotted += 2;
            } else if blessed {
                rotted -= 2;
            }
        }
        let resists_sickness = self.resists_sickness();
        let sick = self.hero.properties[SICK].intrinsic;
        let mut told = false;
        if !glob && !stoneable && !slimeable && rotted > 5 {
            let cannibal = self.maybe_cannibal(species as i16, false);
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
                let name = self.corpse_name(object, Some("rotted"), CXN_NORMAL);
                self.make_sick(time, Some(&name), true, SICK_VOMITABLE);
                self.print_message("(It must have died too long ago to be safe to eat.)");
            }
            self.use_up_food(object);
            return 2;
        } else if acidic && !self.has_property(ACID_RES) {
            told = true;
            self.you("have a very bad case of stomach acid.");
            let n = self.rng.roll(15);
            self.lose_hit_points(n, if glob { "acidic glob" } else { "acidic corpse" });
        } else if poisonous && self.rng.below(5) != 0 {
            told = true;
            self.print_message("Ecch - that must have been poisonous!");
            if self.has_property(POISON_RES) {
                self.you("seem unaffected by the poison.");
            } else {
                // C evaluates these arguments in either order.
                let (loss, damage) = self.two_randoms(4, 15);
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
        self.action_context.meal.required_time = 3 + (weight >> 6) as i32;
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
        } else if (species == i32::from(PM_COCKATRICE) || species == i32::from(PM_CHICKATRICE))
            && (self.has_property(STONE_RES) || self.hallucination())
        {
            self.print_message("This tastes just like chicken!");
        } else if species == i32::from(PM_FLOATING_EYE) && self.hero.current_species == PM_RAVEN {
            self.you("peck the eyeball with delight.");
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
        let you = &self.monster_types[self.hero.current_species as usize];
        let (carnivore, herbivore) = (you.carnivorous(), you.herbivorous());
        let monster_type = &self.monster_types[species];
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
        let hallucinating = self.hallucination();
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
        let name = if crate::support::util::compare_ignore_case_n(name.as_bytes(), b"the ", 4) == 0
        {
            &name[4..]
        } else {
            &name
        };
        let end = if yummy || !palatable { '!' } else { '.' };
        self.print_message(&format!("{this}{name} {verb} {how}{end}"));
    }

    /// `rnd(a)` and `rnd(b)`, both arguments of one C call, in the order
    /// this lane's C compiler evaluates them (UB-022).
    fn two_randoms(&mut self, a: i32, b: i32) -> (i32, i32) {
        if crate::rng::C_ARGS_RIGHT_TO_LEFT {
            let b = self.rng.roll(b);
            (self.rng.roll(a), b)
        } else {
            let a = self.rng.roll(a);
            (a, self.rng.roll(b))
        }
    }

    /// Uses up one of food `object`, carried or on the floor.
    fn use_up_food(&mut self, object: ObjectId) {
        if self.carried(object) {
            self.use_up(object);
        } else {
            self.use_up_count(object, 1);
        }
    }

    /// Starts eating `object`.
    /// C: eat.c:start_eating()
    fn start_eating(&mut self, object: ObjectId, already_partly_eaten: bool) {
        let v = &mut self.action_context.meal;
        v.full_warning = false;
        v.do_reset = false;
        v.eating = true;
        let o = self.objects.get(object);
        if o.kind == CORPSE || o.globby {
            let species = o.corpse_species as i16;
            self.corpse_pre_effects(species);
            if self.action_context.meal.piece.is_none() || !self.action_context.meal.eating {
                return;
            }
        }
        let had_move_message = self.loop_state.can_move_message.is_some();
        if self.bite() {
            // Choked and lived: finish what is nearly done.
            self.action_context.meal.used_time += 1;
            if self.action_context.meal.used_time >= self.action_context.meal.required_time {
                let save = self.loop_state.can_move_message.clone();
                if !had_move_message {
                    self.loop_state.can_move_message = None;
                }
                self.done_eating(false);
                if !had_move_message {
                    self.loop_state.can_move_message = save;
                }
            }
            return;
        }
        self.action_context.meal.used_time += 1;
        if self.action_context.meal.used_time >= self.action_context.meal.required_time {
            let message = self.action_context.meal.required_time > 1 || already_partly_eaten;
            self.done_eating(message);
            return;
        }
        let name = self.food_name(object, true);
        self.set_occupation(OccupationAction::Eat, &format!("eating {name}"), 0);
    }

    /// Monsters near the hero that can smell flee from garlic.
    /// C: eat.c:garlic_breath()
    fn breathe_garlic(&mut self) {
        let mut next = self.level.monsters;
        while let Some(monster) = next {
            let m = self.monsters.get(monster);
            next = m.next;
            if !m.is_dead()
                && !m.is_off_map()
                && self.monster_type_of(monster).olfaction()
                && self.distance_to_hero(m.x, m.y) < 7
            {
                self.monster_flees(monster, 0, false, false);
            }
        }
    }

    /// What food `object`, not a corpse or a tin, does at the first bite:
    /// false to stop.
    /// C: eat.c:fprefx()
    fn food_pre_effects(&mut self, object: ObjectId) -> bool {
        let o = self.objects.get(object);
        let (object_type, cursed, special) = (o.kind, o.cursed, o.special);
        let (age, species) = (o.age, o.corpse_species);
        let hallucinating = self.hallucination();
        let orc = self.hero_counts_as(PM_ORC, MonsterType::is_orc);
        let elf = self.hero_counts_as(PM_ELF, MonsterType::is_elf);
        let you = self.monster_types[self.hero.current_species as usize];
        match object_type {
            EGG if species == i32::from(PM_PYROLISK) => {
                if self.carried(object) {
                    self.use_up(object);
                } else {
                    self.use_up_count(object, 1);
                }
                let damage = self.rng.dice(3, 6);
                let hero = self.hero.position;
                self.explode(
                    hero.x,
                    hero.y,
                    crate::combat::explosions::MONSTER_FIREBALL,
                    damage,
                    crate::combat::explosions::BlastSource::Magic,
                    crate::combat::explosions::BlastLook::Fiery,
                    false,
                );
                return false;
            }
            EGG => {
                // C stale_egg()
                if self.moves - age > 2 * 200 {
                    self.print_message("Ugh.  Rotten egg.");
                    let n = self.intrinsic_timeout_of(VOMITING) + i64::from(self.rng.dice(10, 4));
                    self.make_vomiting(n, true);
                } else {
                    self.food_feedback(object);
                }
            }
            FOOD_RATION => {
                if self.hero.nutrition <= 200 {
                    self.print_message(if hallucinating {
                        "Oh wow, like, superior, man!"
                    } else {
                        "This food really hits the spot!"
                    });
                } else if self.hero.nutrition < 700 {
                    let stomach = self.body_part(crate::object::names::body_parts::STOMACH);
                    self.print_message(&format!("This satiates your {stomach}!"));
                }
            }
            TRIPE_RATION => {
                if you.carnivorous() && !you.humanoid() {
                    self.print_message("This tripe ration is surprisingly good!");
                } else if orc {
                    self.print_message(if hallucinating {
                        "Tastes great!  Less filling!"
                    } else {
                        "Mmm, tripe... not bad!"
                    });
                } else {
                    self.print_message("Yak - dog food!");
                    self.more_experienced(1, 0);
                    self.check_new_experience_level();
                    if self.rng.below(2) != 0 && !self.cannibal_allowed() {
                        let n = self.rng.range(self.action_context.meal.required_time, 14);
                        self.make_vomiting(i64::from(n), false);
                    }
                }
            }
            LEMBAS_WAFER if orc => self.print_message("!#?&* elf kibble!"),
            LEMBAS_WAFER if elf => self.print_message("A little goes a long way."),
            LEMBAS_WAFER | MEATBALL | MEAT_STICK | ENORMOUS_MEATBALL | MEAT_RING => {
                self.food_feedback(object);
            }
            CLOVE_OF_GARLIC if you.is_undead() => {
                let n = self.rng.range(self.action_context.meal.required_time, 5);
                self.make_vomiting(i64::from(n), false);
            }
            CLOVE_OF_GARLIC => {
                self.breathe_garlic();
                self.food_feedback(object);
            }
            SLIME_MOLD if !cursed && i32::from(special) == self.action_context.current_fruit => {
                let name = self.singular(object, Game::object_name);
                let how = if hallucinating { "primo" } else { "yummy" };
                self.print_message(&format!("My, this is a {how} {name}!"));
            }
            APPLE if cursed && !self.has_property(SLEEP_RES) => {}
            // Only a Mac's C prints this.
            APPLE if cfg!(target_os = "macos") => {
                self.print_message("Delicious!  Must be a Macintosh!");
            }
            APPLE | PEAR => {
                if hallucinating {
                    let x = self.rng.roll(100);
                    let what = if x <= 75 {
                        "Segmentation fault"
                    } else if x <= 99 {
                        "Bus error"
                    } else {
                        "Yo' mama"
                    };
                    self.print_message(&format!("{what} -- core dumped."));
                } else {
                    self.print_message("Core dumped.");
                }
            }
            _ => self.food_feedback(object),
        }
        true
    }

    /// How food `object` tastes.
    fn food_feedback(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let hallucinating = self.hallucination();
        let how = if o.cursed {
            if hallucinating { "grody!" } else { "terrible!" }
        } else if matches!(o.kind, CRAM_RATION | K_RATION | C_RATION) {
            "bland."
        } else if hallucinating {
            "gnarly!"
        } else {
            "delicious!"
        };
        let name = self.singular(object, Game::object_name);
        self.print_message(&format!("This {name} is {how}"));
    }

    /// What food `object`, not a corpse, does when it is all eaten.
    /// C: eat.c:fpostfx()
    fn food_post_effects(&mut self, object: ObjectId) {
        let o = self.objects.get(object);
        let (object_type, cursed, species) = (o.kind, o.cursed, o.corpse_species);
        match object_type {
            SPRIG_OF_WOLFSBANE => {
                let you = &self.monster_types[self.hero.current_species as usize];
                if self.hero.lycanthropy >= LOW_PM || you.is_were() {
                    self.hero_turns_back(true);
                }
            }
            CARROT if self.engulfer_can_blind_hero() => {}
            CARROT => {
                let n = i64::from(self.hero.creamed);
                self.make_blinded(n, true);
            }
            FORTUNE_COOKIE => {
                let truth = self.blessing_sign(object);
                self.read_fortune_cookie(truth);
                if !self.blind() {
                    self.becomes_literate("reading the fortune inside a cookie");
                }
            }
            LUMP_OF_ROYAL_JELLY => {
                if self.hero.current_species == PM_KILLER_BEE
                    && !self.unchanging()
                    && self.become_monster(PM_QUEEN_BEE)
                {
                    return;
                }
                self.gain_strength(Some(object), 1, true);
                let n = self.rng.roll(20);
                if self.hero_polymorphed() {
                    self.royal_jelly_heals_form(if cursed { -n } else { n });
                    if !cursed {
                        self.heal_legs(0);
                    }
                    return;
                }
                self.hero.hit_points += if cursed { -n } else { n };
                self.display_state.update_status = true;
                if self.hero.hit_points > self.hero.max_hit_points {
                    if self.rng.below(17) == 0 {
                        self.set_max_hit_points(self.hero.max_hit_points + 1);
                    }
                    self.hero.hit_points = self.hero.max_hit_points;
                } else {
                    if self.hero.hit_points <= 0 {
                        self.hero_dies(Death::Poisoned, Killer::An("rotten lump of royal jelly"));
                    }
                }
                if !cursed {
                    self.heal_legs(0);
                }
            }
            EGG => {
                if species >= 0
                    && self.monster_types[species as usize].flesh_petrifies()
                    && !self.resists_stoning(Creature::Hero)
                    && !self.stone_makes_golem()
                    && !self.resists_stoning(Creature::Hero)
                    && self.hero.properties[STONED].intrinsic == 0
                {
                    let name = self.monster_types[species as usize].names[2].expect("a name");
                    self.make_stoned(5, None, Some(Killer::An(&format!("{name} egg"))));
                }
            }
            EUCALYPTUS_LEAF => {
                if self.hero.properties[SICK].intrinsic != 0 && !cursed {
                    self.make_sick(0, None, true, SICK_ALL);
                }
                if self.hero.properties[VOMITING].intrinsic != 0 && !cursed {
                    self.make_vomiting(0, true);
                }
            }
            APPLE if cursed && !self.has_property(SLEEP_RES) => {
                if self.race.species == PM_DWARF && self.hallucination() {
                    self.verbalize("Heigh-ho, ho-hum, I think I'll skip work today.");
                } else if self.deaf() || !self.flags.acoustics {
                    self.you("fall asleep.");
                } else {
                    self.you_hear("sinister laughter as you fall asleep...");
                }
                let n = self.rng.range(11, 20);
                self.fall_asleep(-n, true);
            }
            _ => {}
        }
    }

    /// Reads the fortune in a cookie: true or false as `truth` says.
    /// C: rumors.c:outrumor()
    pub(crate) fn read_fortune_cookie(&mut self, truth: i32) {
        const FORTUNE: &str = "This cookie has a scrap of paper inside.";
        if self.hero.hunger_state == FAINTED {
            return;
        }
        self.print_message(FORTUNE);
        if self.blind() {
            self.print_message("What a pity that you cannot read it!");
            return;
        }
        let line = {
            // C works out the rumor before it says anything.
            self.get_rumor(truth, false)
        };
        self.print_message("It reads:");
        self.print_message(&line);
    }

    /// The hero falls asleep for `-how_long` turns.
    /// C: timeout.c:fall_asleep()
    pub fn fall_asleep(&mut self, how_long: i32, wake_message: bool) {
        self.stop_occupation();
        self.set_multi_turn(how_long);
        self.loop_state.multi_reason = Some("sleeping".to_owned());
        self.hero.fell_asleep_at = self.moves;
        self.loop_state.can_move_message = Some(
            if wake_message {
                "You wake up."
            } else {
                "You can move again."
            }
            .to_owned(),
        );
    }

    /// Heals the hero's wounded legs.
    /// C: do.c:heal_legs()
    pub fn heal_legs(&mut self, how: i32) {
        let legs = self.hero.properties[WOUNDED_LEGS];
        if legs.intrinsic == 0 && legs.extrinsic == 0 {
            return;
        }
        self.display_state.update_status = true;
        if self.hero.attribute_temporary.values[A_DEX] < 0 {
            self.hero.attribute_temporary.values[A_DEX] += 1;
        }
        if how != 2 && self.hero.steed.is_none() {
            let both = W_RINGL | W_RINGR;
            let mut name = self
                .body_part(crate::object::names::body_parts::LEG)
                .to_owned();
            if legs.extrinsic & both == both {
                name = plural(&name);
            }
            let feel = crate::object::names::grammar::verb_tense(Some(&name), "feel");
            self.your(&format!("{name} {feel} better."));
        }
        self.hero.properties[WOUNDED_LEGS].intrinsic = 0;
        self.hero.properties[WOUNDED_LEGS].extrinsic = 0;
        if how == 0 {
            self.encumbrance_message();
        }
    }

    /// Sets the hero's most hit points.
    /// C: attrib.c:setuhpmax()
    pub fn set_max_hit_points(&mut self, new_max: i32) {
        if !self.hero_polymorphed() {
            self.set_own_max_hit_points(new_max);
            return;
        }
        let hero = &mut self.hero;
        if new_max != hero.polymorph_max_hit_points || hero.polymorph_hit_points > new_max {
            hero.polymorph_max_hit_points = new_max;
            hero.polymorph_hit_points = hero.polymorph_hit_points.min(new_max);
            self.display_state.update_status = true;
        }
    }

    /// The fewest that the hero's own maximum of hit points may be cut to;
    /// `least` at a low level.
    /// C: attrib.c:minuhpmax()
    pub(crate) fn least_max_hit_points(&self, least: i32) -> i32 {
        self.hero.experience_level.max(least).max(1)
    }

    /// The hit points of the hero's present form.
    pub(crate) fn current_hit_points(&self) -> i32 {
        if self.hero_polymorphed() {
            self.hero.polymorph_hit_points
        } else {
            self.hero.hit_points
        }
    }

    /// What is left of `loss` when cutting the maximum has already taken some
    /// of the `before` hit points there were.
    /// C: attrib.c:adjuhploss()
    pub(crate) fn loss_after_lower_maximum(&self, loss: i32, before: i32) -> i32 {
        (loss - (before - self.current_hit_points()).max(0)).max(1)
    }

    /// Sets the most hit points of the hero's own form, even when polymorphed.
    /// C: attrib.c:setuhpmax()
    pub fn set_own_max_hit_points(&mut self, new_max: i32) {
        if new_max != self.hero.max_hit_points {
            self.hero.max_hit_points = new_max;
            self.hero.peak_hit_points = self.hero.peak_hit_points.max(new_max);
            self.display_state.update_status = true;
        }
        if self.hero.hit_points > self.hero.max_hit_points {
            self.hero.hit_points = self.hero.max_hit_points;
            self.display_state.update_status = true;
        }
    }

    /// The hero gains `increase` strength (a random amount if 0), or loses it
    /// to cursed `object`.
    /// C: attrib.c:gainstr()
    pub fn gain_strength(&mut self, object: Option<ObjectId>, increase: i32, give_message: bool) {
        let str = i32::from(self.hero.attributes.values[A_STR]);
        let mut count = increase;
        if count == 0 {
            // C STR18(85)
            count = if str < 18 {
                if self.rng.below(4) != 0 {
                    1
                } else {
                    self.rng.roll(6)
                }
            } else if str < 18 + 85 {
                self.rng.roll(10)
            } else {
                1
            };
        }
        if object.is_some_and(|o| self.objects.get(o).cursed) {
            count = -count;
        }
        self.adjust_attribute(A_STR, count, if give_message { -1 } else { 1 });
    }

    /// The hero loses `count` strength to `killer`, and hit points if there
    /// is not that much to lose.
    /// C: attrib.c:losestr()
    pub fn lose_strength<'a>(
        &mut self,
        count: i32,
        killer: impl Into<crate::end_of_game::Killer<'a>>,
    ) {
        let mut count = count;
        let min = self.attribute_minimum(A_STR);
        let least_hit_points = self.least_max_hit_points(1);
        let was_polymorphed = self.hero_polymorphed();
        let mut str = i32::from(self.hero.attributes.values[A_STR]) - count;
        let mut damage = 0;
        while str < min {
            str += 1;
            count -= 1;
            damage += self.rng.range(4, 3);
        }
        if damage != 0 {
            self.lose_hit_points(damage, killer);
            if self.hero_polymorphed() {
                // When still polymorphed, reduce the form's maximum; never
                // below 1.
                self.set_max_hit_points((self.hero.polymorph_max_hit_points - damage).max(1));
            } else if !was_polymorphed && self.hero.max_hit_points > least_hit_points {
                // Not polymorphed now and didn't change back when taking
                // damage.
                self.set_max_hit_points((self.hero.max_hit_points - damage).max(least_hit_points));
            }
            self.display_state.update_status = true;
        }
        if count > 0 && (self.hero_polymorphed() || !was_polymorphed) {
            self.adjust_attribute(A_STR, -count, 1);
        }
    }

    /// C: attrib.c:poison_strdmg()
    pub fn poison_strength_damage<'a>(
        &mut self,
        strength_loss: i32,
        damage: i32,
        killer: impl Into<crate::end_of_game::Killer<'a>>,
    ) {
        let killer = killer.into();
        self.lose_strength(strength_loss, killer);
        self.lose_hit_points(damage, killer);
    }

    /// Something the hero opened, `item`, explodes.
    /// C: trap.c:b_trapped()
    pub fn body_part_trapped(&mut self, item: &str, body_part: bool) {
        let level = self.level_difficulty();
        let damage = self
            .rng
            .roll(5 + if level < 5 { level } else { 2 + level / 2 });
        let the = self.the_upper(item);
        self.print_message(&format!("KABOOM!!  {the} was booby-trapped!"));
        self.wake_nearby_monsters(false);
        let hurts = self.maybe_half_physical_damage(damage);
        self.lose_hit_points(hurts, "explosion");
        self.exercise(A_STR, false);
        if body_part {
            self.exercise(A_CON, false);
        }
        let n = self.intrinsic_timeout_of(STUNNED) + i64::from(damage);
        self.make_stunned(n, true);
    }

    /// Damage `damage`, or half of it for a hero who resists.
    /// C macro: hack.h:Maybe_Half_Phys()
    pub fn maybe_half_physical_damage(&self, damage: i32) -> i32 {
        if self.has_property(HALF_PHDAM) {
            (damage + 1) / 2
        } else {
            damage
        }
    }

    /// Asks before eating `object`, which the hero's blessed food detection
    /// finds wanting: `Some` if it does, whether to eat it anyway.
    /// C: eat.c:edibility_prompts()
    fn edibility_prompts(&mut self, object: ObjectId) -> Option<bool> {
        let o = self.objects.get(object);
        let (object_type, species, quantity) = (o.kind, o.corpse_species, o.quantity);
        let (cursed, blessed, is_rotten) = (o.cursed, o.blessed, o.erosion != 0);
        let material = self.object_types.types[object_type as usize].material;
        let smell = self.the_object_with_verb(object, Some("smell"));
        let it = if quantity == 1 { "it" } else { "they" };
        let cadaver = object_type == CORPSE;
        let monster_type = (species >= 0).then(|| &self.monster_types[species as usize]);
        let is = |f: fn(&crate::tables::MonsterType) -> bool| monster_type.is_some_and(f);
        let mut dangerous = false;
        let mut rotted = 0;
        if cadaver || object_type == EGG || object_type == TIN || object_type == GLOB_OF_GREEN_SLIME
        {
            dangerous = is(|p| p.flesh_petrifies())
                && !self.has_property(STONE_RES)
                && !self.becomes_golem_when_stoned(Creature::Hero);
            if species == i32::from(PM_GREEN_SLIME) || object_type == GLOB_OF_GREEN_SLIME {
                let you = &self.monster_types[self.hero.current_species as usize];
                dangerous = !self.unchanging() && !you.slimeproof();
            }
            if cadaver && !non_rotting_corpse(self, species) {
                rotted = (self.moves - self.peek_at_iced_corpse_age(object)) / 10;
                if cursed {
                    rotted += 2;
                } else if blessed {
                    rotted -= 2;
                }
            }
        }
        let resists_sickness = self.resists_sickness();
        let conduct = &self.hero.conduct;
        let animal = matches!(material, LEATHER | BONE | DRAGON_HIDE);
        let what = if cadaver && rotted > 5 && !resists_sickness {
            format!("like {it} could be tainted!")
        } else if dangerous {
            format!("like {it} could be something very dangerous!")
        } else if cadaver && rotted > 5 {
            format!("like {it} could be tainted.")
        } else if is_rotten || (cadaver && rotted > 3) {
            format!("like {it} could be rotten!")
        } else if cadaver && is(|p| p.poisonous()) && !self.has_property(POISON_RES) {
            format!("like {it} might be poisonous!")
        } else if object_type == APPLE && cursed && !self.has_property(SLEEP_RES) {
            format!("like {it} might have been poisoned.")
        } else if cadaver
            && !is(|p| p.vegetarian())
            && conduct.unvegetarian == 0
            && self.role.species == PM_MONK
        {
            "unhealthy.".to_owned()
        } else if cadaver && is(|p| p.acidic()) && !self.has_property(ACID_RES) {
            "rather acidic.".to_owned()
        } else if self.hero.current_species == PM_RUST_MONSTER
            && self.is_metallic(object)
            && self.objects.get(object).erosion_proof
        {
            "disgusting to you right now.".to_owned()
        } else if conduct.unvegan == 0
            && (animal || material == WAX || (cadaver && !is(|p| p.vegan())))
        {
            "foul and unfamiliar to you.".to_owned()
        } else if conduct.unvegetarian == 0 && (animal || (cadaver && !is(|p| p.vegetarian()))) {
            "unfamiliar to you.".to_owned()
        } else {
            return None;
        };
        let one = if quantity == 1 { "it" } else { "one" };
        let query = format!("{smell} {what}  Eat {one} anyway?");
        Some(self.ask_yes_no(&query, "yn", b'n', true) != b'n')
    }

    /// The `e` command.
    /// C: eat.c:doeat()
    pub fn eat_command(&mut self) -> i32 {
        if self.hero.properties[STRANGLED].intrinsic != 0 {
            self.print_message("If you can't breathe air, how can you consume solids?");
            return ECMD_OK;
        }
        self.loop_state.eats_iron_bars = false;
        let food = self.floor_food("eat");
        let eats_bars = std::mem::take(&mut self.loop_state.eats_iron_bars);
        if (food.is_none() && !eats_bars) || self.check_capacity(None) {
            return ECMD_OK;
        }
        let Some(object) = food else {
            let hero = self.hero.position;
            if self.still_chewing(hero.x, hero.y)
                && self.terrain_at(hero.x, hero.y) == crate::dungeon::level::Terrain::IronBars
            {
                self.you("pause to swallow.");
            }
            return ECMD_TIME;
        };
        if self.hero.senses_edibility
            && let Some(eat) = self.edibility_prompts(object)
        {
            self.your("nose stops tingling and your sense of smell returns to normal.");
            self.hero.senses_edibility = false;
            if !eat {
                return ECMD_OK;
            }
        }
        if !self.is_edible(object) {
            self.you("cannot eat that!");
            return ECMD_OK;
        }
        if self.objects.get(object).worn_mask & (W_ARMOR | W_TOOL | W_AMUL | W_SADDLE) != 0 {
            self.you_cant("eat something you're wearing.");
            return ECMD_OK;
        }
        if !self.may_eat_artifact(object) {
            return ECMD_TIME; // Got blasted so use a turn.
        }
        if self.is_metallic(object)
            && self.hero.current_species == PM_RUST_MONSTER
            && self.objects.get(object).erosion_proof
        {
            self.spit_out_rustproof_object(object);
            return ECMD_TIME;
        }
        if self.objects.get(object).class != FOOD_CLASS {
            return self.eat_non_food(object);
        }
        if self.action_context.meal.piece == Some(object) {
            let one_bite_left =
                self.action_context.meal.used_time + 1 >= self.action_context.meal.required_time;
            if self.hero.hunger_state != SATIATED {
                self.action_context.meal.can_choke = false;
            }
            self.action_context.meal.piece_id = 0;
            let object = self.touch_food(object);
            match object {
                Some(o) => {
                    self.action_context.meal.piece = Some(o);
                    self.action_context.meal.piece_id = self.objects.get(o).id;
                }
                None => self.do_reset_eat(),
            }
            let what = if one_bite_left {
                "consume the last bite of"
            } else {
                "resume"
            };
            self.you(&format!("{what} your meal."));
            if let Some(o) = object {
                self.start_eating(o, false);
            }
            return ECMD_TIME;
        }
        if self.objects.get(object).kind == TIN {
            self.start_tin(object);
            return ECMD_TIME;
        }
        let logged = self.first_breach(|c| &mut c.food);
        if logged {
            let what = self.food_name(object, false);
            self.live_log(LOG_CONDUCT, &format!("ate for the first time - {what}"));
        }
        let already_partly_eaten = self.objects.get(object).nutrition_left != 0;
        let Some(object) = self.touch_food(object) else {
            self.do_reset_eat();
            return ECMD_TIME;
        };
        self.action_context.meal.piece = Some(object);
        self.action_context.meal.piece_id = self.objects.get(object).id;
        self.action_context.meal.used_time = 0;
        let o = self.objects.get(object);
        let mut dont_start = false;
        if o.kind == CORPSE || o.globby {
            match self.eat_corpse(object) {
                2 => {
                    self.clear_victual();
                    return ECMD_TIME;
                }
                0 => {}
                _ => dont_start = true,
            }
        } else if !self.start_on_food(object, already_partly_eaten, logged, &mut dont_start) {
            self.do_reset_eat();
            return ECMD_TIME;
        }
        let object = self.action_context.meal.piece.unwrap_or(object);
        let base_nutrition = self.object_nutrition(object) as i32;
        let nutrition_left = self.objects.get(object).nutrition_left as i32;
        let v = &mut self.action_context.meal;
        v.required_time = if base_nutrition == 0 {
            0
        } else {
            round_divide(
                i64::from(v.required_time) * i64::from(nutrition_left),
                base_nutrition,
            )
        };
        v.nutrition_modifier = if v.required_time == 0 || nutrition_left == 0 {
            0
        } else if nutrition_left >= v.required_time {
            -(nutrition_left / v.required_time)
        } else {
            v.required_time % nutrition_left
        };
        v.can_choke = self.hero.hunger_state == SATIATED;
        if dont_start {
            self.objects.get_mut(object).weight = self.weight(object) as u32;
        } else {
            self.start_eating(object, already_partly_eaten);
        }
        ECMD_TIME
    }

    /// Starts on food `object`, not a corpse: false to stop.
    /// C: eat.c:doeat()
    fn start_on_food(
        &mut self,
        object: ObjectId,
        already_partly_eaten: bool,
        mut logged: bool,
        dont_start: &mut bool,
    ) -> bool {
        let o = self.objects.get(object);
        let (object_type, cursed, blessed) = (o.kind, o.cursed, o.blessed);
        let (age, is_rotten) = (o.age, o.erosion != 0);
        let object_class = self.object_types.types[object_type as usize];
        if object_class.material == FLESH {
            if self.first_breach(|c| &mut c.unvegan) && !logged {
                self.log_animal_product(object);
                logged = true;
            }
            if object_type != EGG {
                if self.hero.conduct.unvegetarian == 0 && !logged {
                    self.log_meat(object, "meat");
                }
                self.violated_vegetarian();
            }
        } else if matches!(
            object_type,
            PANCAKE | FORTUNE_COOKIE | CREAM_PIE | CANDY_BAR | LUMP_OF_ROYAL_JELLY
        ) && self.first_breach(|c| &mut c.unvegan)
            && !logged
        {
            let what = self.food_name(object, false);
            let text = format!("consumed animal products ({what}) for the first time");
            self.live_log(LOG_CONDUCT, &text);
        }
        self.action_context.meal.required_time = i32::from(object_class.delay);
        // C nonrotting_food()
        let keeps = object_type == LEMBAS_WAFER || object_type == CRAM_RATION;
        if object_type != FORTUNE_COOKIE
            && (cursed
                || (!keeps
                    && self.moves - age > if blessed { 50 } else { 30 }
                    && (is_rotten || self.rng.below(7) == 0)))
        {
            if self.rotten_food(object) {
                self.objects.get_mut(object).erosion = 1;
                *dont_start = true;
            }
            self.consume_eaten_nutrition(object, 1);
        } else if !already_partly_eaten {
            return self.food_pre_effects(object);
        } else {
            let verb = if self.action_context.meal.required_time == 1 {
                "eat"
            } else {
                "begin eating"
            };
            let name = self.full_object_name(object);
            self.you(&format!("{verb} {name}."));
        }
        true
    }

    /// Opens a tin with tin opener `object`.
    /// C: eat.c:use_tin_opener()
    pub fn use_tin_opener(&mut self, object: ObjectId) -> i32 {
        if self.carrying(TIN).is_none() {
            self.you("have no tin to open.");
            return ECMD_OK;
        }
        let mut result = ECMD_OK;
        if self.worn.weapon != Some(object) {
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
                    return ECMD_OK;
                }
            }
            if !self.wield_tool(object, "use") {
                return ECMD_OK;
            }
            result = ECMD_TIME;
        }
        match self.get_object("open", tin_open_ok, false, false) {
            Some(Chosen::Object(tin)) => {
                self.start_tin(tin);
                ECMD_TIME
            }
            _ => result | ECMD_CANCEL,
        }
    }

    /// Takes one bite: whether the hero choked on it.
    /// C: eat.c:bite()
    fn bite(&mut self) -> bool {
        let v = &self.action_context.meal;
        if v.can_choke && self.hero.nutrition >= 2000 {
            let piece = v.piece;
            self.choke(piece);
            return true;
        }
        if v.do_reset {
            self.do_reset_eat();
            return false;
        }
        let (nutrition_modifier, used_time) = (v.nutrition_modifier, v.used_time);
        let piece = v.piece.expect("a meal");
        self.loop_state.force_save_hunger_state = true;
        if nutrition_modifier < 0 {
            let nut = self.adjust_meal_nutrition();
            self.less_hungry(nut);
            self.consume_eaten_nutrition(piece, nutrition_modifier);
        } else if nutrition_modifier > 0 && used_time % nutrition_modifier != 0 {
            self.less_hungry(1);
            self.consume_eaten_nutrition(piece, -1);
        }
        self.loop_state.force_save_hunger_state = false;
        self.recalculate_weight();
        false
    }

    /// The hero gets hungrier by `count`.
    /// C: eat.c:morehungry()
    pub fn more_hungry(&mut self, count: i32) {
        self.hero.nutrition -= count;
        self.update_hunger_state(true);
    }

    /// The hero is eating.
    /// C: go.occupation == eatfood
    pub(crate) fn eating_now(&self) -> bool {
        self.loop_state
            .occupation
            .as_ref()
            .is_some_and(|o| o.action == OccupationAction::Eat)
    }

    /// The hero gets `count` nutrition, and might choke.
    /// C: eat.c:lesshungry()
    pub fn less_hungry(&mut self, count: i32) {
        let is_eating = self.eating_now() || self.loop_state.force_save_hunger_state;
        self.hero.nutrition += count;
        if self.hero.nutrition >= 2000 {
            if is_eating {
                if self.action_context.meal.can_choke {
                    let piece = self.action_context.meal.piece;
                    self.choke(piece);
                    self.reset_eat();
                }
            } else {
                let opening = self
                    .loop_state
                    .occupation
                    .as_ref()
                    .is_some_and(|o| o.action == OccupationAction::OpenTin);
                let food = self.action_context.tin.tin.filter(|_| opening);
                self.choke(food);
            }
        } else if self.hero.nutrition >= 1500 && !self.hunger() {
            let v = &self.action_context.meal;
            if !v.eating || !v.full_warning {
                let eating = v.eating;
                let ask = v.can_choke && v.required_time - v.used_time > 1;
                self.print_message("You're having a hard time getting all of it down.");
                self.loop_state.can_move_message = Some("You're finally finished.".to_owned());
                if !eating {
                    self.multi_turn = -2;
                } else {
                    self.action_context.meal.full_warning = true;
                    if ask && !self.ask_if(crate::flags::PARANOID_EATING, "Continue eating?") {
                        self.reset_eat();
                        self.loop_state.can_move_message = None;
                    }
                }
            }
        }
        self.update_hunger_state(false);
    }

    /// The hero comes round from a faint.
    /// C: eat.c:unfaint()
    pub fn unfaint(&mut self) {
        self.hear_again();
        if self.hero.hunger_state > FAINTING {
            self.hero.hunger_state = FAINTING;
        }
        self.stop_occupation();
        self.display_state.update_status = true;
    }

    /// Asks a metal eater whether to eat the bear trap, iron bars or gold where
    /// they are: the choice, if it ends there.
    /// C: eat.c:floorfood()
    fn offer_floor_metal(&mut self) -> Option<Option<ObjectId>> {
        use crate::dungeon::trap::TT_BEARTRAP;
        let hero = self.hero.position;
        let bear_trap = self.trap_at(hero).filter(|&trap| {
            let t = &self.level.traps[trap];
            t.seen && i32::from(t.kind) == BEAR_TRAP
        });
        if let Some(trap) = bear_trap {
            let held = self.hero.trap_turns != 0 && self.hero.trap_type == TT_BEARTRAP;
            let state = if held { "holding you" } else { "armed" };
            let query = format!("There is a bear trap here ({state}); eat it?");
            match self.ask_yes_no(&query, "ynq", b'n', true) {
                b'y' => {
                    self.delete_trap(trap);
                    if held {
                        self.free_hero_from_trap(true);
                    }
                    let bear_trap = self.make_object(BEARTRAP, true, false);
                    let how = if held { "free yourself from" } else { "disarm" };
                    if self
                        .check_capacity(Some(&format!("You only manage to {how} the bear trap.")))
                    {
                        self.drop_free(bear_trap, false); // Put it on the floor.
                        return Some(None);
                    }
                    return Some(Some(bear_trap));
                }
                b'q' => return Some(None),
                _ => self.loop_state.allow_other_choice = true,
            }
        }
        if self.terrain_at(hero.x, hero.y) == crate::dungeon::level::Terrain::IronBars {
            let tough =
                self.door_flags_at(hero.x, hero.y) & crate::dungeon::level::W_NONDIGGABLE != 0;
            if tough || self.hero.nutrition > 1500 {
                let why = if tough { "cannot" } else { "are too full to" };
                self.print_message(&format!("There are iron bars here but you {why} eat them."));
            } else {
                let digging = &self.action_context.digging;
                let resumes =
                    digging.chew && digging.position == hero && digging.level == self.hero.level;
                let how = if resumes { "resume eating" } else { "eat" };
                let query = format!("There are iron bars here; {how} them?");
                match self.ask_yes_no(&query, "ynq", b'n', true) {
                    b'y' => {
                        self.loop_state.eats_iron_bars = true;
                        return Some(None);
                    }
                    b'q' => return Some(None),
                    _ => {}
                }
            }
            self.loop_state.allow_other_choice = true;
        }
        if self.hero.current_species != PM_RUST_MONSTER
            && let Some(gold) = self.gold_at(hero.x, hero.y)
        {
            let count = self.objects.get(gold).quantity;
            let query = if count == 1 {
                "There is 1 gold piece here; eat it?".to_owned()
            } else {
                format!("There are {count} gold pieces here; eat them?")
            };
            match self.ask_yes_no(&query, "ynq", b'n', true) {
                b'y' => return Some(Some(gold)),
                b'q' => return Some(None),
                _ => self.loop_state.allow_other_choice = true,
            }
        }
        None
    }

    /// What to `verb` ("eat", "tin" or "sacrifice"), from the floor or the
    /// inventory.
    /// C: eat.c:floorfood()
    pub fn floor_food(&mut self, verb: &str) -> Option<ObjectId> {
        let tin = verb == "tin";
        let offering = verb == "sacrifice";
        let feeding = !tin && !offering;
        self.loop_state.allow_other_choice = false;
        let t = self.creature_type(Creature::Hero);
        let crate::dungeon::level::Coord { x, y } = self.hero.position;
        // If we can't touch floor objects then use invent food only; same when
        // over water or lava, since what is there is out of sight.
        let over_liquid = self.is_pool_or_lava(x, y)
            && (self.water_walking()
                || t.is_clinger()
                || (self.flying() && !self.hero_breathless()));
        if !self.instance_flags.menu_requested
            && self.can_reach_floor(true)
            && !(feeding && self.hero.steed.is_some())
            && !over_liquid
        {
            if feeding
                && t.metallivorous()
                && let Some(answer) = self.offer_floor_metal()
            {
                return answer;
            }
            for object in self
                .objects
                .next_here_chain(self.level.objects_at[crate::dungeon::level::cell_index(x, y)])
            {
                let ok = if offering {
                    self.objects.get(object).kind == CORPSE
                } else if tin {
                    tinnable(self, object)
                } else {
                    self.objects.get(object).class != COIN_CLASS && self.is_edible(object)
                };
                if !ok {
                    continue;
                }
                let one = self.objects.get(object).quantity == 1;
                if self.will_feel_cockatrice(object) {
                    self.feel_cockatrice(object);
                    return None;
                }
                let are = self.object_tense(object, "are");
                let it = if one { "it" } else { "one" };
                let rest = format!("There {are}  here; {verb} {it}?").len();
                let name = self
                    .fit_name(
                        object,
                        rest,
                        Game::full_object_name,
                        Game::a_simple_object_name,
                    )
                    .unwrap_or_else(|| if one { "something" } else { "things" }.to_owned());
                let query = format!("There {are} {name} here; {verb} {it}?");
                match self.ask_yes_no(&query, "ynq", b'n', true) {
                    b'y' => return Some(object),
                    b'q' => return None,
                    _ => self.loop_state.allow_other_choice = true,
                }
            }
        }
        let ok = if offering {
            offer_ok
        } else if tin {
            tin_ok
        } else {
            eat_ok
        };
        let chosen = self.get_object(verb, ok, false, false);
        self.loop_state.allow_other_choice = false;
        match chosen {
            Some(Chosen::Object(object))
                if offering
                    && !matches!(self.objects.get(object).class, AMULET_CLASS)
                    && self.objects.get(object).kind != CORPSE =>
            {
                self.you_cant("sacrifice that!");
                None
            }
            Some(Chosen::Object(object)) if tin && !tinnable(self, object) => {
                self.you_cant("tin that!");
                None
            }
            Some(Chosen::Object(object)) => Some(object),
            _ => None,
        }
    }

    /// The hero vomits.
    /// C: eat.c:vomit()
    pub fn vomit(&mut self) {
        let mut vomited = false;
        if self.monster_types[self.hero.current_species as usize].cant_vomit() {
            self.your("jaw gapes convulsively.");
        } else {
            if self.hero.properties[SICK].intrinsic != 0
                && self.hero.sickness_type & SICK_VOMITABLE != 0
            {
                self.make_sick(0, None, true, SICK_VOMITABLE);
            }
            if self.hero.hunger_state >= FAINTING {
                let stomach = self.body_part(crate::object::names::body_parts::STOMACH);
                self.your(&format!("{stomach} heaves convulsively!"));
            } else {
                vomited = true;
            }
        }
        if self.multi_turn >= -2 {
            self.set_multi_turn(-2);
            self.loop_state.multi_reason = Some("vomiting".to_owned());
            self.loop_state.can_move_message = Some("You can move again.".to_owned());
        }
        if !vomited {
            return;
        }
        let you = self.monster_types[self.hero.current_species as usize];
        let acid_breath =
            you.attack_for_damage_type(crate::tables::ids::AT_BREA, crate::tables::ids::AD_ACID);
        if let Some(breath) = acid_breath {
            self.you("breathe acid on yourself...");
            self.hero_breathes_on_self(breath);
        }
        let hero = self.hero.position;
        // Vomiting on an altar is, all things considered, rather impolite.
        if self.terrain_at(hero.x, hero.y) == crate::dungeon::level::Terrain::Altar {
            self.altar_wrath(hero.x, hero.y);
        }
        // Stomach acid is stronger than normal.
        if you.acidic() && self.is_ice(hero.x, hero.y) {
            let melts = "Your stomach acid melts straight through the ice!";
            self.melt_ice(hero.x, hero.y, Some(melts));
        }
    }

    /// Reduces how much of `object` is left, by `-amount` or by dividing by
    /// 2 to the `amount`.
    /// C: eat.c:consume_oeaten()
    pub fn consume_eaten_nutrition(&mut self, object: ObjectId, amount: i32) {
        assert!(
            self.object_nutrition(object) != 0,
            "oeaten: attempting to set 0 nutrition food partially eaten"
        );
        let o = self.objects.get_mut(object);
        if amount > 0 {
            o.nutrition_left >>= amount;
        } else {
            o.nutrition_left = o.nutrition_left.saturating_sub(amount.unsigned_abs());
        }
        if o.nutrition_left == 0 {
            o.nutrition_left = 1;
            if self.action_context.meal.piece == Some(object) {
                self.action_context.meal.required_time = self.action_context.meal.used_time;
            }
        }
    }
}

/// `x` / `y`, rounded.
/// C: hack.c:rounddiv()
pub fn round_divide(x: i64, y: i32) -> i32 {
    let sign = if (x < 0) != (y < 0) { -1 } else { 1 };
    let (x, y) = (x.abs(), i64::from(y).abs());
    let mut r = x / y;
    if 2 * (x % y) >= y {
        r += 1;
    }
    sign * r as i32
}

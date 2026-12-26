// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from eat.c, invent.c, apply.c and hack.c.
// The Git history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2012.
// Copyright (c) Derek S. Ray, 2015.
// NetHack may be freely redistributed.  See license for details.

//! Hunger and eating (`eat.c`).
//! C: eat.c

use crate::command::CommandResult;
use crate::command::chronicle::LOG_CONDUCT;
use crate::end_of_game::{Death, Killer};
use crate::game::{Catalog, Context, Game, HeroExtras, ObjectId};
use crate::game_loop::{AfterMove, OccupationAction};
use crate::monster::traits::Creature;
use crate::object::ObjectStore;
use crate::object::inventory::{Chosen, ObjectSuitability};
use crate::object::names::formatting::{CXN_PFX_THE, CXN_SINGULAR};
use nethack_data::rng::GameRng;
use nethack_data::tables::MonsterType;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

mod corpses;
mod food_effects;
mod non_food;
pub(crate) mod tins;

impl Game {
    /// The hero's nutrition drops: each turn, more with regeneration,
    /// hunger, conflict, a heavy load, rings and amulets.
    /// C: eat.c:gethungry()
    pub(crate) fn get_hungry(&mut self) {
        if self.hero.invulnerable || self.options.instance_flags.debug_hunger {
            return;
        }
        let monster_type = &self.catalog.monster_types[self.hero.current_species.index()];
        let eats = monster_type.carnivorous()
            || monster_type.herbivorous()
            || monster_type.metallivorous();
        // A slow metabolic rate while asleep.
        if (!self.hero.unaware(&self.context) || self.rng.below(10) == 0)
            && eats
            && !self.hero.slow_digestion()
        {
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
                || regeneration.extrinsic.intersects(!(W_ARTI | W_WEP))
            {
                self.hero.nutrition -= 1;
            }
            if self.near_capacity() > crate::hero::movement::SLT_ENCUMBER {
                self.hero.nutrition -= 1;
            }
        } else {
            if self.hero.hunger() {
                self.hero.nutrition -= 1;
            }
            let conflict = self.hero.properties[CONFLICT];
            if conflict.intrinsic != 0 || conflict.extrinsic.intersects(!W_ARTI) {
                self.hero.nutrition -= 1;
            }
            let (left_ring, right_ring) = (
                self.hero_extras.worn.left_ring,
                self.hero_extras.worn.right_ring,
            );
            match accessory_roll {
                0 => {
                    if self.hero.slow_digestion()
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
                                || !self.catalog.object_types.types[ring.kind.index()].charged
                                || (ring.kind == RIN_PROTECTION
                                    && ((extrinsic_protection & !W_RINGL).is_empty()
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
                        .hero_extras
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
                                || !self.catalog.object_types.types[ring.kind.index()].charged
                                || (ring.kind == RIN_PROTECTION
                                    && (extrinsic_protection & !W_RINGR).is_empty()))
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
    pub(crate) fn update_hunger_state(&mut self, increase: bool) {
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
        if self.context.eating_now() || self.context.loop_state.force_save_hunger_state {
            self.context
                .loop_state
                .saved_hunger_state
                .get_or_insert(self.hero.hunger_state);
            self.hero.hunger_state = new_hunger_state;
            return;
        }
        if let Some(saved_hunger_state) = self.context.loop_state.saved_hunger_state.take() {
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
                if !fainted && self.context.multi_turn >= 0 {
                    let duration = 10 - tenth;
                    self.stop_occupation();
                    self.you("faint from lack of food.");
                    self.hero
                        .increment_intrinsic_timeout(DEAF, i64::from(duration));
                    self.display.state.update_status = true;
                    self.set_multi_turn(-duration);
                    self.context.loop_state.multi_reason =
                        Some("fainted from lack of food".to_owned());
                    self.context.loop_state.can_move_message =
                        Some("You regain consciousness.".to_owned());
                    self.context.loop_state.after_move = Some(AfterMove::Unfaint);
                    new_hunger_state = FAINTED;
                    if !self.hero.levitation() {
                        self.self_touch();
                    }
                }
            } else if h < -(100 + 10 * i32::from(self.current_attribute(A_CON))) {
                self.hero.hunger_state = STARVED;
                self.display.state.update_status = true;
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
            let busy = self
                .context
                .loop_state
                .occupation
                .as_ref()
                .is_some_and(|o| {
                    !matches!(o.action, OccupationAction::Eat | OccupationAction::OpenTin)
                });
            match new_hunger_state {
                HUNGRY => {
                    if self.hero.hallucination() {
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
                    let role = self.hero_extras.role.species;
                    if self.hero.hallucination() {
                        self.print_message(if !increase {
                            "You still have the munchies."
                        } else {
                            "The munchies are interfering with your motor capabilities."
                        });
                    } else if increase
                        && (role == PM_WIZARD
                            || self.hero_extras.race.species == PM_ELF
                            || role == PM_VALKYRIE)
                    {
                        let who = if role == PM_WIZARD || role == PM_VALKYRIE {
                            self.hero_extras.role.name.male.unwrap_or_default()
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
            self.display.state.update_status = true;
            self.update_status_lines();
            let hit_points = if self.hero.is_polymorphed() {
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

    /// Finishes a meal that was all but eaten when it is interrupted;
    /// true if it did.
    /// C: eat.c:maybe_finished_meal()
    pub(crate) fn maybe_finished_meal(&mut self, stopping: bool) -> bool {
        let v = &self.context.action.meal;
        if !self.context.eating_now() || v.used_time < v.required_time {
            return false;
        }
        if stopping {
            self.context.loop_state.occupation = None;
        }
        self.eat_food();
        true
    }
}

impl Context {
    /// Marks an interrupted meal to be reset.
    /// C: eat.c:reset_eat()
    pub(crate) fn reset_eat(&mut self) {
        let v = &mut self.action.meal;
        if v.eating && !v.do_reset {
            v.do_reset = true;
        }
    }
}

/// Kinds of sickness.
/// C: SICK_VOMITABLE, SICK_ALL
pub(crate) const SICK_VOMITABLE: u32 = 1;
pub(crate) const SICK_NONVOMITABLE: u32 = 2;
pub(crate) const SICK_ALL: u32 = 3;

/// How suitable `object` is to eat.
/// C: eat.c:eat_ok()
fn eat_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        None if game.context.loop_state.allow_other_choice => ObjectSuitability::ExcludeNoninvent,
        None => ObjectSuitability::Exclude,
        Some(o) if game.is_edible(o) => ObjectSuitability::Suggest,
        Some(o) if game.objects.get(o).class == COIN_CLASS => ObjectSuitability::Exclude,
        Some(_) => ObjectSuitability::ExcludeSelectable,
    }
}

/// C: eat.c:tin_ok()
fn tin_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    match object {
        None if game.context.loop_state.allow_other_choice => ObjectSuitability::ExcludeNoninvent,
        None => ObjectSuitability::Exclude,
        Some(o) if game.objects.get(o).class != FOOD_CLASS => ObjectSuitability::Exclude,
        Some(o) if game.objects.tinnable(&game.catalog, o) => ObjectSuitability::Suggest,
        Some(_) => ObjectSuitability::ExcludeSelectable,
    }
}

/// C: eat.c:offer_ok()
fn offer_ok(game: &Game, object: Option<ObjectId>) -> ObjectSuitability {
    let Some(object) = object else {
        return if game.context.loop_state.allow_other_choice {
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

impl Catalog {
    /// C macro: eat.c:nonrotting_corpse()
    fn non_rotting_corpse(&self, species: i32) -> bool {
        species == i32::from(PM_LIZARD.0)
            || species == i32::from(PM_LICHEN.0)
            || self.monster_types[species as usize].is_rider()
            || species == i32::from(PM_ACID_BLOB.0)
    }
}

// Eating. A polymorphed hero's diet is in `eat/non_food.rs`.
impl Game {
    /// Forgets a meal of `object`, which is going away.
    /// C: eat.c:food_disappears()
    pub(crate) fn food_disappears(&mut self, object: ObjectId) {
        if self.context.action.meal.piece == Some(object) {
            self.context.clear_victual();
        }
        if self.context.action.tin.tin == Some(object) {
            self.context.action.tin.tin = None;
            self.context.action.tin.tin_id = 0;
        }
        if self.objects.get(object).timer_count != 0 {
            self.object_stop_timers(object);
        }
    }

    /// The name of `food`, with "the" if `with_the`.
    /// C: eat.c:food_xname()
    pub(super) fn food_name(&mut self, food: ObjectId, with_the: bool) -> String {
        let o = self.objects.get(food);
        let mut with_the = with_the;
        let name = if o.kind == CORPSE {
            let is_proper_name =
                self.catalog.monster_types[o.corpse_species as usize].type_is_proper_name();
            let flags = CXN_SINGULAR | if with_the { CXN_PFX_THE } else { 0 };
            with_the &= !is_proper_name;
            self.objects.corpse_name(&self.catalog, food, None, flags)
        } else {
            self.singular(food, Game::object_name)
        };
        if with_the {
            self.catalog.the(&mut self.program, &name)
        } else {
            name
        }
    }

    /// Royal jelly does `amount` of good or bad to a polymorphed hero.
    /// C: eat.c:fpostfx()
    fn royal_jelly_heals_form(&mut self, amount: i32) {
        self.hero.polymorph_hit_points += amount;
        self.display.state.update_status = true;
        if self.hero.polymorph_hit_points > self.hero.polymorph_max_hit_points {
            if self.rng.below(17) == 0 {
                self.hero
                    .set_max_hit_points(&mut self.display, self.hero.polymorph_max_hit_points + 1);
            }
            self.hero.polymorph_hit_points = self.hero.polymorph_max_hit_points;
        } else if self.hero.polymorph_hit_points <= 0 {
            self.return_to_own_form();
        }
    }

    /// The hero, satiated, chokes on `food`.
    /// C: eat.c:choke()
    pub(super) fn choke(&mut self, food: Option<ObjectId>) {
        let strangler = food.is_some_and(|f| self.objects.get(f).kind == AMULET_OF_STRANGULATION);
        if self.hero.hunger_state != SATIATED {
            if !strangler {
                return;
            }
        } else if self.hero_extras.role.species == PM_KNIGHT && self.hero.alignment.kind == 1 {
            self.adjust_alignment(-1);
            self.you_feel("like a glutton!");
        }
        self.exercise(A_CON, false);
        let hunger = self.hero.hunger();
        let strangled = self.hero.properties[STRANGLED].intrinsic != 0;
        if self.hero.breathless(&self.catalog) || hunger || (!strangled && self.rng.below(20) == 0)
        {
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
        if let Some(piece) = self.context.action.meal.piece {
            self.objects.get_mut(piece).weight = self.objects.weight(&self.catalog, piece) as u32;
        }
    }

    /// The nutrition of the next bite, for the hero's race.
    /// C: eat.c:adj_victual_nutrition()
    fn adjust_meal_nutrition(&self) -> i32 {
        let piece = self
            .context
            .action
            .meal
            .piece
            .expect("start_eating() sets the meal before it is eaten");
        let mut nut = -self.context.action.meal.nutrition_modifier;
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
            if self.objects.carried(object) {
                object = self.split_object(object, 1);
            } else {
                self.split_object(object, quantity - 1);
            }
        }
        if self.objects.get(object).nutrition_left == 0 {
            self.pay_for_alteration(object, crate::shop::goods::Alteration::Bite);
            let nut = self.objects.object_nutrition(&self.catalog, object);
            self.objects.get_mut(object).nutrition_left = nut;
        }
        if self.objects.carried(object) {
            if self.hero_extras.inventory_count(&self.objects, false) > 52 {
                self.remove_from_inventory(object);
                self.context
                    .set_sell_mode(crate::shop::dealings::SellMode::DontSell);
                self.drop_free(object, false);
                self.context
                    .set_sell_mode(crate::shop::dealings::SellMode::Normal);
            } else {
                self.finish_splitting(object);
            }
        }
        Some(object)
    }

    /// Ends an interrupted meal.
    /// C: eat.c:do_reset_eat()
    fn do_reset_eat(&mut self) {
        if let Some(piece) = self.context.action.meal.piece {
            self.context.action.meal.piece_id = 0;
            let object = self.touch_food(piece);
            self.context.action.meal.piece = object;
            if let Some(o) = object {
                self.context.action.meal.piece_id = self.objects.get(o).id;
                self.recalculate_weight();
            }
        }
        let v = &mut self.context.action.meal;
        v.full_warning = false;
        v.eating = false;
        v.do_reset = false;
        self.stop_occupation();
        self.update_hunger_state(false);
    }

    /// Whether `object` is on the floor with the hero.
    /// C: invent.c:obj_here()
    pub(crate) fn object_here(&self, object: ObjectId) -> bool {
        let (x, y) = (self.hero.position.x, self.hero.position.y);
        self.objects
            .next_here_chain(self.level.objects_at[crate::dungeon::level::cell_index(x, y)])
            .contains(&object)
    }

    /// Goes on eating, as an occupation: 1 if there is more.
    /// C: eat.c:eatfood()
    pub(crate) fn eat_food(&mut self) -> i32 {
        let food = self
            .context
            .action
            .meal
            .piece
            .filter(|&f| self.objects.carried(f) || self.object_here(f));
        if food.is_none() {
            self.do_reset_eat();
            return 0;
        }
        if !self.context.action.meal.eating {
            return 0;
        }
        self.context.action.meal.used_time += 1;
        if self.context.action.meal.used_time <= self.context.action.meal.required_time {
            i32::from(!self.bite())
        } else {
            self.done_eating(true);
            0
        }
    }

    /// The meal is over.
    /// C: eat.c:done_eating()
    fn done_eating(&mut self, message: bool) {
        let piece = self
            .context
            .action
            .meal
            .piece
            .expect("start_eating() sets the meal before it is eaten");
        self.objects.get_mut(piece).in_use = true;
        self.context.loop_state.occupation = None;
        self.update_hunger_state(false);
        if let Some(msg) = self.context.loop_state.can_move_message.take() {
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
            self.corpse_post_effects(Species(species as i16));
        } else {
            self.food_post_effects(piece);
        }
        if self.objects.carried(piece) {
            self.use_up(piece);
        } else {
            self.use_up_count(piece, 1);
        }
        self.context.clear_victual();
    }

    /// If the hero has fainted, wakes them up.
    /// C: eat.c:reset_faint()
    pub(crate) fn revive_if_fainted(&mut self) {
        if self.context.loop_state.after_move == Some(crate::game_loop::AfterMove::Unfaint) {
            self.end_multi_turn(Some("You revive."));
        }
    }

    /// The hero might hear again, on waking up.
    /// C: eat.c:Hear_again()
    pub(crate) fn hear_again(&mut self) {
        if self.rng.below(2) == 0 {
            self.make_deaf(0, false);
            self.display.state.update_status = true;
        }
    }

    /// The first bite of rotten food `object`: whether the hero passes out.
    /// C: eat.c:rottenfood()
    pub(super) fn rotten_food(&mut self, object: ObjectId) -> bool {
        let how = if self.objects.is_rottable(&self.catalog, object) {
            "Rotten"
        } else {
            "Awful"
        };
        let what = self.food_word(object);
        self.print_message(&format!("Blecch!  {how} {what}!"));
        if self.rng.below(4) == 0 {
            let how = if self.hero.hallucination() {
                "trippy"
            } else {
                self.hero
                    .body_part(&self.catalog, crate::monster::body_parts::LIGHT_HEADED)
            };
            self.you_feel(&format!("rather {how}."));
            let n = self.hero.properties[CONFUSION].intrinsic + i64::from(self.rng.dice(2, 4));
            self.make_confused(n, false);
        } else if self.rng.below(4) == 0 && !self.hero.blind() {
            self.print_message("Everything suddenly goes dark.");
            let n = self.hero.intrinsic_timeout_of(BLINDED) + i64::from(self.rng.dice(2, 10));
            self.make_blinded(n, false);
            if !self.hero.blind() {
                self.your("vision quickly clears.");
            }
        } else if self.rng.below(3) == 0 {
            let duration = self.rng.roll(10);
            let (x, y) = (self.hero.position.x, self.hero.position.y);
            let how = if !self.hero.blind() {
                "goes dark".to_owned()
            } else if self.hero.levitation()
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
            self.hero
                .increment_intrinsic_timeout(DEAF, i64::from(duration));
            self.display.state.update_status = true;
            self.set_multi_turn(-duration);
            self.context.loop_state.multi_reason = Some("unconscious from rotten food".to_owned());
            self.context.loop_state.can_move_message = Some("You are conscious again.".to_owned());
            self.context.loop_state.after_move = Some(AfterMove::HearAgain);
            return true;
        }
        false
    }

    /// C: eat.c:foodword()
    pub(super) fn food_word(&mut self, object: ObjectId) -> &'static str {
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
        let material = self.catalog.object_types.types[object_type.index()].material;
        if gem && material == GLASS && description_known {
            self.make_known(object_type);
        }
        FOODWORDS[material as usize]
    }

    /// Uses up one of food `object`, carried or on the floor.
    fn use_up_food(&mut self, object: ObjectId) {
        if self.objects.carried(object) {
            self.use_up(object);
        } else {
            self.use_up_count(object, 1);
        }
    }

    /// Starts eating `object`.
    /// C: eat.c:start_eating()
    fn start_eating(&mut self, object: ObjectId, already_partly_eaten: bool) {
        let v = &mut self.context.action.meal;
        v.full_warning = false;
        v.do_reset = false;
        v.eating = true;
        let o = self.objects.get(object);
        if o.kind == CORPSE || o.globby {
            let species = Species(o.corpse_species as i16);
            self.corpse_pre_effects(species);
            if self.context.action.meal.piece.is_none() || !self.context.action.meal.eating {
                return;
            }
        }
        let had_move_message = self.context.loop_state.can_move_message.is_some();
        if self.bite() {
            // Choked and lived: finish what is nearly done.
            self.context.action.meal.used_time += 1;
            if self.context.action.meal.used_time >= self.context.action.meal.required_time {
                let save = self.context.loop_state.can_move_message.clone();
                if !had_move_message {
                    self.context.loop_state.can_move_message = None;
                }
                self.done_eating(false);
                if !had_move_message {
                    self.context.loop_state.can_move_message = save;
                }
            }
            return;
        }
        self.context.action.meal.used_time += 1;
        if self.context.action.meal.used_time >= self.context.action.meal.required_time {
            let message = self.context.action.meal.required_time > 1 || already_partly_eaten;
            self.done_eating(message);
            return;
        }
        let name = self.food_name(object, true);
        self.context
            .set_occupation(OccupationAction::Eat, &format!("eating {name}"), 0);
    }

    /// Asks before eating `object`, which the hero's blessed food detection
    /// finds wanting: `Some` if it does, whether to eat it anyway.
    /// C: eat.c:edibility_prompts()
    fn edibility_prompts(&mut self, object: ObjectId) -> Option<bool> {
        let o = self.objects.get(object);
        let (object_type, species, quantity) = (o.kind, o.corpse_species, o.quantity);
        let (cursed, blessed, is_rotten) = (o.cursed, o.blessed, o.erosion != 0);
        let material = self.catalog.object_types.types[object_type.index()].material;
        let smell = self.the_object_with_verb(object, Some("smell"));
        let it = if quantity == 1 { "it" } else { "they" };
        let cadaver = object_type == CORPSE;
        let monster_type = (species >= 0).then(|| &self.catalog.monster_types[species as usize]);
        let is = |f: fn(&nethack_data::tables::MonsterType) -> bool| monster_type.is_some_and(f);
        let mut dangerous = false;
        let mut rotted = 0;
        if cadaver || object_type == EGG || object_type == TIN || object_type == GLOB_OF_GREEN_SLIME
        {
            dangerous = is(|p| p.flesh_petrifies())
                && !self.hero.has_property(STONE_RES)
                && !self.becomes_golem_when_stoned(Creature::Hero);
            if species == i32::from(PM_GREEN_SLIME.0) || object_type == GLOB_OF_GREEN_SLIME {
                let you = &self.catalog.monster_types[self.hero.current_species.index()];
                dangerous = !self.hero.unchanging() && !you.slimeproof();
            }
            if cadaver && !self.catalog.non_rotting_corpse(species) {
                rotted = (self.clock.moves
                    - self.objects.peek_at_iced_corpse_age(&self.clock, object))
                    / 10;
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
        } else if cadaver && is(|p| p.poisonous()) && !self.hero.has_property(POISON_RES) {
            format!("like {it} might be poisonous!")
        } else if object_type == APPLE && cursed && !self.hero.has_property(SLEEP_RES) {
            format!("like {it} might have been poisoned.")
        } else if cadaver
            && !is(|p| p.vegetarian())
            && conduct.unvegetarian == 0
            && self.hero_extras.role.species == PM_MONK
        {
            "unhealthy.".to_owned()
        } else if cadaver && is(|p| p.acidic()) && !self.hero.has_property(ACID_RES) {
            "rather acidic.".to_owned()
        } else if self.hero.current_species == PM_RUST_MONSTER
            && self.objects.is_metallic(&self.catalog, object)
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
    pub(crate) fn eat_command(&mut self) -> CommandResult {
        if self.hero.properties[STRANGLED].intrinsic != 0 {
            self.print_message("If you can't breathe air, how can you consume solids?");
            return CommandResult::OK;
        }
        self.context.loop_state.eats_iron_bars = false;
        let food = self.floor_food("eat");
        let eats_bars = std::mem::take(&mut self.context.loop_state.eats_iron_bars);
        if (food.is_none() && !eats_bars) || self.check_capacity(None) {
            return CommandResult::OK;
        }
        let Some(object) = food else {
            let hero = self.hero.position;
            if self.still_chewing(hero.x, hero.y)
                && self.level.terrain_at(hero.x, hero.y) == crate::dungeon::level::Terrain::IronBars
            {
                self.you("pause to swallow.");
            }
            return CommandResult::TIME;
        };
        if self.hero.senses_edibility
            && let Some(eat) = self.edibility_prompts(object)
        {
            self.your("nose stops tingling and your sense of smell returns to normal.");
            self.hero.senses_edibility = false;
            if !eat {
                return CommandResult::OK;
            }
        }
        if !self.is_edible(object) {
            self.you("cannot eat that!");
            return CommandResult::OK;
        }
        if self
            .objects
            .get(object)
            .worn_mask
            .intersects(W_ARMOR | W_TOOL | W_AMUL | W_SADDLE)
        {
            self.you_cant("eat something you're wearing.");
            return CommandResult::OK;
        }
        if !self.may_eat_artifact(object) {
            return CommandResult::TIME; // Got blasted so use a turn.
        }
        if self.objects.is_metallic(&self.catalog, object)
            && self.hero.current_species == PM_RUST_MONSTER
            && self.objects.get(object).erosion_proof
        {
            self.spit_out_rustproof_object(object);
            return CommandResult::TIME;
        }
        if self.objects.get(object).class != FOOD_CLASS {
            return self.eat_non_food(object);
        }
        if self.context.action.meal.piece == Some(object) {
            let one_bite_left =
                self.context.action.meal.used_time + 1 >= self.context.action.meal.required_time;
            if self.hero.hunger_state != SATIATED {
                self.context.action.meal.can_choke = false;
            }
            self.context.action.meal.piece_id = 0;
            let object = self.touch_food(object);
            match object {
                Some(o) => {
                    self.context.action.meal.piece = Some(o);
                    self.context.action.meal.piece_id = self.objects.get(o).id;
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
            return CommandResult::TIME;
        }
        if self.objects.get(object).kind == TIN {
            self.start_tin(object);
            return CommandResult::TIME;
        }
        let logged = self.hero.first_breach(|c| &mut c.food);
        if logged {
            let what = self.food_name(object, false);
            self.live_log(LOG_CONDUCT, &format!("ate for the first time - {what}"));
        }
        let already_partly_eaten = self.objects.get(object).nutrition_left != 0;
        let Some(object) = self.touch_food(object) else {
            self.do_reset_eat();
            return CommandResult::TIME;
        };
        self.context.action.meal.piece = Some(object);
        self.context.action.meal.piece_id = self.objects.get(object).id;
        self.context.action.meal.used_time = 0;
        let o = self.objects.get(object);
        let mut dont_start = false;
        if o.kind == CORPSE || o.globby {
            match self.eat_corpse(object) {
                2 => {
                    self.context.clear_victual();
                    return CommandResult::TIME;
                }
                0 => {}
                _ => dont_start = true,
            }
        } else if let Some(rotten) = self.start_on_food(object, already_partly_eaten, logged) {
            dont_start = rotten;
        } else {
            self.do_reset_eat();
            return CommandResult::TIME;
        }
        let object = self.context.action.meal.piece.unwrap_or(object);
        let base_nutrition = self.objects.object_nutrition(&self.catalog, object) as i32;
        let nutrition_left = self.objects.get(object).nutrition_left as i32;
        let v = &mut self.context.action.meal;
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
            self.objects.get_mut(object).weight = self.objects.weight(&self.catalog, object) as u32;
        } else {
            self.start_eating(object, already_partly_eaten);
        }
        CommandResult::TIME
    }

    /// Starts on food `object`, not a corpse: `None` to stop, else whether it
    /// was rotten and the meal is not to start.
    /// C: eat.c:doeat()
    fn start_on_food(
        &mut self,
        object: ObjectId,
        already_partly_eaten: bool,
        mut logged: bool,
    ) -> Option<bool> {
        let mut dont_start = false;
        let o = self.objects.get(object);
        let (object_type, cursed, blessed) = (o.kind, o.cursed, o.blessed);
        let (age, is_rotten) = (o.age, o.erosion != 0);
        let object_class = self.catalog.object_types.types[object_type.index()];
        if object_class.material == FLESH {
            if self.hero.first_breach(|c| &mut c.unvegan) && !logged {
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
        ) && self.hero.first_breach(|c| &mut c.unvegan)
            && !logged
        {
            let what = self.food_name(object, false);
            let text = format!("consumed animal products ({what}) for the first time");
            self.live_log(LOG_CONDUCT, &text);
        }
        self.context.action.meal.required_time = i32::from(object_class.delay);
        // C nonrotting_food()
        let keeps = object_type == LEMBAS_WAFER || object_type == CRAM_RATION;
        if object_type != FORTUNE_COOKIE
            && (cursed
                || (!keeps
                    && self.clock.moves - age > if blessed { 50 } else { 30 }
                    && (is_rotten || self.rng.below(7) == 0)))
        {
            if self.rotten_food(object) {
                self.objects.get_mut(object).erosion = 1;
                dont_start = true;
            }
            self.consume_eaten_nutrition(object, 1);
        } else if !already_partly_eaten {
            return self.food_pre_effects(object).then_some(false);
        } else {
            let verb = if self.context.action.meal.required_time == 1 {
                "eat"
            } else {
                "begin eating"
            };
            let name = self.full_object_name(object);
            self.you(&format!("{verb} {name}."));
        }
        Some(dont_start)
    }

    /// Takes one bite: whether the hero choked on it.
    /// C: eat.c:bite()
    fn bite(&mut self) -> bool {
        let v = &self.context.action.meal;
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
        let piece = v
            .piece
            .expect("start_eating() sets the meal before it is eaten");
        self.context.loop_state.force_save_hunger_state = true;
        if nutrition_modifier < 0 {
            let nut = self.adjust_meal_nutrition();
            self.less_hungry(nut);
            self.consume_eaten_nutrition(piece, nutrition_modifier);
        } else if nutrition_modifier > 0 && used_time % nutrition_modifier != 0 {
            self.less_hungry(1);
            self.consume_eaten_nutrition(piece, -1);
        }
        self.context.loop_state.force_save_hunger_state = false;
        self.recalculate_weight();
        false
    }

    /// The hero gets hungrier by `count`.
    /// C: eat.c:morehungry()
    pub(crate) fn more_hungry(&mut self, count: i32) {
        self.hero.nutrition -= count;
        self.update_hunger_state(true);
    }

    /// The hero gets `count` nutrition, and might choke.
    /// C: eat.c:lesshungry()
    pub(super) fn less_hungry(&mut self, count: i32) {
        let is_eating =
            self.context.eating_now() || self.context.loop_state.force_save_hunger_state;
        self.hero.nutrition += count;
        if self.hero.nutrition >= 2000 {
            if is_eating {
                if self.context.action.meal.can_choke {
                    let piece = self.context.action.meal.piece;
                    self.choke(piece);
                    self.context.reset_eat();
                }
            } else {
                let opening = self
                    .context
                    .loop_state
                    .occupation
                    .as_ref()
                    .is_some_and(|o| o.action == OccupationAction::OpenTin);
                let food = self.context.action.tin.tin.filter(|_| opening);
                self.choke(food);
            }
        } else if self.hero.nutrition >= 1500 && !self.hero.hunger() {
            let v = &self.context.action.meal;
            if !v.eating || !v.full_warning {
                let eating = v.eating;
                let ask = v.can_choke && v.required_time - v.used_time > 1;
                self.print_message("You're having a hard time getting all of it down.");
                self.context.loop_state.can_move_message =
                    Some("You're finally finished.".to_owned());
                if !eating {
                    self.context.multi_turn = -2;
                } else {
                    self.context.action.meal.full_warning = true;
                    if ask && !self.ask_if(crate::flags::PARANOID_EATING, "Continue eating?") {
                        self.context.reset_eat();
                        self.context.loop_state.can_move_message = None;
                    }
                }
            }
        }
        self.update_hunger_state(false);
    }

    /// The hero comes round from a faint.
    /// C: eat.c:unfaint()
    pub(crate) fn unfaint(&mut self) {
        self.hear_again();
        if self.hero.hunger_state > FAINTING {
            self.hero.hunger_state = FAINTING;
        }
        self.stop_occupation();
        self.display.state.update_status = true;
    }

    /// Asks a metal eater whether to eat the bear trap, iron bars or gold where
    /// they are: the choice, if it ends there.
    /// C: eat.c:floorfood()
    fn offer_floor_metal(&mut self) -> Option<Option<ObjectId>> {
        use crate::dungeon::trap::HOLD_BEAR_TRAP;
        let hero = self.hero.position;
        let bear_trap = self.level.trap_at(hero).filter(|&trap| {
            let t = &self.level.traps[trap];
            t.seen && i32::from(t.kind) == BEAR_TRAP
        });
        if let Some(trap) = bear_trap {
            let held = self.hero.trap_turns != 0 && self.hero.trap_type == HOLD_BEAR_TRAP;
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
                _ => self.context.loop_state.allow_other_choice = true,
            }
        }
        if self.level.terrain_at(hero.x, hero.y) == crate::dungeon::level::Terrain::IronBars {
            let tough = self.level.door_flags_at(hero.x, hero.y)
                & crate::dungeon::level::W_NONDIGGABLE
                != 0;
            if tough || self.hero.nutrition > 1500 {
                let why = if tough { "cannot" } else { "are too full to" };
                self.print_message(&format!("There are iron bars here but you {why} eat them."));
            } else {
                let digging = &self.context.action.digging;
                let resumes =
                    digging.chew && digging.position == hero && digging.level == self.hero.level;
                let how = if resumes { "resume eating" } else { "eat" };
                let query = format!("There are iron bars here; {how} them?");
                match self.ask_yes_no(&query, "ynq", b'n', true) {
                    b'y' => {
                        self.context.loop_state.eats_iron_bars = true;
                        return Some(None);
                    }
                    b'q' => return Some(None),
                    _ => {}
                }
            }
            self.context.loop_state.allow_other_choice = true;
        }
        if self.hero.current_species != PM_RUST_MONSTER
            && let Some(gold) = self.level.gold_at(&self.objects, hero.x, hero.y)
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
                _ => self.context.loop_state.allow_other_choice = true,
            }
        }
        None
    }

    /// What to `verb` ("eat", "tin" or "sacrifice"), from the floor or the
    /// inventory.
    /// C: eat.c:floorfood()
    pub(crate) fn floor_food(&mut self, verb: &str) -> Option<ObjectId> {
        let tin = verb == "tin";
        let offering = verb == "sacrifice";
        let feeding = !tin && !offering;
        self.context.loop_state.allow_other_choice = false;
        let t = self.creature_type(Creature::Hero);
        let nethack_data::support::coord::Coord { x, y } = self.hero.position;
        // If we can't touch floor objects then use invent food only; same when
        // over water or lava, since what is there is out of sight.
        let over_liquid = self.is_pool_or_lava(x, y)
            && (self.hero.water_walking(&self.topology)
                || t.is_clinger()
                || (self.flying() && !self.hero.breathless(&self.catalog)));
        if !self.options.instance_flags.menu_requested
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
                    self.objects.tinnable(&self.catalog, object)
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
                let are = self.objects.object_tense(&self.catalog, object, "are");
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
                    _ => self.context.loop_state.allow_other_choice = true,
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
        self.context.loop_state.allow_other_choice = false;
        match chosen {
            Some(Chosen::Object(object))
                if offering
                    && !matches!(self.objects.get(object).class, AMULET_CLASS)
                    && self.objects.get(object).kind != CORPSE =>
            {
                self.you_cant("sacrifice that!");
                None
            }
            Some(Chosen::Object(object))
                if tin && !self.objects.tinnable(&self.catalog, object) =>
            {
                self.you_cant("tin that!");
                None
            }
            Some(Chosen::Object(object)) => Some(object),
            _ => None,
        }
    }

    /// The hero vomits.
    /// C: eat.c:vomit()
    pub(crate) fn vomit(&mut self) {
        let mut vomited = false;
        if self.catalog.monster_types[self.hero.current_species.index()].cant_vomit() {
            self.your("jaw gapes convulsively.");
        } else {
            if self.hero.properties[SICK].intrinsic != 0
                && self.hero.sickness_type & SICK_VOMITABLE != 0
            {
                self.make_sick(0, None, true, SICK_VOMITABLE);
            }
            if self.hero.hunger_state >= FAINTING {
                let stomach = self
                    .hero
                    .body_part(&self.catalog, crate::monster::body_parts::STOMACH);
                self.your(&format!("{stomach} heaves convulsively!"));
            } else {
                vomited = true;
            }
        }
        if self.context.multi_turn >= -2 {
            self.set_multi_turn(-2);
            self.context.loop_state.multi_reason = Some("vomiting".to_owned());
            self.context.loop_state.can_move_message = Some("You can move again.".to_owned());
        }
        if !vomited {
            return;
        }
        let you = self.catalog.monster_types[self.hero.current_species.index()];
        let acid_breath = you.attack_for_damage_type(
            nethack_data::tables::ids::AT_BREA,
            Some(nethack_data::tables::ids::AD_ACID),
        );
        if let Some(breath) = acid_breath {
            self.you("breathe acid on yourself...");
            self.hero_breathes_on_self(breath);
        }
        let hero = self.hero.position;
        // Vomiting on an altar is, all things considered, rather impolite.
        if self.level.terrain_at(hero.x, hero.y) == crate::dungeon::level::Terrain::Altar {
            self.altar_wrath(hero.x, hero.y);
        }
        // Stomach acid is stronger than normal.
        if you.acidic() && self.level.is_ice(hero.x, hero.y) {
            let melts = "Your stomach acid melts straight through the ice!";
            self.melt_ice(hero, Some(melts));
        }
    }

    /// Reduces how much of `object` is left, by `-amount` or by dividing by
    /// 2 to the `amount`.
    /// C: eat.c:consume_oeaten()
    pub(crate) fn consume_eaten_nutrition(&mut self, object: ObjectId, amount: i32) {
        // Only a damaged file gives food no nutrition.
        if self.objects.object_nutrition(&self.catalog, object) == 0 {
            let o = self.objects.get(object);
            let item = match o.kind {
                CORPSE => format!("corpse [{}]", o.corpse_species),
                EGG => format!("egg [{}]", o.corpse_species),
                TIN => format!("tin [{}]", o.corpse_species),
                kind => kind.0.to_string(),
            };
            self.impossible(&format!(
                "oeaten: attempting to set 0 nutrition food ({item}) partially eaten"
            ));
            return;
        }
        let o = self.objects.get_mut(object);
        if amount > 0 {
            o.nutrition_left >>= amount;
        } else {
            o.nutrition_left = o.nutrition_left.saturating_sub(amount.unsigned_abs());
        }
        if o.nutrition_left == 0 {
            o.nutrition_left = 1;
            if self.context.action.meal.piece == Some(object) {
                self.context.action.meal.required_time = self.context.action.meal.used_time;
            }
        }
    }
}

impl ObjectStore {
    /// Whether `object` is a corpse that can be tinned.
    /// C: apply.c:tinnable()
    fn tinnable(&self, catalog: &Catalog, object: ObjectId) -> bool {
        let o = self.get(object);
        o.kind == CORPSE
            && o.nutrition_left == 0
            && catalog.monster_types[o.corpse_species as usize].corpse_nutrition != 0
    }

    /// The nutrition of `object`.
    /// C: eat.c:obj_nutrition()
    pub(crate) fn object_nutrition(&self, catalog: &Catalog, object: ObjectId) -> u32 {
        let o = self.get(object);
        if o.kind == CORPSE {
            u32::from(catalog.monster_types[o.corpse_species as usize].corpse_nutrition)
        } else if o.globby {
            o.weight
        } else {
            u32::from(catalog.object_types.types[o.kind.index()].nutrition)
        }
    }

    /// The part of `base` that is left of partly eaten `object`.
    /// C: eat.c:eaten_stat()
    pub(crate) fn eaten_portion(&self, catalog: &Catalog, base: i32, object: ObjectId) -> i32 {
        let full = i64::from(self.object_nutrition(catalog, object));
        let uneaten = i64::from(self.get(object).nutrition_left).min(full);
        let left = if full == 0 {
            0
        } else {
            i64::from(base) * uneaten / full
        };
        (left as i32).max(1)
    }
}

/// `rnd(a)` and `rnd(b)`, both arguments of one C call, in the order
/// this lane's C compiler evaluates them (UB-022).
fn two_randoms(rng: &mut GameRng, a: i32, b: i32) -> (i32, i32) {
    if nethack_data::rng::C_ARGS_RIGHT_TO_LEFT {
        let b = rng.roll(b);
        (rng.roll(a), b)
    } else {
        let a = rng.roll(a);
        (a, rng.roll(b))
    }
}

impl HeroExtras {
    /// C macro: eat.c:CANNIBAL_ALLOWED()
    fn cannibal_allowed(&self) -> bool {
        self.role.species == PM_CAVE_DWELLER || self.race.species == PM_ORC
    }
}

impl Context {
    /// No meal is under way.
    /// C: zero_victual
    pub(crate) fn clear_victual(&mut self) {
        let v = &mut self.action.meal;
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

    /// The hero is eating.
    /// C: go.occupation == eatfood
    pub(crate) fn eating_now(&self) -> bool {
        self.loop_state
            .occupation
            .as_ref()
            .is_some_and(|o| o.action == OccupationAction::Eat)
    }
}

/// `x` / `y`, rounded.
/// C: hack.c:rounddiv()
pub(crate) fn round_divide(x: i64, y: i32) -> i32 {
    let sign = if (x < 0) != (y < 0) { -1 } else { 1 };
    let (x, y) = (x.abs(), i64::from(y).abs());
    let mut r = x / y;
    if 2 * (x % y) >= y {
        r += 1;
    }
    sign * r as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C's rounddiv() in hack.c: x / y rounded half away from zero, with
    /// the sign of the quotient.
    #[test]
    fn division_rounds_half_away_from_zero() {
        for (x, y, quotient) in [
            (0, 5, 0),
            (1, 2, 1),
            (1, 3, 0),
            (4, 3, 1),
            (5, 3, 2),
            (5, 2, 3),
            (7, 2, 4),
            (6, 3, 2),
            (-7, 2, -4),
            (7, -2, -4),
            (-7, -2, 4),
            (-4, 3, -1),
            (-5, 3, -2),
            (1000, 7, 143),
        ] {
            assert_eq!(round_divide(x, y), quotient, "{x} / {y}");
        }
    }

    /// C's nonrotting_corpse() in eat.c: lizards, lichens, acid blobs and
    /// the Riders never rot.
    #[test]
    fn some_corpses_never_rot() {
        let catalog = Catalog::default();
        for (species, lasts) in [
            (PM_LIZARD, true),
            (PM_LICHEN, true),
            (PM_ACID_BLOB, true),
            (PM_DEATH, true),
            (PM_FAMINE, true),
            (PM_PESTILENCE, true),
            (PM_NEWT, false),
            (PM_GREEN_SLIME, false),
            (PM_CHAMELEON, false),
        ] {
            assert_eq!(
                catalog.non_rotting_corpse(species.0.into()),
                lasts,
                "{species:?}"
            );
        }
    }

    /// C's outrumor() in rumors.c, for a fortune cookie: the rumor is
    /// fetched first, so a missing rumors file is reported before the
    /// cookie's messages, and the paper then shows a stock line. A whole
    /// game is needed for the messages and the data directory.
    #[cfg(not(miri))]
    #[test]
    fn a_fortune_without_a_rumors_file_is_closed_for_renovation() {
        use crate::interface::window::{HeadlessWindowPort, WindowEvent};
        let directory =
            std::env::temp_dir().join(format!("nethack-no-rumors-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("a directory");
        let mut game = Game::new(1, 1);
        let port = HeadlessWindowPort::new();
        let log = port.event_log();
        game.window = Box::new(port);
        game.init_windows();
        log.borrow_mut().clear();
        game.program.data_dir = directory.clone();
        game.read_fortune_cookie(1);
        let texts: Vec<String> = log
            .borrow()
            .iter()
            .filter_map(|event| match event {
                WindowEvent::PutString { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts,
            [
                "Can't open 'rumors' file.",
                "Program in disorder!",
                "Please report these messages to devteam@nethack.org.",
                "This cookie has a scrap of paper inside.",
                "It reads:",
                "NetHack rumors file closed for renovation.",
            ]
        );
        std::fs::remove_dir_all(&directory).expect("it can be removed");
    }
}

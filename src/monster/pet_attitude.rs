// Part of nethack-rs, a modified version of NetHack 5.0.1, rewritten in Rust
// from 2026. This file is derived from dog.c, worm.c and apply.c. The Git
// history records each change and its date.
//
// Copyright (c) Stichting Mathematisch Centrum, Amsterdam, 1985.
// Copyright (c) Robert Patrick Rankin, 2011.
// Copyright (c) Robert Patrick Rankin, 2009.
// Copyright (c) Robert Patrick Rankin, 2012.
// NetHack may be freely redistributed.  See license for details.

//! What pets like to eat, and how tame they are (`dog.c`).
//!
//! C: dog.c

use crate::game::Clock;
use crate::game::{Game, MonsterId, ObjectId};
use crate::monster::body_parts::EYE;
use crate::monster::death::DismountReason;
use crate::monster::monster_type::same_race;
use crate::monster::movement::{
    ACCFOOD, APPORT, CADAVER, DOGFOOD, MANFOOD, NEED_HTH_WEAPON, POISON, TABU, UNDEF,
};
use crate::monster::pet_movement::FULL_MOON;
use crate::monster::traits::Creature;
use crate::monster::{MonsterExtensions, PetMemory};
use crate::object::ObjectStore;
use nethack_data::tables::Species;
use nethack_data::tables::ids::*;

impl Game {
    /// How good `object` is for pet `monster`: `DOGFOOD`, `CADAVER` and so
    /// on.
    /// C: dog.c:dogfood()
    pub(crate) fn pet_food_quality(&mut self, monster: MonsterId, object: ObjectId) -> i32 {
        let creature = Creature::Monster(monster);
        let m = self.monsters.get(monster).clone();
        let t = self.catalog.monster_types[m.species.index()];
        let o = self.objects.get(object);
        let (kind, class, cursed, species) = (o.kind, o.class, o.cursed, o.corpse_species);
        if o.poisoned() && !self.resists_poison(creature) {
            return POISON;
        }
        if self.objects.is_quest_artifact(&self.hero_extras, object)
            || self
                .objects
                .object_resists(&self.catalog, &mut self.rng, object, 0, 95)
        {
            return if cursed { TABU } else { APPORT };
        }
        let (carnivorous, herbivorous) = (t.carnivorous(), t.herbivorous());
        if class != FOOD_CLASS {
            if class == ROCK_CLASS {
                return UNDEF;
            }
            let material = self.objects.material(&self.catalog, object);
            if matches!(kind, AMULET_OF_STRANGULATION | RIN_SLOW_DIGESTION)
                || (material == SILVER && self.monsters.monster_hates_silver_of(monster))
            {
                return TABU;
            }
            if m.species == PM_GELATINOUS_CUBE && self.objects.is_organic(&self.catalog, object) {
                return ACCFOOD;
            }
            if t.metallivorous()
                && self.objects.is_metallic(&self.catalog, object)
                && (self.objects.is_rust_prone(&self.catalog, object)
                    || m.species != PM_RUST_MONSTER)
            {
                // Non-rustproofed ferrous based metals are preferred.
                return if self.objects.is_rust_prone(&self.catalog, object)
                    && !self.objects.get(object).erosion_proof
                {
                    DOGFOOD
                } else {
                    ACCFOOD
                };
            }
            return if !cursed && class != BALL_CLASS && class != CHAIN_CLASS {
                APPORT
            } else {
                UNDEF
            };
        }

        // Mons[NUMMONS] is a valid entry with neutral values.
        let of_species = (matches!(kind, CORPSE | TIN | EGG) && species >= i32::from(LOW_PM.0))
            .then(|| self.catalog.monster_types[species as usize]);
        let food = of_species.unwrap_or(self.catalog.monster_types[NUMMONS as usize]);
        let species = of_species.map_or(NON_PM, |_| Species(species as i16));
        if kind == CORPSE && food.is_rider() {
            return TABU;
        }
        if kind == CORPSE
            && self.level_extras.peek_timer(
                crate::timer::ZOMBIFY_MON,
                crate::timer::TimerArg::Object(object),
            ) != 0
        {
            return POISON;
        }
        if matches!(kind, CORPSE | EGG)
            // Medusa's corpse doesn't pass the touch_petrifies() test but
            // does cause petrification if eaten.
            && food.flesh_petrifies()
            && !self.resists_stoning(creature)
        {
            return POISON;
        }
        if kind == LUMP_OF_ROYAL_JELLY && m.species == PM_KILLER_BEE {
            // If there's a queen bee on the level, don't eat royal jelly; if
            // there isn't, do eat it and grow into a queen.
            return if self.find_monster_of_species(PM_QUEEN_BEE).is_none() {
                DOGFOOD
            } else {
                TABU
            };
        }
        if !carnivorous && !herbivorous {
            return if cursed { UNDEF } else { APPORT };
        }
        // A starving pet will eat almost anything.
        let starving = self
            .monsters
            .tame_pet_memory(monster)
            .is_some_and(|p| p.max_hit_points_penalty != 0);
        // Even carnivores will eat carrots if they're temporarily blind.
        let blind = !m.can_see && t.has_eyes();
        let old_corpse = |g: &Game| {
            g.objects.peek_at_iced_corpse_age(&g.clock, object) + 50 <= g.clock.moves
                && species != PM_LIZARD
                && species != PM_LICHEN
        };
        // Ghouls prefer old corpses and unhatchable eggs, yum! They'll eat
        // fresh non-veggy corpses and hatchable eggs when starving; they
        // never eat stone-to-flesh'd meat.
        if m.species == PM_GHOUL {
            return match kind {
                CORPSE if old_corpse(self) => DOGFOOD,
                CORPSE if starving && !food.vegan() => ACCFOOD,
                CORPSE => POISON,
                EGG if self.objects.is_stale_egg(&self.clock, object) => CADAVER,
                EGG if starving => ACCFOOD,
                EGG => POISON,
                _ => TABU,
            };
        }
        let pick = |cond: bool, yes: i32, no: i32| if cond { yes } else { no };
        match kind {
            TRIPE_RATION | MEATBALL | MEAT_RING | MEAT_STICK | ENORMOUS_MEATBALL => {
                pick(carnivorous, DOGFOOD, MANFOOD)
            }
            EGG => {
                if species == PM_PYROLISK && !t.likes_fire() {
                    return POISON;
                }
                pick(carnivorous, CADAVER, MANFOOD)
            }
            CORPSE => {
                let polymorphs = of_species.is_some()
                    && (crate::monster::shapechange::shapeshifter_of(species).is_some()
                        || food.has_damage_type(AD_POLY));
                if (old_corpse(self) && t.symbol != S_FUNGUS)
                    || (food.acidic() && !self.resists_acid(creature))
                    || (food.poisonous() && !self.resists_poison(creature))
                {
                    POISON
                } else if polymorphs && m.tameness > 1 && !starving {
                    // Turning into slime is preferable to starvation, and
                    // polymorphing is too unless the pet is nearly untame.
                    MANFOOD
                } else if food.vegan() {
                    pick(herbivorous, CADAVER, MANFOOD)
                } else if t.humanoid()
                    && same_race(&t, &food)
                    // Most humanoids will avoid cannibalism unless starving;
                    // arbitrary: elves won't eat other elves even then.
                    && !t.is_undead()
                    && !matches!(food.symbol, S_KOBOLD | S_ORC | S_OGRE)
                {
                    pick(starving && carnivorous && !t.is_elf(), ACCFOOD, TABU)
                } else {
                    pick(carnivorous, CADAVER, MANFOOD)
                }
            }
            // Other globs use the default case below.
            GLOB_OF_GREEN_SLIME => pick(starving || t.slimeproof(), ACCFOOD, POISON),
            CLOVE_OF_GARLIC => {
                if t.is_undead() || m.is_vampire_shapeshifter() {
                    TABU
                } else {
                    pick(herbivorous || starving, ACCFOOD, MANFOOD)
                }
            }
            TIN => pick(t.metallivorous(), ACCFOOD, MANFOOD),
            APPLE => pick(herbivorous, DOGFOOD, pick(starving, ACCFOOD, MANFOOD)),
            CARROT => pick(
                herbivorous || blind,
                DOGFOOD,
                pick(starving, ACCFOOD, MANFOOD),
            ),
            BANANA => {
                // Monkeys and apes (tameable) plus sasquatch prefer these.
                if t.symbol == S_YETI && herbivorous {
                    DOGFOOD
                } else {
                    pick(herbivorous || starving, ACCFOOD, MANFOOD)
                }
            }
            _ if starving => ACCFOOD,
            _ => pick(
                if kind > SLIME_MOLD {
                    carnivorous
                } else {
                    herbivorous
                },
                ACCFOOD,
                MANFOOD,
            ),
        }
    }

    /// Tames monster `monster`, or makes it peaceful, with `object`: food
    /// thrown at it, or the scroll or spellbook that does it. Says so if
    /// `message`. True if it was tamed, or caught the food.
    /// C: dog.c:tamedog()
    /// C: dog.c:newedog()
    /// C: worm.c:redraw_worm()
    pub fn tame_monster(
        &mut self,
        monster: MonsterId,
        object: Option<ObjectId>,
        message: bool,
    ) -> bool {
        let mut message = message;
        let (mut food, mut blessed_scroll) = (object, false);
        if let Some(o) = object
            && matches!(self.objects.get(o).class, SCROLL_CLASS | SPBOOK_CLASS)
        {
            blessed_scroll = self.objects.get(o).blessed;
            // The rest of this routine assumes 'obj' represents food.
            food = None;
        }
        let m = self.monsters.get_mut(monster);
        // Reduce timed sleep or paralysis, leaving mtmp->mcanmove as-is (note:
        // if mtmp is donning armor, this will reduce its busy time).
        if m.frozen_timeout != 0 {
            m.frozen_timeout = m.frozen_timeout.div_ceil(2);
        }
        let (x, y, species) = (m.position.x, m.position.y, m.species);
        // End indefinite sleep; using distance==1 limits the waking to mtmp.
        if m.sleeping {
            self.wake_monsters_near(x, y, 1);
        }
        let t = self.monsters.monster_type_of(&self.catalog, monster);
        // The Wiz, Medusa and the quest nemeses aren't even made peaceful.
        if self.monsters.get(monster).is_wizard
            || species == PM_MEDUSA
            || t.flags3.intersects(M3_WANTSARTI)
        {
            return false;
        }
        let hallucinating = self.hero.hallucination();
        if message && !self.monsters.get(monster).peaceful && self.can_spot_monster(monster) {
            let name = self.monster_name_upper(monster);
            let how = if hallucinating {
                "really chill"
            } else {
                "more amiable"
            };
            self.print_monster_message(Some(monster), &format!("{name} seems {how}."));
            message = false; // Don't give another message below.
        }
        // Worst case, at least it'll be peaceful.
        self.monsters.get_mut(monster).peaceful = true;
        self.set_malign(monster);
        if self.flags.moon_phase == FULL_MOON as u32
            && self.clock.night()
            && self.rng.below(6) != 0
            && food.is_some()
            && t.symbol == S_DOG
        {
            return false;
        }
        // Trapped monsters may be tamed, and no longer flee.
        let m = self.monsters.get_mut(monster);
        m.fleeing = false;
        m.flee_timeout = 0;
        // Make grabber let go now, whether it becomes tame or not.
        if self.hero.stuck_to == Some(monster) {
            if self.hero.swallowed {
                self.expel_hero(monster, true);
            } else if !(self.hero.hero_polymorphed() && self.creature_type(Creature::Hero).sticks())
            {
                self.unstick_monster(monster);
            }
        }
        // Feeding it a treat.
        let m = self.monsters.get(monster);
        if m.tameness != 0
            && let Some(food) = food
        {
            if !m.can_move || m.confused || m.eating_timeout != 0 {
                return false;
            }
            let quality = self.pet_food_quality(monster, food);
            let hungry = self
                .monsters
                .tame_pet_memory(monster)
                .is_some_and(|p| p.hungry_time <= self.clock.moves);
            if quality != DOGFOOD && !(quality <= ACCFOOD && hungry) {
                return false;
            }
            // Pet will "catch" and eat this thrown food.
            if self.can_see_monster(monster) {
                let o = self.objects.get(food);
                let big_corpse = o.kind == CORPSE
                    && o.corpse_species >= i32::from(LOW_PM.0)
                    && self.catalog.monster_types[o.corpse_species as usize].size > t.size;
                let name = self.monster_name_upper(monster);
                let what = self.object_name(food);
                let what = self.catalog.the(&mut self.program, &what);
                let end = if big_corpse { ", or vice versa!" } else { "." };
                self.print_monster_message(Some(monster), &format!("{name} catches {what}{end}"));
            } else if self.display.vision.can_see_location(x, y) {
                let what = self.the_object_with_verb(food, Some("stop"));
                self.print_message(&format!("{what}."));
            }
            // Dog_eat expects a floor object.
            self.place_object(food, x, y);
            self.pet_eats(monster, food, x, y, false);
            // Eating might have killed it, but that doesn't matter here; a
            // non-null result suppresses "miss" message for thrown food and
            // also implies that the object has been deleted.
            return true;
        }
        // Maximum tameness is 20, only reachable via eating; if already tame
        // but less than 10, taming magic might make it become tamer.
        let tameness = m.tameness;
        if tameness != 0 && tameness < 10 {
            // Maximum tameness is 20, only reachable via eating.
            if i32::from(tameness) < self.rng.roll(10) {
                self.monsters.get_mut(monster).tameness += 1;
            }
            if blessed_scroll {
                let m = self.monsters.get_mut(monster);
                m.tameness = (m.tameness + 2).min(10);
            }
            return false; // Didn't just get tamed.
        }
        // Pacify angry shopkeeper but don't tame him/her/it/them.
        if self.monsters.get(monster).is_shopkeeper {
            self.pacify_shopkeeper(monster, false);
            return false;
        }
        let m = self.monsters.get(monster);
        if !m.can_move
            // Monsters with conflicting structures cannot be tamed.
            || m.is_guard
            || m.is_priest
            || m.is_minion
            || t.is_covetous()
            || t.is_human()
            || (t.is_demon() && !self.creature_type(Creature::Hero).is_demon())
            || food.is_some_and(|f| self.pet_food_quality(monster, f) >= MANFOOD)
        {
            return false;
        }
        if self.monsters.get(monster).id == self.hero_extras.quest_status.leader_id {
            return false;
        }
        // Add the pet extension.
        let m = self.monsters.get_mut(monster);
        let owner_id = m.id;
        let extensions = m
            .extensions
            .get_or_insert_with(|| Box::new(MonsterExtensions::default()));
        let is_new = extensions.pet.is_none();
        if is_new {
            extensions.pet = Some(PetMemory {
                owner_id,
                ..Default::default()
            });
        }
        self.init_pet_memory(monster, is_new);

        if let Some(food) = food {
            // Thrown food, not a scroll.
            self.place_object(food, x, y);
            // Devour the food (might grow into larger, genocided monster).
            if self.pet_eats(monster, food, x, y, true) {
                return true; // Oops, it died...
            }
        }
        if message && self.can_spot_monster(monster) {
            let name = self.monster_name_upper(monster);
            let how = if hallucinating {
                "approachable"
            } else {
                "friendly"
            };
            self.print_monster_message(Some(monster), &format!("{name} seems quite {how}."));
        }
        let m = self.monsters.get(monster);
        let (x, y, is_worm) = (m.position.x, m.position.y, m.worm_number != 0);
        self.update_location(x, y);
        if is_worm {
            self.see_worm_segments(monster);
        }
        if self
            .monsters
            .monster_type_of(&self.catalog, monster)
            .has_attack_type(AT_WEAP)
        {
            self.monsters.get_mut(monster).weapon_check = NEED_HTH_WEAPON;
            self.monster_wields_item(monster);
        }
        true
    }

    /// Pet `monster`, back from the dead or abandoned for long, may be less
    /// tame; `was_dead` says which, and to be quiet.
    /// C: dog.c:wary_dog()
    pub(crate) fn make_pet_wary(&mut self, monster: MonsterId, was_dead: bool) {
        let quietly = was_dead;
        self.finish_monster_meal(monster);
        if self.monsters.get(monster).tameness == 0 {
            return;
        }
        // If monster was starving when it died, undo that now.
        let memory = self.monsters.tame_pet_memory_mut(monster).map(|p| {
            let penalty = std::mem::take(&mut p.max_hit_points_penalty);
            (penalty, p.killed_by_hero, p.abuse)
        });
        if let Some((penalty, ..)) = memory {
            let m = self.monsters.get_mut(monster);
            m.max_hit_points += penalty;
            m.hit_points += penalty; // Heal it.
        }
        let m = self.monsters.get(monster);
        let (x, y, old_tameness) = (m.position.x, m.position.y, m.tameness);
        if let Some((_, killed_by_hero, abuse)) = memory
            && (killed_by_hero || abuse > 2)
        {
            let m = self.monsters.get_mut(monster);
            m.peaceful = false;
            m.tameness = 0;
            if (0..10).contains(&abuse) && self.rng.below(abuse + 1) == 0 {
                self.monsters.get_mut(monster).peaceful = true;
            }
            if !quietly
                && self.display.vision.can_see_location(x, y)
                && self.creature_type(Creature::Hero).has_eyes()
            {
                let name = self.monster_name_upper(monster);
                let line = if self
                    .monsters
                    .monster_type_of(&self.catalog, monster)
                    .has_eyes()
                {
                    let how = if self.monsters.get(monster).peaceful {
                        "seems unable"
                    } else {
                        "refuses"
                    };
                    let eye = self.hero.body_part(&self.catalog, EYE);
                    format!("{name} {how} to look you in the {eye}.")
                } else {
                    format!("{name} avoids your gaze.")
                };
                self.print_monster_message(Some(monster), &line);
            }
        } else {
            // Chance it goes wild anyway - Pet Sematary.
            let tameness = self.rng.below(i32::from(old_tameness) + 1);
            self.monsters.get_mut(monster).tameness = tameness as _;
            if tameness == 0 {
                let peaceful = self.rng.below(2) != 0;
                self.monsters.get_mut(monster).peaceful = peaceful;
            }
        }
        if self.monsters.get(monster).tameness == 0 {
            if !quietly && self.can_spot_monster(monster) {
                let name = self.monster_name_upper(monster);
                let how = if self.monsters.get(monster).peaceful {
                    "is no longer tame"
                } else {
                    "has become feral"
                };
                self.print_monster_message(Some(monster), &format!("{name} {how}."));
            }
            self.update_location(x, y);
            // A life-saved monster might be leashed; don't leave it that way
            // if it's no longer tame.
            if self.monsters.get(monster).leashed {
                self.unleash_monster(monster, true);
            }
            if self.hero.steed == Some(monster) {
                self.dismount(DismountReason::Thrown);
            }
        } else {
            // It's still a pet; start a clean pet-slate now.
            let moves = self.clock.moves;
            if let Some(p) = self.monsters.tame_pet_memory_mut(monster) {
                p.revivals += 1;
                p.killed_by_hero = false;
                p.abuse = 0;
                p.previous_goal = nethack_data::support::coord::Coord { x: -1, y: -1 };
                if was_dead || p.hungry_time < moves + 500 {
                    p.hungry_time = moves + 500;
                }
                if was_dead {
                    p.drop_time = 0;
                    p.drop_distance = 10000;
                    p.whistle_time = 0;
                    p.training = 5;
                } // Else lifesaved, so retain current values.
            }
        }
    }

    /// The hero has mistreated pet `monster`.
    /// C: dog.c:abuse_dog()
    pub(crate) fn abuse_pet(&mut self, monster: MonsterId) {
        if self.monsters.get(monster).tameness == 0 {
            return;
        }
        let halve = self.hero.aggravates_monsters() || self.hero.conflict();
        let m = self.monsters.get_mut(monster);
        if halve {
            m.tameness /= 2;
        } else {
            m.tameness -= 1;
        }
        if let Some(p) = self.monsters.tame_pet_memory_mut(monster) {
            p.abuse += 1;
        }
        let m = self.monsters.get(monster);
        let (x, y, tameness, leashed) =
            (m.position.x, m.position.y, i32::from(m.tameness), m.leashed);
        if tameness == 0 && leashed {
            self.unleash_monster(monster, true);
        }
        // Don't make a sound if pet is in the middle of leaving the level;
        // newsym isn't necessary in this case either.
        if x == 0 {
            return;
        }
        if tameness != 0 && self.rng.below(tameness) != 0 {
            self.pet_yelps(monster);
        } else {
            self.monster_growls(monster); // Give them a moment's worry.
        }
        // Give monster's location a chance to be redrawn.
        if self.monsters.get(monster).tameness == 0 {
            self.update_location(x, y);
            if self.monsters.get(monster).worm_number != 0 {
                self.see_worm_segments(monster);
            }
        }
    }

    /// Takes the leash off monster `monster`, saying so if `feedback`.
    /// C: apply.c:m_unleash()
    /// C: apply.c:get_mleash()
    pub(crate) fn unleash_monster(&mut self, monster: MonsterId, feedback: bool) {
        if feedback {
            if self.can_see_monster(monster) {
                let name = self.monster_name_upper(monster);
                let his = self.monster_his(monster);
                self.print_monster_message(
                    Some(monster),
                    &format!("{name} pulls free of {his} leash!"),
                );
            } else {
                self.your("leash falls slack.");
            }
        }
        let id = self.monsters.get(monster).id;
        let leash = self
            .objects
            .object_chain(self.hero_extras.inventory)
            .into_iter()
            .find(|&o| {
                let o = self.objects.get(o);
                // C `leashmon` shares `corpsenm`.
                o.kind == LEASH && o.corpse_species == id as i32
            });
        if let Some(leash) = leash {
            self.objects.get_mut(leash).corpse_species = 0;
            self.update_inventory();
        }
        self.monsters.get_mut(monster).leashed = false;
    }
}

impl ObjectStore {
    /// Whether egg `object` is too old to hatch.
    /// C macro: obj.h:stale_egg()
    pub(crate) fn is_stale_egg(&self, clock: &Clock, object: ObjectId) -> bool {
        const MAX_EGG_HATCH_TIME: i64 = 200;
        clock.moves - self.get(object).age > 2 * MAX_EGG_HATCH_TIME
    }
}
